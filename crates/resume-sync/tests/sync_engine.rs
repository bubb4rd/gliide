//! Offline S2 tests for `resume-sync`'s backup, restore, connect, and guardrail engine over an in-memory `MockRemote`
//! implementing GitHub's Git Data API semantics (blobs, trees, commits, refs, ETags, fast-forward checks, privacy).

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use resume_core::story::{Story, StoryKind, StorySource, StoryTheme};
use resume_core::{Bank, Master, Resume, migrate_v1};
use resume_store::{AppStatus, Application, Store};
use resume_sync::{
    HeadCheck, ImportMode, ImportSelection, PullOutcome, PushOutcome, Remote, RemoteTree, RepoInfo,
    RepoKind, RepoRef, SyncError, TreeUpdate, clear_sync_state, connect_existing_repo,
    connect_new_repo, content_hash, export, inspect_repo, load_sync_state, preview_repo,
    pull_restore, pull_restore_selected, push_backup, to_canonical_json,
};

const V1: &str = include_str!("../../../fixtures/banks/jane-doe.v1.json");

fn jane() -> (Bank, Master) {
    let v1: Resume = serde_json::from_str(V1).unwrap();
    let m = migrate_v1(&v1);
    (m.bank, m.master)
}

#[derive(Default)]
struct MockCommit {
    tree_sha: String,
    parents: Vec<String>,
    _message: String,
}

struct MockRepo {
    owner: String,
    name: String,
    default_branch: String,
    private: bool,
    refs: HashMap<String, String>,
    blobs: HashMap<String, Vec<u8>>,
    trees: HashMap<String, BTreeMap<String, String>>,
    commits: HashMap<String, MockCommit>,
    seq: u64,
}

impl MockRepo {
    fn new(owner: &str, name: &str, private: bool, auto_init: bool) -> Self {
        let mut repo = Self {
            owner: owner.into(),
            name: name.into(),
            default_branch: "main".into(),
            private,
            refs: HashMap::new(),
            blobs: HashMap::new(),
            trees: HashMap::new(),
            commits: HashMap::new(),
            seq: 0,
        };
        if auto_init {
            let readme = b"# gliide-data\n".to_vec();
            let blob_sha = content_hash(&readme);
            repo.blobs.insert(blob_sha.clone(), readme);
            let mut entries = BTreeMap::new();
            entries.insert("README.md".into(), blob_sha);
            let tree_sha = repo.next_sha("tree");
            repo.trees.insert(tree_sha.clone(), entries);
            let commit_sha = repo.next_sha("commit");
            repo.commits.insert(
                commit_sha.clone(),
                MockCommit {
                    tree_sha,
                    parents: vec![],
                    _message: "Initial commit".into(),
                },
            );
            repo.refs.insert("main".into(), commit_sha);
        }
        repo
    }

    fn next_sha(&mut self, prefix: &str) -> String {
        self.seq += 1;
        format!("{prefix}-{:06}", self.seq)
    }

    /// Simulates a direct human edit committed on GitHub's web editor.
    fn commit_file(&mut self, branch: &str, path: &str, bytes: Vec<u8>, message: &str) -> String {
        let parent = self.refs.get(branch).cloned();
        let mut entries = parent
            .as_ref()
            .and_then(|c| self.commits.get(c))
            .and_then(|c| self.trees.get(&c.tree_sha))
            .cloned()
            .unwrap_or_default();
        let blob_sha = content_hash(&bytes);
        self.blobs.insert(blob_sha.clone(), bytes);
        entries.insert(path.into(), blob_sha);
        let tree_sha = self.next_sha("tree");
        self.trees.insert(tree_sha.clone(), entries);
        let commit_sha = self.next_sha("commit");
        self.commits.insert(
            commit_sha.clone(),
            MockCommit {
                tree_sha,
                parents: parent.into_iter().collect(),
                _message: message.into(),
            },
        );
        self.refs.insert(branch.into(), commit_sha.clone());
        commit_sha
    }
}

#[derive(Default)]
struct MockRemote {
    inner: Mutex<MockState>,
}

#[derive(Default)]
struct MockState {
    repos: HashMap<(String, String), MockRepo>,
    blobs_uploaded: usize,
    blobs_downloaded: usize,
    commits_created: usize,
    trees_fetched: usize,
    archives_fetched: usize,
    enable_archive: bool,
}

impl MockRemote {
    fn add_repo(&self, owner: &str, name: &str, private: bool, auto_init: bool) {
        let mut s = self.inner.lock().unwrap();
        s.repos.insert(
            (owner.into(), name.into()),
            MockRepo::new(owner, name, private, auto_init),
        );
    }

    fn set_archive_enabled(&self, enabled: bool) {
        self.inner.lock().unwrap().enable_archive = enabled;
    }

    fn reset_fetch_counts(&self) {
        let mut s = self.inner.lock().unwrap();
        s.blobs_downloaded = 0;
        s.trees_fetched = 0;
        s.archives_fetched = 0;
    }

    fn fetch_counts(&self) -> (usize, usize, usize) {
        let s = self.inner.lock().unwrap();
        (s.trees_fetched, s.blobs_downloaded, s.archives_fetched)
    }

    fn set_private(&self, owner: &str, name: &str, private: bool) {
        let mut s = self.inner.lock().unwrap();
        s.repos
            .get_mut(&(owner.into(), name.into()))
            .unwrap()
            .private = private;
    }

    fn human_edit(&self, owner: &str, name: &str, path: &str, bytes: Vec<u8>) -> String {
        let mut s = self.inner.lock().unwrap();
        s.repos
            .get_mut(&(owner.into(), name.into()))
            .unwrap()
            .commit_file("main", path, bytes, "human edit via GitHub")
    }

    fn head_tree_paths(&self, owner: &str, name: &str) -> Vec<String> {
        let s = self.inner.lock().unwrap();
        let r = s.repos.get(&(owner.into(), name.into())).unwrap();
        let head = r.refs.get("main").unwrap();
        let tree_sha = &r.commits[head].tree_sha;
        r.trees[tree_sha].keys().cloned().collect()
    }

    fn counts(&self) -> (usize, usize, usize) {
        let s = self.inner.lock().unwrap();
        (s.blobs_uploaded, s.blobs_downloaded, s.commits_created)
    }
}

impl Remote for MockRemote {
    async fn repo_info(&self, owner: &str, name: &str) -> Result<RepoInfo, SyncError> {
        let s = self.inner.lock().unwrap();
        let r = s
            .repos
            .get(&(owner.into(), name.into()))
            .ok_or_else(|| SyncError::NotFound(format!("{owner}/{name}")))?;
        Ok(RepoInfo {
            owner: r.owner.clone(),
            name: r.name.clone(),
            default_branch: r.default_branch.clone(),
            private: r.private,
            html_url: format!("https://github.com/{}/{}", r.owner, r.name),
            empty: r.refs.is_empty(),
        })
    }

    async fn create_private_repo(
        &self,
        name: &str,
        _description: Option<&str>,
    ) -> Result<RepoInfo, SyncError> {
        let owner = "jane";
        self.add_repo(owner, name, true, true);
        self.repo_info(owner, name).await
    }

    async fn check_head(
        &self,
        repo: &RepoRef,
        etag: Option<&str>,
    ) -> Result<HeadCheck, SyncError> {
        let s = self.inner.lock().unwrap();
        let r = s
            .repos
            .get(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        let Some(sha) = r.refs.get(&repo.branch) else {
            return Ok(HeadCheck::EmptyRepo);
        };
        let current_etag = format!("\"etag-{sha}\"");
        if etag == Some(current_etag.as_str()) {
            return Ok(HeadCheck::NotModified);
        }
        Ok(HeadCheck::Head {
            commit_sha: sha.clone(),
            etag: Some(current_etag),
        })
    }

    async fn get_tree(&self, repo: &RepoRef, commit_sha: &str) -> Result<RemoteTree, SyncError> {
        let mut s = self.inner.lock().unwrap();
        s.trees_fetched += 1;
        let r = s
            .repos
            .get(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        let commit = r
            .commits
            .get(commit_sha)
            .ok_or_else(|| SyncError::NotFound(commit_sha.into()))?;
        let entries = r
            .trees
            .get(&commit.tree_sha)
            .cloned()
            .unwrap_or_default();
        Ok(RemoteTree {
            commit_sha: commit_sha.into(),
            tree_sha: commit.tree_sha.clone(),
            entries,
        })
    }

    async fn get_blob(&self, repo: &RepoRef, blob_sha: &str) -> Result<Vec<u8>, SyncError> {
        let mut s = self.inner.lock().unwrap();
        s.blobs_downloaded += 1;
        let r = s
            .repos
            .get(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        r.blobs
            .get(blob_sha)
            .cloned()
            .ok_or_else(|| SyncError::NotFound(blob_sha.into()))
    }

    async fn create_blob(&self, repo: &RepoRef, bytes: &[u8]) -> Result<String, SyncError> {
        let mut s = self.inner.lock().unwrap();
        s.blobs_uploaded += 1;
        let r = s
            .repos
            .get_mut(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        let sha = content_hash(bytes);
        r.blobs.insert(sha.clone(), bytes.to_vec());
        Ok(sha)
    }

    async fn create_tree(
        &self,
        repo: &RepoRef,
        base_tree: Option<&str>,
        updates: &[TreeUpdate],
    ) -> Result<String, SyncError> {
        let mut s = self.inner.lock().unwrap();
        let r = s
            .repos
            .get_mut(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        let mut entries = base_tree
            .and_then(|b| r.trees.get(b))
            .cloned()
            .unwrap_or_default();
        for u in updates {
            match u {
                TreeUpdate::Upsert { path, blob_sha } => {
                    entries.insert(path.clone(), blob_sha.clone());
                }
                TreeUpdate::Delete { path } => {
                    entries.remove(path);
                }
            }
        }
        let sha = r.next_sha("tree");
        r.trees.insert(sha.clone(), entries);
        Ok(sha)
    }

    async fn create_commit(
        &self,
        repo: &RepoRef,
        message: &str,
        tree_sha: &str,
        parents: &[String],
    ) -> Result<String, SyncError> {
        let mut s = self.inner.lock().unwrap();
        s.commits_created += 1;
        let r = s
            .repos
            .get_mut(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        let sha = r.next_sha("commit");
        r.commits.insert(
            sha.clone(),
            MockCommit {
                tree_sha: tree_sha.into(),
                parents: parents.to_vec(),
                _message: message.into(),
            },
        );
        Ok(sha)
    }

    async fn update_ref(
        &self,
        repo: &RepoRef,
        commit_sha: &str,
        create: bool,
    ) -> Result<(), SyncError> {
        let mut s = self.inner.lock().unwrap();
        let r = s
            .repos
            .get_mut(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        if !create
            && let Some(current) = r.refs.get(&repo.branch)
            && !r.commits[commit_sha].parents.contains(current)
        {
            return Err(SyncError::FastForwardRejected);
        }
        r.refs.insert(repo.branch.clone(), commit_sha.into());
        Ok(())
    }

    async fn seed_empty_repo(
        &self,
        repo: &RepoRef,
        path: &str,
        bytes: &[u8],
        message: &str,
    ) -> Result<String, SyncError> {
        let mut s = self.inner.lock().unwrap();
        s.commits_created += 1;
        let r = s
            .repos
            .get_mut(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        Ok(r.commit_file(&repo.branch, path, bytes.to_vec(), message))
    }

    async fn get_archive(
        &self,
        repo: &RepoRef,
        commit_sha: &str,
    ) -> Result<Option<resume_sync::RepoSnapshot>, SyncError> {
        let mut s = self.inner.lock().unwrap();
        if !s.enable_archive {
            return Ok(None);
        }
        s.archives_fetched += 1;
        let r = s
            .repos
            .get(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        let commit = r
            .commits
            .get(commit_sha)
            .ok_or_else(|| SyncError::NotFound(commit_sha.into()))?;
        let entries = r
            .trees
            .get(&commit.tree_sha)
            .cloned()
            .unwrap_or_default();
        let mut snap = resume_sync::RepoSnapshot::new();
        for (path, blob_sha) in entries {
            if let Some(bytes) = r.blobs.get(&blob_sha) {
                snap.insert(path, bytes.clone());
            }
        }
        Ok(Some(snap))
    }
}

fn sample_store() -> Store {
    let store = Store::open_in_memory().unwrap();
    let (bank, master) = jane();
    store.put_bank(&bank).unwrap();
    store.put_master(&master).unwrap();
    store
        .put_story(&Story {
            id: "story-ci".into(),
            title: "CI integration tests".into(),
            entry: Some("acme".into()),
            bullets: vec![],
            facts: vec![],
            situation: "Orders API regressed.".into(),
            task: "Add CI coverage.".into(),
            action: "Wrote GitHub Actions tests.".into(),
            result: "Caught 14 regressions.".into(),
            skills: vec!["GitHub Actions".into()],
            themes: vec![StoryTheme::Impact],
            source: StorySource {
                kind: StoryKind::Edit,
                at: "2026-12-01T00:00:00Z".into(),
                from: None,
            },
            updated_at: "2026-12-01T00:00:00Z".into(),
        })
        .unwrap();
    store
        .put_application(&Application {
            id: "app-1".into(),
            posting_id: None,
            analysis_id: None,
            date: "2026-12-01".into(),
            company: "Northwind".into(),
            role: "Backend Engineer".into(),
            url: None,
            status: AppStatus::Applied,
            now: Some(64.0),
            projected: Some(82.0),
            on_file: None,
            resume_path: None,
            cover_path: None,
            notes: "Great team.".into(),
            updated_at: String::new(),
        })
        .unwrap();
    store
}

#[tokio::test]
async fn refuses_public_repos_on_inspect_push_and_pull() {
    let remote = MockRemote::default();
    remote.add_repo("jane", "public-resume", false, true);

    let err = inspect_repo(&remote, "jane", "public-resume", None)
        .await
        .unwrap_err();
    assert!(matches!(err, SyncError::PublicRepo { .. }), "{err:?}");

    // Even if a repo starts private and later becomes public on GitHub, push and pull must refuse it.
    let store = sample_store();
    let conn = connect_new_repo(&store, &remote, "gliide-data", None)
        .await
        .unwrap();
    assert!(matches!(conn.push, PushOutcome::Pushed { .. }));

    remote.set_private("jane", "gliide-data", false);
    assert!(matches!(
        push_backup(&store, &remote, "should fail").await,
        Err(SyncError::PublicRepo { .. })
    ));
    assert!(matches!(
        pull_restore(&store, &remote, ImportMode::Upsert).await,
        Err(SyncError::PublicRepo { .. })
    ));
}

#[tokio::test]
async fn backup_restore_incremental_push_and_deletions() {
    let remote = MockRemote::default();
    let mac_a = sample_store();

    // 1. Mac A creates private repo and pushes initial backup.
    let created = connect_new_repo(&mac_a, &remote, "gliide-data", None)
        .await
        .unwrap();
    let PushOutcome::Pushed {
        blobs_uploaded,
        files_deleted,
        ..
    } = created.push
    else {
        panic!("expected initial push");
    };
    assert!(blobs_uploaded >= 5);
    assert_eq!(files_deleted, 0);

    // 2. Pushing again with no changes is a zero-write UpToDate no-op.
    let before = remote.counts();
    assert_eq!(
        push_backup(&mac_a, &remote, "no-op").await.unwrap(),
        PushOutcome::UpToDate
    );
    assert_eq!(remote.counts(), before);

    // 3. Editing only `bank.json` uploads strictly 1 blob!
    let (_, mut bank) = mac_a.bank().unwrap().unwrap();
    bank.name = "Jane Q. Doe II".into();
    mac_a.put_bank(&bank).unwrap();
    let outcome = push_backup(&mac_a, &remote, "update bank").await.unwrap();
    assert!(matches!(
        outcome,
        PushOutcome::Pushed {
            blobs_uploaded: 1,
            files_deleted: 0,
            ..
        }
    ));

    // 4. Deleting a story removes `stories/story-ci.json` from the remote tree.
    mac_a.delete_story("story-ci").unwrap();
    let outcome = push_backup(&mac_a, &remote, "delete story").await.unwrap();
    assert!(matches!(
        outcome,
        PushOutcome::Pushed {
            blobs_uploaded: 0,
            files_deleted: 1,
            ..
        }
    ));
    assert!(
        !remote
            .head_tree_paths("jane", "gliide-data")
            .iter()
            .any(|p| p == "stories/story-ci.json")
    );

    // 5. Fresh Mac B connects and restores identically.
    let mac_b = Store::open_in_memory().unwrap();
    let probe = connect_existing_repo(&mac_b, &remote, "jane", "gliide-data", None)
        .await
        .unwrap();
    assert_eq!(probe.kind, RepoKind::GliideRepo);

    let pulled = pull_restore(&mac_b, &remote, ImportMode::Replace)
        .await
        .unwrap();
    assert!(matches!(
        pulled,
        PullOutcome::Applied { ref report, .. } if report.has_bank && report.masters == 1 && report.applications == 1 && report.stories == 0
    ));
    assert_eq!(export(&mac_a).unwrap(), export(&mac_b).unwrap());

    // 6. Pulling again hits ETag 304 NotModified with zero blob downloads.
    let (_, dl_before, _) = remote.counts();
    assert_eq!(
        pull_restore(&mac_b, &remote, ImportMode::Upsert)
            .await
            .unwrap(),
        PullOutcome::UpToDate
    );
    let (_, dl_after, _) = remote.counts();
    assert_eq!(dl_before, dl_after);
}

#[tokio::test]
async fn seeds_completely_empty_repo_and_detects_concurrent_remote_advance() {
    let remote = MockRemote::default();
    // Manually created empty private repo (0 commits, `auto_init: false`).
    remote.add_repo("jane", "empty-vault", true, false);

    let mac_a = sample_store();
    let probe = connect_existing_repo(&mac_a, &remote, "jane", "empty-vault", None)
        .await
        .unwrap();
    assert_eq!(probe.kind, RepoKind::Empty);
    assert!(probe.head_sha.is_none());

    let pushed = push_backup(&mac_a, &remote, "seed backup").await.unwrap();
    assert!(matches!(pushed, PushOutcome::Pushed { .. }));

    // Mac B restores, edits bank, and pushes commit N+1.
    let mac_b = Store::open_in_memory().unwrap();
    connect_existing_repo(&mac_b, &remote, "jane", "empty-vault", None)
        .await
        .unwrap();
    pull_restore(&mac_b, &remote, ImportMode::Replace)
        .await
        .unwrap();
    let (_, mut b_bank) = mac_b.bank().unwrap().unwrap();
    b_bank.name = "Edited on Mac B".into();
    mac_b.put_bank(&b_bank).unwrap();
    push_backup(&mac_b, &remote, "mac b edit").await.unwrap();

    // Mac A tries to push without pulling -> rejected cleanly with FastForwardRejected.
    let (_, mut a_bank) = mac_a.bank().unwrap().unwrap();
    a_bank.name = "Edited on Mac A".into();
    mac_a.put_bank(&a_bank).unwrap();
    assert!(matches!(
        push_backup(&mac_a, &remote, "stale push").await,
        Err(SyncError::FastForwardRejected)
    ));
}

#[tokio::test]
async fn pulls_valid_human_edit_incrementally_and_rejects_broken_human_edit_safely() {
    let remote = MockRemote::default();
    let store = sample_store();
    connect_new_repo(&store, &remote, "gliide-data", None)
        .await
        .unwrap();

    // Valid direct human edit on GitHub: only 1 blob downloaded on pull!
    let (_, mut bank) = store.bank().unwrap().unwrap();
    bank.name = "Edited in GitHub Web UI".into();
    remote.human_edit(
        "jane",
        "gliide-data",
        "bank.json",
        to_canonical_json(&bank).unwrap(),
    );

    let pulled = pull_restore(&store, &remote, ImportMode::Upsert)
        .await
        .unwrap();
    assert!(
        matches!(pulled, PullOutcome::Applied { blobs_downloaded: 1, .. }),
        "{pulled:?}"
    );
    assert_eq!(store.bank().unwrap().unwrap().1.name, "Edited in GitHub Web UI");
    let good_head = load_sync_state(store.conn())
        .unwrap()
        .unwrap()
        .remote_head_sha
        .unwrap();

    // Broken human edit on GitHub: invalid JSON fails validation and leaves both Store and sync_state untouched.
    remote.human_edit(
        "jane",
        "gliide-data",
        "bank.json",
        b"{ not valid json".to_vec(),
    );
    let err = pull_restore(&store, &remote, ImportMode::Upsert)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, SyncError::Validation { path, .. } if path == "bank.json"),
        "{err:?}"
    );
    assert_eq!(store.bank().unwrap().unwrap().1.name, "Edited in GitHub Web UI");
    assert_eq!(
        load_sync_state(store.conn())
            .unwrap()
            .unwrap()
            .remote_head_sha
            .as_deref(),
        Some(good_head.as_str())
    );
}

#[tokio::test]
async fn preview_repo_and_selective_restore_respect_categories_and_foreign_keys() {
    let remote = MockRemote::default();
    let mac_a = sample_store();
    mac_a
        .put_setting("settings", &serde_json::json!({ "theme": "dark" }))
        .unwrap();
    connect_new_repo(&mac_a, &remote, "gliide-data", None)
        .await
        .unwrap();

    let preview = preview_repo(&remote, "jane", "gliide-data", None)
        .await
        .unwrap();
    assert_eq!(preview.probe.kind, RepoKind::GliideRepo);
    assert!(preview.validation_error.is_none());
    let manifest = preview.manifest.expect("manifest");
    assert!(manifest.has_bank);
    assert!(manifest.owner_name.is_some());
    assert!(manifest.entries > 0);
    assert!(manifest.bullets > 0);
    assert_eq!(manifest.master_titles.len(), 1);
    assert_eq!(manifest.stories, 1);
    assert_eq!(manifest.applications, 1);
    assert!(manifest.has_preferences);

    // Fresh device restoring ONLY experience (no applications, no preferences).
    let exp_only = Store::open_in_memory().unwrap();
    connect_existing_repo(&exp_only, &remote, "jane", "gliide-data", None)
        .await
        .unwrap();
    let pulled = pull_restore_selected(
        &exp_only,
        &remote,
        ImportMode::Replace,
        ImportSelection {
            experience: true,
            applications: false,
            preferences: false,
        },
    )
    .await
    .unwrap();
    assert!(matches!(pulled, PullOutcome::Applied { .. }));
    assert!(exp_only.bank().unwrap().is_some());
    assert_eq!(exp_only.masters().unwrap().len(), 1);
    assert_eq!(exp_only.stories().unwrap().len(), 1);
    assert_eq!(exp_only.applications().unwrap().len(), 0);
    assert!(
        exp_only
            .setting::<serde_json::Value>("settings")
            .unwrap()
            .is_none()
    );

    // Fresh device restoring ONLY applications (no bank/masters — must remain FK-safe!).
    let apps_only = Store::open_in_memory().unwrap();
    connect_existing_repo(&apps_only, &remote, "jane", "gliide-data", None)
        .await
        .unwrap();
    let pulled_apps = pull_restore_selected(
        &apps_only,
        &remote,
        ImportMode::Replace,
        ImportSelection {
            experience: false,
            applications: true,
            preferences: false,
        },
    )
    .await
    .unwrap();
    assert!(matches!(pulled_apps, PullOutcome::Applied { .. }));
    assert!(apps_only.bank().unwrap().is_none());
    assert_eq!(apps_only.applications().unwrap().len(), 1);

    // Disconnect clears sync_state without removing user data.
    clear_sync_state(exp_only.conn()).unwrap();
    assert!(load_sync_state(exp_only.conn()).unwrap().is_none());
    assert!(exp_only.bank().unwrap().is_some());
}

#[tokio::test]
async fn preview_repo_reuses_tree_skips_non_preview_blobs_and_handles_empty_repos() {
    let remote = MockRemote::default();
    // 1. Completely empty repo (0 commits) resolves cleanly with zero tree or blob downloads.
    remote.add_repo("jane", "brand-new", true, false);
    remote.reset_fetch_counts();
    let empty_preview = preview_repo(&remote, "jane", "brand-new", None).await.unwrap();
    assert_eq!(empty_preview.probe.kind, RepoKind::Empty);
    assert!(empty_preview.manifest.is_none());
    assert!(empty_preview.validation_error.is_none());
    assert_eq!(remote.fetch_counts(), (0, 0, 0));

    // 2. Auto-init repo (README.md only) resolves cleanly as Empty with 1 tree fetch and 0 blob downloads.
    remote.add_repo("jane", "readme-only", true, true);
    remote.reset_fetch_counts();
    let boilerplate = preview_repo(&remote, "jane", "readme-only", Some("  ")).await.unwrap();
    assert_eq!(boilerplate.probe.kind, RepoKind::Empty);
    assert!(boilerplate.manifest.is_none());
    assert_eq!(remote.fetch_counts(), (1, 0, 0));

    // 3. Populated repo with many non-preview files (postings/analyses): when archive is unavailable,
    // preview_repo fetches the tree ONCE and skips downloading postings/analyses/README blobs.
    let store = sample_store();
    connect_new_repo(&store, &remote, "gliide-data", None)
        .await
        .unwrap();
    for i in 0..20 {
        remote.human_edit(
            "jane",
            "gliide-data",
            &format!("postings/post-{i}.json"),
            b"{\"ignored_during_blob_preview\":true}".to_vec(),
        );
        remote.human_edit(
            "jane",
            "gliide-data",
            &format!("analyses/ana-{i}.json"),
            b"{\"ignored_during_blob_preview\":true}".to_vec(),
        );
    }

    remote.set_archive_enabled(false);
    remote.reset_fetch_counts();
    let preview = preview_repo(&remote, "jane", "gliide-data", None)
        .await
        .unwrap();
    assert_eq!(preview.probe.kind, RepoKind::GliideRepo);
    assert!(preview.validation_error.is_none());
    let manifest = preview.manifest.expect("manifest");
    assert!(manifest.has_bank);
    assert_eq!(manifest.applications, 1);
    let (trees, blobs, archives) = remote.fetch_counts();
    assert_eq!(trees, 1, "preview_repo should reuse tree from inspect_repo");
    assert_eq!(archives, 0);
    // Only gliide.json, bank.json, masters/*, stories/*, applications/* (5 blobs) — not the 40 postings/analyses or README.md.
    assert_eq!(blobs, 5, "should only fetch preview-relevant blobs");
}

#[tokio::test]
async fn preview_and_fresh_pull_use_single_archive_request_for_large_repos() {
    let remote = MockRemote::default();
    let store = sample_store();
    // Add 10 applications so preview/restore exceeds the archive threshold.
    for i in 2..=11 {
        store
            .put_application(&Application {
                id: format!("app-{i}"),
                posting_id: None,
                analysis_id: None,
                date: "2026-12-02".into(),
                company: format!("Company {i}"),
                role: "Software Engineer".into(),
                url: None,
                status: AppStatus::Applied,
                now: Some(70.0),
                projected: Some(85.0),
                on_file: None,
                resume_path: None,
                cover_path: None,
                notes: String::new(),
                updated_at: String::new(),
            })
            .unwrap();
    }
    connect_new_repo(&store, &remote, "gliide-data", None)
        .await
        .unwrap();

    // Preview uses 1 tree fetch + 1 archive fetch + 0 individual blob fetches.
    remote.set_archive_enabled(true);
    remote.reset_fetch_counts();
    let preview = preview_repo(&remote, "jane", "gliide-data", None)
        .await
        .unwrap();
    assert!(preview.validation_error.is_none());
    assert_eq!(preview.manifest.unwrap().applications, 11);
    assert_eq!(remote.fetch_counts(), (1, 0, 1));

    // Fresh-device restore also uses 1 archive fetch and 0 individual blob fetches.
    let fresh = Store::open_in_memory().unwrap();
    connect_existing_repo(&fresh, &remote, "jane", "gliide-data", None)
        .await
        .unwrap();
    remote.reset_fetch_counts();
    let pulled = pull_restore(&fresh, &remote, ImportMode::Replace)
        .await
        .unwrap();
    assert!(matches!(
        pulled,
        PullOutcome::Applied { ref report, .. } if report.applications == 11 && report.has_bank
    ));
    assert_eq!(remote.fetch_counts(), (1, 0, 1));
    assert_eq!(export(&store).unwrap(), export(&fresh).unwrap());
}

#[tokio::test]
async fn pending_count_and_table_write_hook_track_only_synced_changes() {
    use std::sync::{Arc, Mutex};

    let remote = MockRemote::default();
    let store = sample_store();

    // Disconnected store always reports 0 pending files.
    assert_eq!(resume_sync::local_pending_count(&store).unwrap(), 0);

    connect_new_repo(&store, &remote, "gliide-data", None)
        .await
        .unwrap();
    assert_eq!(resume_sync::local_pending_count(&store).unwrap(), 0);

    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&seen);
    store.on_table_write(move |table| {
        if resume_sync::is_synced_table(table) {
            sink.lock().unwrap().push(table.to_owned());
        }
    });

    // Editing a synced table notifies the hook and increments pending count.
    let (_, mut bank) = store.bank().unwrap().unwrap();
    bank.name = "Updated Name".into();
    store.put_bank(&bank).unwrap();

    assert!(seen.lock().unwrap().iter().any(|t| t == "bank_revs"));
    assert_eq!(resume_sync::local_pending_count(&store).unwrap(), 1);

    // Syncing clears pending count back to 0.
    let synced = resume_sync::sync_now(&store, &remote, &BTreeMap::new(), "auto push")
        .await
        .unwrap();
    assert!(matches!(synced, resume_sync::SyncOutcome::Pushed { .. }));
    assert_eq!(resume_sync::local_pending_count(&store).unwrap(), 0);

    // Unsynced tables are ignored by `is_synced_table`.
    assert!(!resume_sync::is_synced_table("feed"));
    assert!(!resume_sync::is_synced_table("usage"));
    assert!(!resume_sync::is_synced_table("sync_state"));
    assert!(!resume_sync::is_synced_table("sync_tree"));
}
