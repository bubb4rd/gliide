//! High-level sync orchestration (S2: connect, private-repo verification, atomic backup push, and restore pull).

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::future::join;
use futures_util::stream::{self, StreamExt as _, TryStreamExt as _};
use resume_store::Store;

use crate::format::{self, BackupManifest, ImportMode, ImportReport, ImportSelection, content_hash};
use crate::merge::{self, Conflict, ConflictChoice};
use crate::remote::{HeadCheck, Remote, RemoteTree, RepoInfo, RepoRef, TreeUpdate};
use crate::state::{
    SyncState, TreeEntry, load_sync_state, load_sync_tree, replace_sync_tree, save_sync_state,
};
use crate::{RepoSnapshot, SyncError};

/// Max concurrent blob GETs when fetching individual files from the Git Data API.
const BLOB_FETCH_CONCURRENCY: usize = 12;
/// Minimum uncached blob count before preferring a single-request archive download (`Remote::get_archive`).
const ARCHIVE_BLOB_THRESHOLD: usize = 6;

/// Classification of an existing private repository inspected before connecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoKind {
    /// Empty repo (0 commits, or only GitHub's `auto_init` boilerplate like `README.md` / `LICENSE` / `.gitignore`).
    Empty,
    /// Existing gliide sync repository (contains `gliide.json`).
    GliideRepo,
    /// Contains unrelated files; UI should warn before pushing or overwriting.
    OtherFiles,
}

/// Result of inspecting a candidate remote repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoProbe {
    pub info: RepoInfo,
    pub branch: String,
    pub kind: RepoKind,
    pub head_sha: Option<String>,
}

/// Live preview of a candidate private repository for the Split Connect manifest pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoPreview {
    pub probe: RepoProbe,
    pub commit_message: Option<String>,
    pub commit_at: Option<String>,
    pub manifest: Option<BackupManifest>,
    pub validation_error: Option<String>,
}

/// Result of creating and bootstrapping a brand-new private repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectResult {
    pub info: RepoInfo,
    pub branch: String,
    pub push: PushOutcome,
}

/// Result of [`push_backup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushOutcome {
    /// Local data already matches the last synced commit; no GitHub writes were made.
    UpToDate,
    /// Atomically committed and fast-forwarded the remote branch.
    Pushed {
        commit_sha: String,
        blobs_uploaded: usize,
        files_deleted: usize,
    },
}

/// Result of [`pull_restore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullOutcome {
    /// Remote branch has not moved since the last sync.
    UpToDate,
    /// Remote repository has no commits yet.
    EmptyRemote,
    /// Validated and imported the remote snapshot into the local store.
    Applied {
        commit_sha: String,
        blobs_downloaded: usize,
        report: ImportReport,
    },
}

/// Result of a full two-way [`sync_now`] cycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncOutcome {
    /// Local store and remote branch are already in sync.
    UpToDate,
    /// Remote had newer commits and local had no uncommitted edits; pulled cleanly.
    Pulled {
        commit_sha: String,
        blobs_downloaded: usize,
        report: ImportReport,
    },
    /// Local had changes and remote had not moved; pushed cleanly.
    Pushed {
        commit_sha: String,
        blobs_uploaded: usize,
        files_deleted: usize,
    },
    /// Both local and remote changed; merged cleanly (using any supplied `resolutions`), updated local SQLite, and
    /// pushed the merged commit.
    MergedAndPushed {
        commit_sha: String,
        blobs_downloaded: usize,
        blobs_uploaded: usize,
        files_deleted: usize,
        auto_merged: Vec<String>,
        report: ImportReport,
    },
    /// Both local and remote edited the same prose/fields and need user choices before applying or pushing.
    /// Neither local SQLite nor the remote branch was modified.
    NeedsResolution {
        remote_commit_sha: String,
        conflicts: Vec<Conflict>,
        auto_merged: Vec<String>,
    },
}

/// Verifies that `{owner}/{name}` exists and is **private**. Refuses public repositories with [`SyncError::PublicRepo`].
pub async fn ensure_private<R: Remote>(
    remote: &R,
    owner: &str,
    name: &str,
) -> Result<RepoInfo, SyncError> {
    let info = remote.repo_info(owner, name).await?;
    if !info.private {
        return Err(SyncError::PublicRepo {
            owner: info.owner,
            name: info.name,
        });
    }
    Ok(info)
}

/// Verifies `{owner}/{name}` is private and inspects whether it is empty, already a gliide repo, or holds other files.
pub async fn inspect_repo<R: Remote>(
    remote: &R,
    owner: &str,
    name: &str,
    branch_override: Option<&str>,
) -> Result<RepoProbe, SyncError> {
    let (probe, _) = inspect_repo_with_tree(remote, owner, name, branch_override).await?;
    Ok(probe)
}

async fn inspect_repo_with_tree<R: Remote>(
    remote: &R,
    owner: &str,
    name: &str,
    branch_override: Option<&str>,
) -> Result<(RepoProbe, Option<RemoteTree>), SyncError> {
    let info = ensure_private(remote, owner, name).await?;
    let branch = branch_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&info.default_branch)
        .to_owned();
    let repo = RepoRef {
        owner: info.owner.clone(),
        name: info.name.clone(),
        branch: branch.clone(),
    };
    let (kind, head_sha, tree) = match remote.check_head(&repo, None).await? {
        HeadCheck::EmptyRepo | HeadCheck::NotModified => (RepoKind::Empty, None, None),
        HeadCheck::Head { commit_sha, .. } => {
            let tree = remote.get_tree(&repo, &commit_sha).await?;
            let kind = if tree.entries.contains_key("gliide.json") {
                RepoKind::GliideRepo
            } else if tree.entries.keys().all(|p| is_boilerplate_path(p)) {
                RepoKind::Empty
            } else {
                RepoKind::OtherFiles
            };
            (kind, Some(commit_sha), Some(tree))
        }
    };
    Ok((
        RepoProbe {
            info,
            branch,
            kind,
            head_sha,
        },
        tree,
    ))
}

/// Inspects a private repository and reads a validated summary of its gliide backup (if any) without writing to SQLite.
pub async fn preview_repo<R: Remote>(
    remote: &R,
    owner: &str,
    name: &str,
    branch_override: Option<&str>,
) -> Result<RepoPreview, SyncError> {
    let (probe, remote_tree) =
        inspect_repo_with_tree(remote, owner, name, branch_override).await?;
    let Some(commit_sha) = probe.head_sha.clone() else {
        return Ok(RepoPreview {
            probe,
            commit_message: None,
            commit_at: None,
            manifest: None,
            validation_error: None,
        });
    };
    let repo = RepoRef {
        owner: probe.info.owner.clone(),
        name: probe.info.name.clone(),
        branch: probe.branch.clone(),
    };

    if probe.kind != RepoKind::GliideRepo {
        let meta = remote.commit_meta(&repo, &commit_sha).await.ok();
        let commit_message = meta
            .as_ref()
            .map(|m| m.message.clone())
            .filter(|m| !m.is_empty());
        let commit_at = meta.and_then(|m| m.committed_at);
        return Ok(RepoPreview {
            probe,
            commit_message,
            commit_at,
            manifest: None,
            validation_error: None,
        });
    }

    let remote_tree = match remote_tree {
        Some(tree) => tree,
        None => remote.get_tree(&repo, &commit_sha).await?,
    };

    let (meta_res, incoming_res) = join(
        remote.commit_meta(&repo, &commit_sha),
        fetch_preview_snapshot(remote, &repo, &commit_sha, &remote_tree),
    )
    .await;
    let meta = meta_res.ok();
    let commit_message = meta
        .as_ref()
        .map(|m| m.message.clone())
        .filter(|m| !m.is_empty());
    let commit_at = meta.and_then(|m| m.committed_at);
    let incoming = incoming_res?;

    match format::validate_snapshot(&incoming) {
        Ok(parsed) => Ok(RepoPreview {
            probe,
            commit_message,
            commit_at,
            manifest: Some(parsed.manifest_summary()),
            validation_error: None,
        }),
        Err(err) => Ok(RepoPreview {
            probe,
            commit_message,
            commit_at,
            manifest: None,
            validation_error: Some(err.to_string()),
        }),
    }
}

async fn fetch_preview_snapshot<R: Remote>(
    remote: &R,
    repo: &RepoRef,
    commit_sha: &str,
    remote_tree: &RemoteTree,
) -> Result<RepoSnapshot, SyncError> {
    let preview_entries: Vec<(String, String)> = remote_tree
        .entries
        .iter()
        .filter(|(path, _)| is_preview_path(path))
        .map(|(path, sha)| (path.clone(), sha.clone()))
        .collect();

    if preview_entries.len() >= ARCHIVE_BLOB_THRESHOLD
        && let Some(mut archive) = remote.get_archive(repo, commit_sha).await?
    {
        let mut incoming = RepoSnapshot::new();
        for path in remote_tree.entries.keys() {
            if is_synced_path(path)
                && let Some(bytes) = archive.remove(path)
            {
                incoming.insert(path.clone(), bytes);
            }
        }
        let still_missing: Vec<(String, String)> = preview_entries
            .into_iter()
            .filter(|(path, _)| !incoming.contains_key(path))
            .collect();
        for (path, bytes) in fetch_blobs_concurrent(remote, repo, still_missing).await? {
            incoming.insert(path, bytes);
        }
        return Ok(incoming);
    }

    let mut incoming = RepoSnapshot::new();
    for (path, bytes) in fetch_blobs_concurrent(remote, repo, preview_entries).await? {
        incoming.insert(path, bytes);
    }
    Ok(incoming)
}

async fn fetch_snapshot_blobs<R: Remote>(
    remote: &R,
    repo: &RepoRef,
    commit_sha: &str,
    missing: Vec<(String, String)>,
) -> Result<BTreeMap<String, Vec<u8>>, SyncError> {
    if missing.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut fetched = BTreeMap::new();
    let mut still_missing = missing;

    if still_missing.len() >= ARCHIVE_BLOB_THRESHOLD
        && let Some(mut archive) = remote.get_archive(repo, commit_sha).await?
    {
        let mut remainder = Vec::new();
        for (path, sha) in still_missing {
            if let Some(bytes) = archive.remove(&path) {
                fetched.insert(path, bytes);
            } else {
                remainder.push((path, sha));
            }
        }
        still_missing = remainder;
    }

    for (path, bytes) in fetch_blobs_concurrent(remote, repo, still_missing).await? {
        fetched.insert(path, bytes);
    }
    Ok(fetched)
}

async fn fetch_blobs_concurrent<R: Remote>(
    remote: &R,
    repo: &RepoRef,
    items: Vec<(String, String)>,
) -> Result<Vec<(String, Vec<u8>)>, SyncError> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    stream::iter(items)
        .map(|(path, blob_sha)| async move {
            let bytes = remote.get_blob(repo, &blob_sha).await?;
            Ok::<_, SyncError>((path, bytes))
        })
        .buffer_unordered(BLOB_FETCH_CONCURRENCY)
        .try_collect()
        .await
}

/// Creates a new private repository named `name`, links `store` to it, and pushes the initial backup snapshot.
pub async fn connect_new_repo<R: Remote>(
    store: &Store,
    remote: &R,
    name: &str,
    description: Option<&str>,
) -> Result<ConnectResult, SyncError> {
    let info = remote.create_private_repo(name, description).await?;
    if !info.private {
        return Err(SyncError::PublicRepo {
            owner: info.owner,
            name: info.name,
        });
    }
    let branch = info.default_branch.clone();
    save_sync_state(
        store.conn(),
        &SyncState {
            repo_owner: info.owner.clone(),
            repo_name: info.name.clone(),
            branch: branch.clone(),
            remote_head_sha: None,
            remote_tree_sha: None,
            etag: None,
            last_synced_at: None,
            dirty: true,
        },
    )?;
    replace_sync_tree(store.conn(), &BTreeMap::new())?;

    let push = push_backup(store, remote, "sync: initialize gliide data").await?;
    Ok(ConnectResult { info, branch, push })
}

/// Links `store` to an existing private repository (without modifying remote or local data yet) and returns its probe.
pub async fn connect_existing_repo<R: Remote>(
    store: &Store,
    remote: &R,
    owner: &str,
    name: &str,
    branch_override: Option<&str>,
) -> Result<RepoProbe, SyncError> {
    let probe = inspect_repo(remote, owner, name, branch_override).await?;
    save_sync_state(
        store.conn(),
        &SyncState {
            repo_owner: probe.info.owner.clone(),
            repo_name: probe.info.name.clone(),
            branch: probe.branch.clone(),
            remote_head_sha: None,
            remote_tree_sha: None,
            etag: None,
            last_synced_at: None,
            dirty: false,
        },
    )?;
    replace_sync_tree(store.conn(), &BTreeMap::new())?;
    Ok(probe)
}

/// Atomically pushes changed/new canonical files and tracked deletions from `store` to the linked private repo.
///
/// Refuses to push if the repository is no longer private ([`SyncError::PublicRepo`]) or if the remote branch moved
/// past `sync_state.remote_head_sha` ([`SyncError::FastForwardRejected`]).
pub async fn push_backup<R: Remote>(
    store: &Store,
    remote: &R,
    message: &str,
) -> Result<PushOutcome, SyncError> {
    let mut state = load_sync_state(store.conn())?.ok_or(SyncError::NotConnected)?;
    ensure_private(remote, &state.repo_owner, &state.repo_name).await?;

    let repo = repo_ref(&state);
    let local_snap = format::export(store)?;
    let local_hashes: BTreeMap<String, String> = local_snap
        .iter()
        .map(|(p, b)| (p.clone(), content_hash(b)))
        .collect();
    let prev_tree = load_sync_tree(store.conn())?;

    let head = remote.check_head(&repo, None).await?;
    let (parent_sha, base_tree_sha, remote_entries) = match head {
        HeadCheck::EmptyRepo => {
            let seed_bytes = local_snap
                .get("gliide.json")
                .map(Vec::as_slice)
                .unwrap_or(b"{\"format\":1}\n");
            let seed_sha = remote
                .seed_empty_repo(&repo, "gliide.json", seed_bytes, "sync: initialize repository")
                .await?;
            let tree = remote.get_tree(&repo, &seed_sha).await?;
            (seed_sha, tree.tree_sha, tree.entries)
        }
        HeadCheck::Head { commit_sha, .. } => {
            if let Some(expected) = &state.remote_head_sha
                && expected != &commit_sha
            {
                return Err(SyncError::FastForwardRejected);
            }
            if state.remote_head_sha.as_deref() == Some(commit_sha.as_str())
                && state.remote_tree_sha.is_some()
                && snapshot_matches_tree(&local_hashes, &prev_tree)
            {
                if state.dirty {
                    state.dirty = false;
                    save_sync_state(store.conn(), &state)?;
                }
                return Ok(PushOutcome::UpToDate);
            }
            let tree = remote.get_tree(&repo, &commit_sha).await?;
            (commit_sha, tree.tree_sha, tree.entries)
        }
        HeadCheck::NotModified => return Ok(PushOutcome::UpToDate),
    };

    let mut updates = Vec::new();
    let mut next_tree = BTreeMap::new();
    let mut blobs_uploaded = 0usize;

    for (path, bytes) in &local_snap {
        let hash = &local_hashes[path];
        let unchanged = prev_tree
            .get(path)
            .filter(|prev| &prev.content_hash == hash)
            .and_then(|prev| {
                remote_entries
                    .get(path)
                    .filter(|rsha| *rsha == &prev.blob_sha)
                    .map(|_| prev.blob_sha.clone())
            });

        let blob_sha = match unchanged {
            Some(sha) => sha,
            None => {
                let sha = remote.create_blob(&repo, bytes).await?;
                blobs_uploaded += 1;
                updates.push(TreeUpdate::Upsert {
                    path: path.clone(),
                    blob_sha: sha.clone(),
                });
                sha
            }
        };
        next_tree.insert(
            path.clone(),
            TreeEntry {
                blob_sha,
                content_hash: hash.clone(),
            },
        );
    }

    let mut files_deleted = 0usize;
    for old_path in prev_tree.keys() {
        if !local_snap.contains_key(old_path) && remote_entries.contains_key(old_path) {
            updates.push(TreeUpdate::Delete {
                path: old_path.clone(),
            });
            files_deleted += 1;
        }
    }

    if updates.is_empty() {
        state.remote_head_sha = Some(parent_sha);
        state.remote_tree_sha = Some(base_tree_sha);
        state.last_synced_at = Some(now_rfc3339());
        state.dirty = false;
        save_sync_state(store.conn(), &state)?;
        replace_sync_tree(store.conn(), &next_tree)?;
        return Ok(PushOutcome::UpToDate);
    }

    let new_tree_sha = remote
        .create_tree(&repo, Some(&base_tree_sha), &updates)
        .await?;
    let new_commit_sha = remote
        .create_commit(&repo, message, &new_tree_sha, &[parent_sha])
        .await?;
    remote.update_ref(&repo, &new_commit_sha, false).await?;

    state.remote_head_sha = Some(new_commit_sha.clone());
    state.remote_tree_sha = Some(new_tree_sha);
    state.etag = None;
    state.last_synced_at = Some(now_rfc3339());
    state.dirty = false;
    save_sync_state(store.conn(), &state)?;
    replace_sync_tree(store.conn(), &next_tree)?;

    Ok(PushOutcome::Pushed {
        commit_sha: new_commit_sha,
        blobs_uploaded,
        files_deleted,
    })
}

/// Pulls the linked private repository's latest commit, validates every synced file, and imports it into `store`.
///
/// Uses `If-None-Match` ETag checks when up to date and reuses unchanged local blobs to avoid redundant downloads.
/// If any remote file fails validation, `store`, `sync_state`, and `sync_tree` remain completely unchanged.
pub async fn pull_restore<R: Remote>(
    store: &Store,
    remote: &R,
    mode: ImportMode,
) -> Result<PullOutcome, SyncError> {
    pull_restore_selected(store, remote, mode, ImportSelection::all()).await
}

/// Pulls the linked private repository's latest commit and imports only the categories chosen in `selection`.
///
/// When `selection` is partial (`!selection.is_all()`), bypasses ETag short-circuits so the user can restore
/// additional categories cleanly, and keeps `dirty = true` without overwriting `sync_tree` with unselected paths.
pub async fn pull_restore_selected<R: Remote>(
    store: &Store,
    remote: &R,
    mode: ImportMode,
    selection: ImportSelection,
) -> Result<PullOutcome, SyncError> {
    let mut state = load_sync_state(store.conn())?.ok_or(SyncError::NotConnected)?;
    ensure_private(remote, &state.repo_owner, &state.repo_name).await?;

    let repo = repo_ref(&state);
    let etag = selection.is_all().then_some(state.etag.as_deref()).flatten();
    let (commit_sha, next_etag) = match remote.check_head(&repo, etag).await? {
        HeadCheck::NotModified => return Ok(PullOutcome::UpToDate),
        HeadCheck::EmptyRepo => return Ok(PullOutcome::EmptyRemote),
        HeadCheck::Head { commit_sha, etag } => (commit_sha, etag),
    };

    if selection.is_all() && state.remote_head_sha.as_deref() == Some(commit_sha.as_str()) {
        if next_etag.is_some() && state.etag != next_etag {
            state.etag = next_etag;
            save_sync_state(store.conn(), &state)?;
        }
        return Ok(PullOutcome::UpToDate);
    }

    let remote_tree = remote.get_tree(&repo, &commit_sha).await?;
    let prev_tree = load_sync_tree(store.conn())?;
    let local_cache: RepoSnapshot = if prev_tree.is_empty() {
        RepoSnapshot::new()
    } else {
        format::export(store)?
    };

    let mut incoming = RepoSnapshot::new();
    let mut next_tree = BTreeMap::new();
    let mut missing = Vec::new();

    for (path, blob_sha) in &remote_tree.entries {
        if !is_synced_path(path) {
            continue;
        }
        let cached = prev_tree
            .get(path)
            .filter(|prev| &prev.blob_sha == blob_sha)
            .and_then(|prev| {
                local_cache
                    .get(path)
                    .filter(|bytes| content_hash(bytes) == prev.content_hash)
                    .cloned()
            });

        match cached {
            Some(bytes) => {
                let hash = content_hash(&bytes);
                next_tree.insert(
                    path.clone(),
                    TreeEntry {
                        blob_sha: blob_sha.clone(),
                        content_hash: hash,
                    },
                );
                incoming.insert(path.clone(), bytes);
            }
            None => missing.push((path.clone(), blob_sha.clone())),
        }
    }

    let blobs_downloaded = missing.len();
    let fetched = fetch_snapshot_blobs(remote, &repo, &commit_sha, missing).await?;
    for (path, bytes) in fetched {
        if let Some(blob_sha) = remote_tree.entries.get(&path) {
            let hash = content_hash(&bytes);
            next_tree.insert(
                path.clone(),
                TreeEntry {
                    blob_sha: blob_sha.clone(),
                    content_hash: hash,
                },
            );
            incoming.insert(path, bytes);
        }
    }

    let report = format::import_selected(store, &incoming, mode, selection)?;

    state.remote_head_sha = Some(commit_sha.clone());
    state.remote_tree_sha = Some(remote_tree.tree_sha);
    state.etag = next_etag;
    state.last_synced_at = Some(now_rfc3339());
    if selection.is_all() {
        state.dirty = false;
        save_sync_state(store.conn(), &state)?;
        replace_sync_tree(store.conn(), &next_tree)?;
    } else {
        state.dirty = true;
        save_sync_state(store.conn(), &state)?;
    }

    Ok(PullOutcome::Applied {
        commit_sha,
        blobs_downloaded,
        report,
    })
}

/// Performs a full two-way sync cycle: fast-forward pull when only remote moved, fast-forward push when only local
/// changed, or three-way structural merge + push when both sides diverged.
///
/// If conflicts remain that are not answered by `resolutions`, returns [`SyncOutcome::NeedsResolution`] without
/// modifying SQLite or the remote branch. Retries once automatically if another writer advances the remote branch
/// mid-merge (`422 FastForwardRejected`).
pub async fn sync_now<R: Remote>(
    store: &Store,
    remote: &R,
    resolutions: &BTreeMap<String, ConflictChoice>,
    message: &str,
) -> Result<SyncOutcome, SyncError> {
    for attempt in 0..2 {
        match sync_once(store, remote, resolutions, message).await {
            Err(SyncError::FastForwardRejected) if attempt == 0 => continue,
            other => return other,
        }
    }
    unreachable!("loop always returns on attempt 1")
}

async fn sync_once<R: Remote>(
    store: &Store,
    remote: &R,
    resolutions: &BTreeMap<String, ConflictChoice>,
    message: &str,
) -> Result<SyncOutcome, SyncError> {
    let mut state = load_sync_state(store.conn())?.ok_or(SyncError::NotConnected)?;

    let repo = repo_ref(&state);
    let local_snap = format::export(store)?;
    let local_hashes: BTreeMap<String, String> = local_snap
        .iter()
        .map(|(p, b)| (p.clone(), content_hash(b)))
        .collect();
    let prev_tree = load_sync_tree(store.conn())?;
    let local_changed =
        state.remote_head_sha.is_none() || !snapshot_matches_tree(&local_hashes, &prev_tree);

    // When local has no uncommitted changes, probe the remote ref with ETag (`If-None-Match`) first so a `304 Not
    // Modified` check on launch or window focus costs zero primary rate limit and skips an extra `repo_info` GET.
    if !local_changed {
        let head = remote.check_head(&repo, state.etag.as_deref()).await?;
        match head {
            HeadCheck::NotModified => return Ok(SyncOutcome::UpToDate),
            HeadCheck::EmptyRepo => {
                ensure_private(remote, &state.repo_owner, &state.repo_name).await?;
                return match push_backup(store, remote, message).await? {
                    PushOutcome::UpToDate => Ok(SyncOutcome::UpToDate),
                    PushOutcome::Pushed {
                        commit_sha,
                        blobs_uploaded,
                        files_deleted,
                    } => Ok(SyncOutcome::Pushed {
                        commit_sha,
                        blobs_uploaded,
                        files_deleted,
                    }),
                };
            }
            HeadCheck::Head { commit_sha, etag } => {
                if state.remote_head_sha.as_deref() == Some(commit_sha.as_str()) {
                    if etag.is_some() && state.etag != etag {
                        state.etag = etag;
                        save_sync_state(store.conn(), &state)?;
                    }
                    return Ok(SyncOutcome::UpToDate);
                }
                ensure_private(remote, &state.repo_owner, &state.repo_name).await?;
                return match pull_restore(store, remote, ImportMode::Replace).await? {
                    PullOutcome::UpToDate | PullOutcome::EmptyRemote => Ok(SyncOutcome::UpToDate),
                    PullOutcome::Applied {
                        commit_sha,
                        blobs_downloaded,
                        report,
                    } => Ok(SyncOutcome::Pulled {
                        commit_sha,
                        blobs_downloaded,
                        report,
                    }),
                };
            }
        }
    }

    ensure_private(remote, &state.repo_owner, &state.repo_name).await?;
    let head = remote.check_head(&repo, None).await?;

    let (remote_commit_sha, remote_etag) = match head {
        HeadCheck::NotModified | HeadCheck::EmptyRepo => {
            return match push_backup(store, remote, message).await? {
                PushOutcome::UpToDate => Ok(SyncOutcome::UpToDate),
                PushOutcome::Pushed {
                    commit_sha,
                    blobs_uploaded,
                    files_deleted,
                } => Ok(SyncOutcome::Pushed {
                    commit_sha,
                    blobs_uploaded,
                    files_deleted,
                }),
            };
        }
        HeadCheck::Head { commit_sha, etag } => (commit_sha, etag),
    };

    let remote_changed = state.remote_head_sha.as_deref() != Some(remote_commit_sha.as_str());

    // Case 2: only local changed -> direct fast-forward push.
    if !remote_changed {
        return match push_backup(store, remote, message).await? {
            PushOutcome::UpToDate => Ok(SyncOutcome::UpToDate),
            PushOutcome::Pushed {
                commit_sha,
                blobs_uploaded,
                files_deleted,
            } => Ok(SyncOutcome::Pushed {
                commit_sha,
                blobs_uploaded,
                files_deleted,
            }),
        };
    }

    // Case 4: diverged! Both local and remote changed since `state.remote_head_sha`.
    let remote_tree = remote.get_tree(&repo, &remote_commit_sha).await?;
    let mut remote_snap = RepoSnapshot::new();
    let mut missing_remote = Vec::new();

    for (path, blob_sha) in &remote_tree.entries {
        if !is_synced_path(path) {
            continue;
        }
        let cached = prev_tree
            .get(path)
            .filter(|prev| &prev.blob_sha == blob_sha)
            .and_then(|prev| {
                local_snap
                    .get(path)
                    .filter(|bytes| content_hash(bytes) == prev.content_hash)
                    .cloned()
            });
        match cached {
            Some(bytes) => {
                remote_snap.insert(path.clone(), bytes);
            }
            None => missing_remote.push((path.clone(), blob_sha.clone())),
        }
    }
    let mut blobs_downloaded = missing_remote.len();
    for (path, bytes) in fetch_snapshot_blobs(remote, &repo, &remote_commit_sha, missing_remote).await? {
        remote_snap.insert(path, bytes);
    }

    // Validate remote before merging so broken human edits surface immediately without touching SQLite.
    format::validate_snapshot(&remote_snap)?;

    // Lazily reconstruct common-ancestor `base_snap`: only fetch a base blob when BOTH sides diverged from it.
    let mut base_snap = RepoSnapshot::new();
    let mut missing_base = Vec::new();
    for (path, prev_entry) in &prev_tree {
        if let Some(lb) = local_snap.get(path)
            && content_hash(lb) == prev_entry.content_hash
        {
            base_snap.insert(path.clone(), lb.clone());
            continue;
        }
        if remote_tree.entries.get(path) == Some(&prev_entry.blob_sha)
            && let Some(rb) = remote_snap.get(path)
        {
            base_snap.insert(path.clone(), rb.clone());
            continue;
        }
        missing_base.push((path.clone(), prev_entry.blob_sha.clone()));
    }
    blobs_downloaded += missing_base.len();
    for (path, bytes) in fetch_blobs_concurrent(remote, &repo, missing_base).await? {
        base_snap.insert(path, bytes);
    }

    let merge = merge::three_way_merge(&base_snap, &local_snap, &remote_snap)?;
    let auto_merged = merge.auto_merged_paths.clone();
    let final_snap = if merge.conflicts.is_empty() {
        merge.merged
    } else if merge
        .conflicts
        .iter()
        .all(|c| resolutions.contains_key(&c.path))
    {
        merge::apply_resolutions(merge, resolutions)?
    } else {
        return Ok(SyncOutcome::NeedsResolution {
            remote_commit_sha,
            conflicts: merge.conflicts,
            auto_merged,
        });
    };

    // Validate merged snapshot before writing anything to SQLite or GitHub.
    format::validate_snapshot(&final_snap)?;
    let report = format::import(store, &final_snap, ImportMode::Replace)?;
    let canonical_snap = format::export(store)?;

    // If the merged canonical snapshot already matches remote byte-for-byte, no merge commit is needed.
    if canonical_snap == remote_snap {
        let mut next_tree = BTreeMap::new();
        for (path, bytes) in &canonical_snap {
            if let Some(blob_sha) = remote_tree.entries.get(path) {
                next_tree.insert(
                    path.clone(),
                    TreeEntry {
                        blob_sha: blob_sha.clone(),
                        content_hash: content_hash(bytes),
                    },
                );
            }
        }
        state.remote_head_sha = Some(remote_commit_sha.clone());
        state.remote_tree_sha = Some(remote_tree.tree_sha);
        state.etag = remote_etag;
        state.last_synced_at = Some(now_rfc3339());
        state.dirty = false;
        save_sync_state(store.conn(), &state)?;
        replace_sync_tree(store.conn(), &next_tree)?;
        return Ok(SyncOutcome::Pulled {
            commit_sha: remote_commit_sha,
            blobs_downloaded,
            report,
        });
    }

    // Build minimal Git tree diff over `remote_tree`.
    let mut updates = Vec::new();
    let mut next_tree = BTreeMap::new();
    let mut blobs_uploaded = 0usize;

    for (path, bytes) in &canonical_snap {
        let hash = content_hash(bytes);
        let blob_sha = if remote_snap.get(path) == Some(bytes)
            && let Some(existing_sha) = remote_tree.entries.get(path)
        {
            existing_sha.clone()
        } else {
            let sha = remote.create_blob(&repo, bytes).await?;
            blobs_uploaded += 1;
            updates.push(TreeUpdate::Upsert {
                path: path.clone(),
                blob_sha: sha.clone(),
            });
            sha
        };
        next_tree.insert(
            path.clone(),
            TreeEntry {
                blob_sha,
                content_hash: hash,
            },
        );
    }

    let mut files_deleted = 0usize;
    for remote_path in remote_snap.keys() {
        if !canonical_snap.contains_key(remote_path) {
            updates.push(TreeUpdate::Delete {
                path: remote_path.clone(),
            });
            files_deleted += 1;
        }
    }

    let new_tree_sha = remote
        .create_tree(&repo, Some(&remote_tree.tree_sha), &updates)
        .await?;
    let new_commit_sha = remote
        .create_commit(&repo, message, &new_tree_sha, &[remote_commit_sha])
        .await?;
    remote.update_ref(&repo, &new_commit_sha, false).await?;

    state.remote_head_sha = Some(new_commit_sha.clone());
    state.remote_tree_sha = Some(new_tree_sha);
    state.etag = None;
    state.last_synced_at = Some(now_rfc3339());
    state.dirty = false;
    save_sync_state(store.conn(), &state)?;
    replace_sync_tree(store.conn(), &next_tree)?;

    Ok(SyncOutcome::MergedAndPushed {
        commit_sha: new_commit_sha,
        blobs_downloaded,
        blobs_uploaded,
        files_deleted,
        auto_merged,
        report,
    })
}

/// Counts how many synced repository files differ locally from the last-synced `sync_tree` (added, modified, or
/// deleted). Returns `0` when sync is not connected or when local data matches `sync_tree`.
pub fn local_pending_count(store: &Store) -> Result<usize, SyncError> {
    let Some(_state) = load_sync_state(store.conn())? else {
        return Ok(0);
    };
    let local_snap = format::export(store)?;
    let prev_tree = load_sync_tree(store.conn())?;
    let mut changed = 0usize;
    for (path, bytes) in &local_snap {
        let hash = content_hash(bytes);
        if prev_tree
            .get(path)
            .is_none_or(|prev| prev.content_hash != hash)
        {
            changed += 1;
        }
    }
    for old_path in prev_tree.keys() {
        if !local_snap.contains_key(old_path) {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Returns true when `table` is a SQLite table whose rows project into the synced GitHub repository.
/// Excludes local caches (`feed`, `places`, `digs`, `notified`, `usage`, `bench_runs`, `change_outcomes`) and sync
/// metadata (`sync_state`, `sync_tree`).
pub fn is_synced_table(table: &str) -> bool {
    matches!(
        table,
        "bank_revs"
            | "masters"
            | "master_revs"
            | "stories"
            | "applications"
            | "status_changes"
            | "rounds"
            | "preps"
            | "debriefs"
            | "covers"
            | "postings"
            | "requirements"
            | "analyses"
            | "draft_events"
            | "companies"
            | "logo_lookups"
            | "practice"
            | "live_runs"
            | "live_turns"
            | "dig_answers"
            | "settings"
    )
}

fn repo_ref(state: &SyncState) -> RepoRef {
    RepoRef {
        owner: state.repo_owner.clone(),
        name: state.repo_name.clone(),
        branch: state.branch.clone(),
    }
}

fn snapshot_matches_tree(
    local_hashes: &BTreeMap<String, String>,
    tree: &BTreeMap<String, TreeEntry>,
) -> bool {
    if local_hashes.len() != tree.len() {
        return false;
    }
    local_hashes
        .iter()
        .all(|(p, h)| tree.get(p).is_some_and(|e| &e.content_hash == h))
}

fn is_boilerplate_path(path: &str) -> bool {
    matches!(
        path,
        "README.md" | "readme.md" | "LICENSE" | "LICENSE.md" | ".gitignore" | ".gitattributes"
    )
}

pub(crate) fn is_synced_path(path: &str) -> bool {
    matches!(path, "README.md" | "gliide.json" | "bank.json" | "settings.json")
        || path.starts_with("masters/")
        || path.starts_with("stories/")
        || path.starts_with("applications/")
        || path.starts_with("postings/")
        || path.starts_with("analyses/")
        || path.starts_with("logos/")
        || path.starts_with("practice/")
        || path.starts_with("digs/")
        || path.starts_with("revisions/")
}

/// Files needed to render and validate the Backup preview manifest (plus human-editable prose).
fn is_preview_path(path: &str) -> bool {
    matches!(path, "gliide.json" | "bank.json" | "settings.json")
        || path.starts_with("masters/")
        || path.starts_with("stories/")
        || path.starts_with("applications/")
}

fn now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    if mo <= 2 {
        y += 1;
    }
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}
