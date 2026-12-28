//! GitHub private-repo backup, restore, and two-way sync over `resume-sync` (`docs/github-sync.md`).
//!
//! Tokens live strictly in the OS credential store (`keyring`: macOS Keychain, Windows Credential Manager, or Linux
//! secret service) and are never written to `gliide.sqlite`, `settings.json`, logs, or the synced repository.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use resume_store::Store;
use resume_sync::{
    BackupManifest, ConflictChoice, DevicePoll, GitHubClient, ImportMode, ImportReport,
    ImportSelection, PullOutcome, PushOutcome, RepoKind, SyncError, SyncOutcome, clear_sync_state,
    connect_existing_repo, connect_new_repo, load_sync_state, local_pending_count, mark_dirty,
    poll_device_flow_once, preview_repo, pull_restore_selected, push_backup, start_device_flow,
    sync_now as run_sync_now,
};
use serde::{Deserialize, Serialize};

use crate::dto::{
    SyncAccountView, SyncActionResult, SyncBackupManifest, SyncConflictChoice, SyncConflictView,
    SyncDevicePoll, SyncDevicePollState, SyncDeviceStart, SyncImportReport, SyncImportSelection,
    SyncLiveState, SyncNowOutcome, SyncNowResult, SyncRepoKind, SyncRepoOption, SyncRepoPreview,
    SyncRestoreMode, SyncRestoreResult, SyncStatusView,
};
use crate::error::{AppError, Result};
use crate::state::{App, Event, IDENTIFIER, lock};

const KEYCHAIN_ACCOUNT: &str = "github-sync-token";
const ACCOUNT_SETTING: &str = "sync_account";
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(45);
/// Coalesces burst SQLite writes inside one user action before computing `pending_files`.
const WRITE_SETTLE: Duration = Duration::from_millis(500);
/// Wait after the last durable write before automatically pushing changes to GitHub.
const AUTO_PUSH_DEBOUNCE: Duration = Duration::from_secs(30);
/// Maximum wait from the first dirty write during continuous editing before pushing.
const AUTO_PUSH_MAX_WAIT: Duration = Duration::from_secs(120);
/// Minimum interval between ETag-based pull checks on window focus.
const FOCUS_THROTTLE: Duration = Duration::from_secs(120);
/// Upper bound on the best-effort push when the user quits the app.
const QUIT_FLUSH_TIMEOUT: Duration = Duration::from_secs(3);

/// Live in-memory sync lifecycle state held on `App`.
#[derive(Debug, Default)]
pub struct SyncLive {
    pub syncing: bool,
    pub pending_files: u32,
    pub offline: Option<String>,
    pub attention: Option<String>,
    pub conflicts: Vec<SyncConflictView>,
    pub data_rev: u32,
    pub last_focus_check: Option<Instant>,
    pub auto_paused: bool,
    pub has_token: Option<bool>,
}

/// Ensures `sync_live.syncing` is reset and emitted even when an operation returns early with `Err`.
struct SyncingGuard<'a> {
    app: &'a App,
}

impl<'a> SyncingGuard<'a> {
    fn enter(app: &'a App) -> Self {
        lock(&app.sync_live).syncing = true;
        emit_status(app);
        Self { app }
    }
}

impl Drop for SyncingGuard<'_> {
    fn drop(&mut self) {
        lock(&self.app.sync_live).syncing = false;
        emit_status(self.app);
    }
}

/// Optional GitHub OAuth App / GitHub App client ID for Device Flow sign-in (set at compile time or runtime via
/// `GLIIDE_GITHUB_CLIENT_ID`). When absent, the UI seamlessly guides the user through a Fine-Grained PAT.
fn github_client_id() -> Option<String> {
    std::env::var("GLIIDE_GITHUB_CLIENT_ID")
        .ok()
        .or_else(|| option_env!("GLIIDE_GITHUB_CLIENT_ID").map(str::to_owned))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoredAccount {
    login: String,
    name: Option<String>,
}

fn keychain_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS Keychain"
    } else if cfg!(target_os = "windows") {
        "Windows Credential Manager"
    } else {
        "the system keyring"
    }
}

fn keyring_entry() -> Result<keyring::Entry> {
    keyring::Entry::new(IDENTIFIER, KEYCHAIN_ACCOUNT)
        .map_err(|e| AppError::other(format!("Couldn't access {}: {e}", keychain_label())))
}

fn save_token(token: &str) -> Result<()> {
    keyring_entry()?
        .set_password(token)
        .map_err(|e| AppError::other(format!("Couldn't save token in {}: {e}", keychain_label())))
}

fn load_token() -> Result<Option<String>> {
    match keyring_entry()?.get_password() {
        Ok(tok) if !tok.trim().is_empty() => Ok(Some(tok)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(AppError::other(format!(
            "Couldn't read token from {}: {e}",
            keychain_label()
        ))),
    }
}

fn delete_token() {
    if let Ok(entry) = keyring_entry() {
        let _ = entry.delete_credential();
    }
}

fn require_token() -> Result<String> {
    load_token()?.ok_or_else(|| {
        AppError::other("Sign in to GitHub first before accessing your private repository.")
    })
}

async fn require_token_async() -> Result<String> {
    tokio::task::spawn_blocking(require_token).await?
}

async fn save_token_async(token: String) -> Result<()> {
    tokio::task::spawn_blocking(move || save_token(&token)).await?
}

fn normalize_branch(branch: Option<&str>) -> Option<&str> {
    branch.map(str::trim).filter(|s| !s.is_empty())
}

fn save_account(app: &App, login: &str, name: Option<String>) -> Result<()> {
    lock(&app.store).put_setting(
        ACCOUNT_SETTING,
        &StoredAccount {
            login: login.to_owned(),
            name,
        },
    )?;
    Ok(())
}

fn clear_account(app: &App) -> Result<()> {
    lock(&app.store).put_setting::<Option<StoredAccount>>(ACCOUNT_SETTING, &None)?;
    Ok(())
}

fn load_account(app: &App) -> Option<StoredAccount> {
    lock(&app.store)
        .setting::<Option<StoredAccount>>(ACCOUNT_SETTING)
        .ok()
        .flatten()
        .flatten()
}

/// Reads local sync status without making any network calls.
pub fn status(app: &App) -> Result<SyncStatusView> {
    let has_token = load_token().unwrap_or(None).is_some();
    lock(&app.sync_live).has_token = Some(has_token);
    status_with_token(app, has_token)
}

fn status_cached(app: &App) -> Result<SyncStatusView> {
    let cached = lock(&app.sync_live).has_token;
    let has_token = match cached {
        Some(v) => v,
        None => {
            let v = load_token().unwrap_or(None).is_some();
            lock(&app.sync_live).has_token = Some(v);
            v
        }
    };
    status_with_token(app, has_token)
}

fn status_with_token(app: &App, has_token: bool) -> Result<SyncStatusView> {
    let state = {
        let store = lock(&app.store);
        load_sync_state(store.conn())?
    };
    let account = load_account(app);
    let (repo_owner, repo_name, branch, html_url, last_synced_at, dirty) = match state {
        Some(s) => {
            let url = format!("https://github.com/{}/{}", s.repo_owner, s.repo_name);
            (
                Some(s.repo_owner),
                Some(s.repo_name),
                Some(s.branch),
                Some(url),
                s.last_synced_at,
                s.dirty,
            )
        }
        None => (None, None, None, None, None, false),
    };
    let connected = has_token && repo_owner.is_some() && repo_name.is_some();
    let live = lock(&app.sync_live);
    let live_state = if !connected {
        SyncLiveState::Disconnected
    } else if live.syncing {
        SyncLiveState::Syncing
    } else if !live.conflicts.is_empty() || live.attention.is_some() {
        SyncLiveState::Attention
    } else if live.offline.is_some() {
        SyncLiveState::Offline
    } else if live.pending_files > 0 || dirty {
        SyncLiveState::Pending
    } else {
        SyncLiveState::Idle
    };
    let error = live.attention.clone().or_else(|| live.offline.clone());
    let pending_files = if connected { live.pending_files } else { 0 };
    let conflicts = if connected {
        live.conflicts.clone()
    } else {
        vec![]
    };
    let data_rev = live.data_rev;
    drop(live);

    Ok(SyncStatusView {
        has_token,
        login: account.map(|a| a.login),
        device_flow_available: github_client_id().is_some(),
        keychain_label: keychain_label().to_owned(),
        repo_owner,
        repo_name,
        branch,
        html_url,
        last_synced_at,
        dirty,
        state: live_state,
        pending_files,
        conflicts,
        error,
        data_rev,
    })
}

fn emit_status(app: &App) {
    if let Ok(view) = status_cached(app) {
        (app.emit)(Event::Sync(&view));
    }
}

fn clear_live_errors(app: &App, bumped_data: bool) {
    let mut live = lock(&app.sync_live);
    live.pending_files = 0;
    live.offline = None;
    live.attention = None;
    live.conflicts.clear();
    live.auto_paused = false;
    if bumped_data {
        live.data_rev = live.data_rev.wrapping_add(1);
    }
}

fn record_sync_error(app: &App, err: &SyncError) {
    let is_offline = matches!(err, SyncError::Http(_) | SyncError::RateLimited { .. });
    let msg = crate::error::sync_error_message(err);
    let mut live = lock(&app.sync_live);
    if is_offline {
        live.offline = Some(msg);
    } else {
        live.offline = None;
        live.attention = Some(msg);
        live.auto_paused = true;
    }
}

/// Validates a Fine-Grained Personal Access Token, saves it in the OS credential store, and lists private repos.
pub async fn auth_pat(app: &Arc<App>, token: String) -> Result<SyncAccountView> {
    let trimmed = token.trim().to_owned();
    if trimmed.is_empty() {
        return Err(AppError::other("Paste a GitHub Personal Access Token first."));
    }
    let client = GitHubClient::new(trimmed.clone())?;
    let user = client.authenticated_user().await?;
    let repos = client.list_private_repos().await?;
    save_token_async(trimmed).await?;
    lock(&app.sync_live).has_token = Some(true);
    save_account(app, &user.login, user.name.clone())?;
    emit_status(app);
    Ok(account_view(user.login, user.name, repos))
}

/// Starts GitHub OAuth Device Flow.
pub async fn device_start() -> Result<SyncDeviceStart> {
    let client_id = github_client_id().ok_or_else(|| {
        AppError::other(
            "GitHub OAuth Device Flow isn't configured in this build. Use a Fine-Grained Personal Access Token instead.",
        )
    })?;
    let code = start_device_flow(&client_id, "repo").await?;
    Ok(SyncDeviceStart {
        device_code: code.device_code,
        user_code: code.user_code,
        verification_uri: code.verification_uri,
        expires_in: code.expires_in as u32,
        interval: code.interval.max(5) as u32,
    })
}

/// Polls GitHub OAuth Device Flow once; on authorization stores the token in the OS Keychain and lists private repos.
pub async fn device_poll(
    app: &Arc<App>,
    device_code: String,
    interval: u32,
) -> Result<SyncDevicePoll> {
    let client_id = github_client_id().ok_or_else(|| {
        AppError::other("GitHub OAuth Device Flow isn't configured in this build.")
    })?;
    match poll_device_flow_once(&client_id, &device_code, u64::from(interval.max(5))).await? {
        DevicePoll::Pending { interval_secs } => Ok(SyncDevicePoll {
            state: SyncDevicePollState::Pending,
            next_interval: interval_secs as u32,
            account: None,
        }),
        DevicePoll::Authorized { access_token } => {
            let client = GitHubClient::new(access_token.clone())?;
            let user = client.authenticated_user().await?;
            let repos = client.list_private_repos().await?;
            save_token_async(access_token).await?;
            lock(&app.sync_live).has_token = Some(true);
            save_account(app, &user.login, user.name.clone())?;
            emit_status(app);
            Ok(SyncDevicePoll {
                state: SyncDevicePollState::Authorized,
                next_interval: interval,
                account: Some(account_view(user.login, user.name, repos)),
            })
        }
    }
}

/// Lists the authenticated GitHub user and their accessible private repositories.
pub async fn list_repos(app: &Arc<App>) -> Result<SyncAccountView> {
    let token = require_token_async().await?;
    let client = GitHubClient::new(token)?;
    let user = client.authenticated_user().await?;
    let repos = client.list_private_repos().await?;
    save_account(app, &user.login, user.name.clone())?;
    Ok(account_view(user.login, user.name, repos))
}

/// Verifies `{owner}/{name}` is private and reads a validated preview of its gliide backup without writing to SQLite.
pub async fn preview(
    owner: String,
    name: String,
    branch: Option<String>,
) -> Result<SyncRepoPreview> {
    let token = require_token_async().await?;
    let client = GitHubClient::new(token)?;
    let branch_clean = normalize_branch(branch.as_deref());
    let prev = tokio::time::timeout(
        PREVIEW_TIMEOUT,
        preview_repo(&client, owner.trim(), name.trim(), branch_clean),
    )
    .await
    .map_err(|_| {
        AppError::other(
            "Timed out while checking the GitHub repository. Check your connection and try again.",
        )
    })??;
    Ok(SyncRepoPreview {
        owner: prev.probe.info.owner,
        name: prev.probe.info.name,
        branch: prev.probe.branch,
        html_url: prev.probe.info.html_url,
        kind: map_repo_kind(prev.probe.kind),
        commit_sha: prev.probe.head_sha,
        commit_message: prev.commit_message,
        commit_at: prev.commit_at,
        manifest: prev.manifest.map(map_manifest),
        validation_error: prev.validation_error,
    })
}

/// Creates a brand-new private repository and pushes the current local data to it in one atomic commit.
pub async fn create_repo(
    app: &Arc<App>,
    name: String,
    description: Option<String>,
) -> Result<SyncActionResult> {
    let _guard = app.sync_lane.lock().await;
    let _syncing = SyncingGuard::enter(app);
    let token = require_token_async().await?;
    let repo_name = name.trim().to_owned();
    if repo_name.is_empty() {
        return Err(AppError::other("Enter a repository name first (for example, gliide-data)."));
    }
    let store_path = require_store_path(app)?;
    let handle = tokio::runtime::Handle::current();
    let res = tokio::task::spawn_blocking(move || -> Result<resume_sync::ConnectResult> {
        let store = Store::open(&store_path)?;
        let client = GitHubClient::new(token)?;
        Ok(handle.block_on(connect_new_repo(
            &store,
            &client,
            &repo_name,
            description.as_deref(),
        ))?)
    })
    .await??;

    clear_live_errors(app, false);
    drop(_syncing);
    let (commit_sha, message) = match res.push {
        PushOutcome::UpToDate => (
            None,
            format!("Connected private repo {}/{}.", res.info.owner, res.info.name),
        ),
        PushOutcome::Pushed {
            commit_sha,
            blobs_uploaded,
            ..
        } => (
            Some(commit_sha),
            format!(
                "Created private repo {}/{} and backed up {} {}.",
                res.info.owner,
                res.info.name,
                blobs_uploaded,
                if blobs_uploaded == 1 { "file" } else { "files" }
            ),
        ),
    };
    Ok(SyncActionResult {
        status: status(app)?,
        commit_sha,
        message,
    })
}

/// Connects to an existing private repository and restores the selected categories into `gliide.sqlite`.
pub async fn restore_repo(
    app: &Arc<App>,
    owner: String,
    name: String,
    branch: Option<String>,
    mode: SyncRestoreMode,
    selection: SyncImportSelection,
) -> Result<SyncRestoreResult> {
    let _guard = app.sync_lane.lock().await;
    let _syncing = SyncingGuard::enter(app);
    let sel = ImportSelection {
        experience: selection.experience,
        applications: selection.applications,
        preferences: selection.preferences,
    };
    if sel.is_empty() {
        return Err(AppError::other("Select at least one category to restore."));
    }
    let token = require_token_async().await?;
    let store_path = require_store_path(app)?;
    let owner_t = owner.trim().to_owned();
    let name_t = name.trim().to_owned();
    let branch_t = normalize_branch(branch.as_deref()).map(str::to_owned);
    let import_mode = match mode {
        SyncRestoreMode::Replace => ImportMode::Replace,
        SyncRestoreMode::Upsert => ImportMode::Upsert,
    };

    let handle = tokio::runtime::Handle::current();
    let outcome = tokio::task::spawn_blocking(move || -> Result<PullOutcome> {
        let store = Store::open(&store_path)?;
        let client = GitHubClient::new(token)?;
        let existing = load_sync_state(store.conn())?;
        let already_linked = existing.as_ref().is_some_and(|s| {
            s.repo_owner.eq_ignore_ascii_case(&owner_t)
                && s.repo_name.eq_ignore_ascii_case(&name_t)
                && branch_t.as_deref().is_none_or(|b| b == s.branch)
        });
        if !already_linked {
            handle.block_on(connect_existing_repo(
                &store,
                &client,
                &owner_t,
                &name_t,
                branch_t.as_deref(),
            ))?;
        }
        Ok(handle.block_on(pull_restore_selected(&store, &client, import_mode, sel))?)
    })
    .await??;

    let applied = matches!(outcome, PullOutcome::Applied { .. });
    let _ = app.reload_after_sync()?;
    clear_live_errors(app, applied);
    if applied {
        (app.emit)(Event::Logos);
        tokio::spawn(crate::logo::fetch_logos(Arc::clone(app)));
    }
    drop(_syncing);

    match outcome {
        PullOutcome::EmptyRemote => Err(AppError::other(
            "This repository doesn't have a gliide backup yet.",
        )),
        PullOutcome::UpToDate => Ok(SyncRestoreResult {
            status: status(app)?,
            report: empty_report(),
            commit_sha: None,
            blobs_downloaded: 0,
            message: "This device is already up to date with GitHub.".to_owned(),
        }),
        PullOutcome::Applied {
            commit_sha,
            blobs_downloaded,
            report,
        } => {
            let msg = format_restore_summary(&report);
            Ok(SyncRestoreResult {
                status: status(app)?,
                report: map_report(report),
                commit_sha: Some(commit_sha),
                blobs_downloaded: blobs_downloaded as u32,
                message: msg,
            })
        }
    }
}

/// Pushes current local data to the linked private repository.
pub async fn push(app: &Arc<App>, message: Option<String>) -> Result<SyncActionResult> {
    let _guard = app.sync_lane.lock().await;
    let _syncing = SyncingGuard::enter(app);
    let token = require_token_async().await?;
    let store_path = require_store_path(app)?;
    let commit_msg = message
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("sync: backup from {}", os_tag()));

    let handle = tokio::runtime::Handle::current();
    let outcome = tokio::task::spawn_blocking(move || -> std::result::Result<PushOutcome, SyncError> {
        let store = Store::open(&store_path)?;
        let client = GitHubClient::new(token)?;
        handle.block_on(push_backup(&store, &client, &commit_msg))
    })
    .await?;

    let outcome = match outcome {
        Ok(o) => {
            clear_live_errors(app, false);
            o
        }
        Err(e) => {
            record_sync_error(app, &e);
            return Err(e.into());
        }
    };
    drop(_syncing);
    push_action_result(app, outcome)
}

/// Connects to an existing empty private repository (`private == true`) and pushes the initial backup in one commit.
pub async fn connect_and_push(
    app: &Arc<App>,
    owner: String,
    name: String,
    branch: Option<String>,
) -> Result<SyncActionResult> {
    let _guard = app.sync_lane.lock().await;
    let _syncing = SyncingGuard::enter(app);
    let token = require_token_async().await?;
    let store_path = require_store_path(app)?;
    let owner_t = owner.trim().to_owned();
    let name_t = name.trim().to_owned();
    let branch_t = normalize_branch(branch.as_deref()).map(str::to_owned);
    let commit_msg = format!("sync: initialize gliide data from {}", os_tag());

    let handle = tokio::runtime::Handle::current();
    let outcome = tokio::task::spawn_blocking(move || -> Result<PushOutcome> {
        let store = Store::open(&store_path)?;
        let client = GitHubClient::new(token)?;
        handle.block_on(connect_existing_repo(
            &store,
            &client,
            &owner_t,
            &name_t,
            branch_t.as_deref(),
        ))?;
        Ok(handle.block_on(push_backup(&store, &client, &commit_msg))?)
    })
    .await??;

    clear_live_errors(app, false);
    drop(_syncing);
    push_action_result(app, outcome)
}

fn push_action_result(app: &App, outcome: PushOutcome) -> Result<SyncActionResult> {
    let (commit_sha, msg) = match outcome {
        PushOutcome::UpToDate => (None, "GitHub is already up to date.".to_owned()),
        PushOutcome::Pushed {
            commit_sha,
            blobs_uploaded,
            files_deleted,
        } => (
            Some(commit_sha),
            format!(
                "Backed up {} {} to GitHub{}.",
                blobs_uploaded,
                if blobs_uploaded == 1 { "file" } else { "files" },
                if files_deleted > 0 {
                    format!(" ({files_deleted} removed)")
                } else {
                    String::new()
                }
            ),
        ),
    };
    Ok(SyncActionResult {
        status: status(app)?,
        commit_sha,
        message: msg,
    })
}

/// Runs a full two-way sync cycle (pull, push, or three-way structural merge).
pub async fn sync_now(
    app: &Arc<App>,
    resolutions: HashMap<String, SyncConflictChoice>,
) -> Result<SyncNowResult> {
    let _guard = app.sync_lane.lock().await;
    let _syncing = SyncingGuard::enter(app);
    let token = require_token_async().await?;
    let store_path = require_store_path(app)?;
    let res_map: BTreeMap<String, ConflictChoice> = resolutions
        .into_iter()
        .map(|(path, choice)| {
            let mapped = match choice {
                SyncConflictChoice::KeepLocal => ConflictChoice::KeepLocal,
                SyncConflictChoice::KeepRemote => ConflictChoice::KeepRemote,
                SyncConflictChoice::KeepBoth => ConflictChoice::KeepBoth,
            };
            (path, mapped)
        })
        .collect();
    let commit_msg = format!("sync: update from {}", os_tag());

    let handle = tokio::runtime::Handle::current();
    let outcome = tokio::task::spawn_blocking(move || -> std::result::Result<SyncOutcome, SyncError> {
        let store = Store::open(&store_path)?;
        let client = GitHubClient::new(token)?;
        handle.block_on(run_sync_now(&store, &client, &res_map, &commit_msg))
    })
    .await?;

    let outcome = match outcome {
        Ok(o) => o,
        Err(e) => {
            record_sync_error(app, &e);
            return Err(e.into());
        }
    };

    let result = apply_sync_outcome(app, outcome)?;
    drop(_syncing);
    Ok(SyncNowResult {
        status: status(app)?,
        ..result
    })
}

fn apply_sync_outcome(app: &Arc<App>, outcome: SyncOutcome) -> Result<SyncNowResult> {
    match outcome {
        SyncOutcome::UpToDate => {
            clear_live_errors(app, false);
            Ok(SyncNowResult {
                outcome: SyncNowOutcome::UpToDate,
                status: status_cached(app)?,
                message: "Everything is up to date.".to_owned(),
                conflicts: vec![],
                auto_merged: vec![],
            })
        }
        SyncOutcome::Pulled { report, .. } => {
            let _ = app.reload_after_sync()?;
            clear_live_errors(app, true);
            (app.emit)(Event::Logos);
            tokio::spawn(crate::logo::fetch_logos(Arc::clone(app)));
            Ok(SyncNowResult {
                outcome: SyncNowOutcome::Pulled,
                status: status_cached(app)?,
                message: format!(
                    "Pulled latest changes from GitHub ({}).",
                    format_restore_summary(&report)
                ),
                conflicts: vec![],
                auto_merged: vec![],
            })
        }
        SyncOutcome::Pushed { blobs_uploaded, .. } => {
            clear_live_errors(app, false);
            Ok(SyncNowResult {
                outcome: SyncNowOutcome::Pushed,
                status: status_cached(app)?,
                message: format!(
                    "Pushed {} {} to GitHub.",
                    blobs_uploaded,
                    if blobs_uploaded == 1 { "file" } else { "files" }
                ),
                conflicts: vec![],
                auto_merged: vec![],
            })
        }
        SyncOutcome::MergedAndPushed {
            auto_merged,
            blobs_uploaded,
            ..
        } => {
            let _ = app.reload_after_sync()?;
            clear_live_errors(app, true);
            (app.emit)(Event::Logos);
            tokio::spawn(crate::logo::fetch_logos(Arc::clone(app)));
            Ok(SyncNowResult {
                outcome: SyncNowOutcome::Merged,
                status: status_cached(app)?,
                message: format!(
                    "Merged local and GitHub changes and pushed {} {}.",
                    blobs_uploaded,
                    if blobs_uploaded == 1 { "file" } else { "files" }
                ),
                conflicts: vec![],
                auto_merged,
            })
        }
        SyncOutcome::NeedsResolution {
            conflicts,
            auto_merged,
            ..
        } => {
            let views: Vec<SyncConflictView> = conflicts
                .into_iter()
                .map(|c| SyncConflictView {
                    can_keep_both: c.supports_keep_both,
                    path: c.path,
                    detail: c.summary,
                })
                .collect();
            let message = format!(
                "{} {} changed on both this device and GitHub. Choose which version to keep.",
                views.len(),
                if views.len() == 1 { "file" } else { "files" }
            );
            {
                let mut live = lock(&app.sync_live);
                live.offline = None;
                live.attention = Some(message.clone());
                live.conflicts = views.clone();
                live.auto_paused = true;
            }
            Ok(SyncNowResult {
                outcome: SyncNowOutcome::Conflicts,
                status: status_cached(app)?,
                message,
                conflicts: views,
                auto_merged,
            })
        }
    }
}

/// Unlinks the local repository (and optionally removes the GitHub token from the OS credential store).
pub fn disconnect(app: &App, forget_token: bool) -> Result<SyncStatusView> {
    {
        let store = lock(&app.store);
        clear_sync_state(store.conn())?;
    }
    if forget_token {
        delete_token();
        clear_account(app)?;
        lock(&app.sync_live).has_token = Some(false);
    }
    clear_live_errors(app, false);
    let view = status(app)?;
    (app.emit)(Event::Sync(&view));
    Ok(view)
}

/// Computes how many synced files differ locally from `sync_tree` and updates `sync_live.pending_files` (plus SQLite
/// `sync_state.dirty`). Runs off the async runtime on a blocking thread.
async fn refresh_pending(app: &Arc<App>) -> u32 {
    let Some(store_path) = app.store_path.clone() else {
        return 0;
    };
    let count = tokio::task::spawn_blocking(move || -> u32 {
        let Ok(store) = Store::open(&store_path) else {
            return 0;
        };
        let n = local_pending_count(&store).unwrap_or(0);
        if n > 0 {
            let _ = mark_dirty(store.conn(), true);
        }
        u32::try_from(n).unwrap_or(u32::MAX)
    })
    .await
    .unwrap_or(0);
    let changed = {
        let mut live = lock(&app.sync_live);
        let prev = live.pending_files;
        live.pending_files = count;
        prev != count
    };
    if changed {
        emit_status(app);
    }
    count
}

fn is_connected_cached(app: &App) -> bool {
    let has_token = match lock(&app.sync_live).has_token {
        Some(v) => v,
        None => {
            let v = load_token().unwrap_or(None).is_some();
            lock(&app.sync_live).has_token = Some(v);
            v
        }
    };
    if !has_token {
        return false;
    }
    let store = lock(&app.store);
    load_sync_state(store.conn()).ok().flatten().is_some()
}

/// Runs one silent background sync cycle if connected and not paused on user-actionable errors/conflicts.
async fn run_background_sync(app: &Arc<App>, reason: &str) {
    if !is_connected_cached(app) {
        return;
    }
    if lock(&app.sync_live).auto_paused {
        return;
    }
    let Ok(_guard) = app.sync_lane.try_lock() else {
        return;
    };
    if lock(&app.sync_live).auto_paused {
        return;
    }
    let _syncing = SyncingGuard::enter(app);
    let Ok(Some(token)) = tokio::task::spawn_blocking(|| load_token().unwrap_or(None)).await else {
        lock(&app.sync_live).has_token = Some(false);
        return;
    };
    let Some(store_path) = app.store_path.clone() else {
        return;
    };
    let commit_msg = format!("sync: auto-{reason} from {}", os_tag());
    let handle = tokio::runtime::Handle::current();
    let res = tokio::task::spawn_blocking(move || -> std::result::Result<SyncOutcome, SyncError> {
        let store = Store::open(&store_path)?;
        let client = GitHubClient::new(token)?;
        handle.block_on(run_sync_now(&store, &client, &BTreeMap::new(), &commit_msg))
    })
    .await;

    match res {
        Ok(Ok(outcome)) => {
            let _ = apply_sync_outcome(app, outcome);
        }
        Ok(Err(SyncError::NotConnected)) => {
            clear_live_errors(app, false);
        }
        Ok(Err(e)) => {
            record_sync_error(app, &e);
        }
        Err(_) => {}
    }
}

/// Automatic sync lifecycle (`docs/github-sync.md`):
/// 1. Pull on launch (non-blocking).
/// 2. Watch SQLite writes on synced tables, update `pending_files` immediately, and auto-push 30 s after the last
///    write (capped at 2 min during continuous editing).
pub async fn schedule(app: Arc<App>) {
    let _ = refresh_pending(&app).await;
    emit_status(&app);
    run_background_sync(&app, "launch").await;

    loop {
        app.sync_notify.notified().await;
        if !is_connected_cached(&app) {
            continue;
        }
        // Coalesce burst writes within one action, then compute real pending file count.
        tokio::time::sleep(WRITE_SETTLE).await;
        let pending = refresh_pending(&app).await;
        if pending == 0 {
            continue;
        }

        let first_dirty = Instant::now();
        let max_deadline = first_dirty + AUTO_PUSH_MAX_WAIT;
        let mut debounce_deadline = (Instant::now() + AUTO_PUSH_DEBOUNCE).min(max_deadline);
        let mut last_count_check = Instant::now();

        loop {
            tokio::select! {
                _ = app.sync_notify.notified() => {
                    debounce_deadline = (Instant::now() + AUTO_PUSH_DEBOUNCE).min(max_deadline);
                    if last_count_check.elapsed() >= Duration::from_secs(2) {
                        last_count_check = Instant::now();
                        let _ = refresh_pending(&app).await;
                    }
                }
                _ = tokio::time::sleep_until(tokio::time::Instant::from_std(debounce_deadline)) => {
                    break;
                }
            }
        }

        if !lock(&app.sync_live).auto_paused && refresh_pending(&app).await > 0 {
            run_background_sync(&app, "push").await;
        }
    }
}

/// Throttled pull on window focus (at most once every 2 minutes, using ETag `If-None-Match`).
pub async fn on_focus(app: Arc<App>) {
    if !is_connected_cached(&app) {
        return;
    }
    {
        let mut live = lock(&app.sync_live);
        if live.syncing || live.auto_paused {
            return;
        }
        if live
            .last_focus_check
            .is_some_and(|at| at.elapsed() < FOCUS_THROTTLE)
        {
            return;
        }
        live.last_focus_check = Some(Instant::now());
    }
    run_background_sync(&app, "focus").await;
}

/// Returns true when the app has pending local changes that should get a bounded best-effort push on quit.
pub fn has_pending_quit_flush(app: &App) -> bool {
    if !is_connected_cached(app) {
        return false;
    }
    let live = lock(&app.sync_live);
    if live.auto_paused {
        return false;
    }
    if live.pending_files > 0 {
        return true;
    }
    drop(live);
    let store = lock(&app.store);
    load_sync_state(store.conn())
        .ok()
        .flatten()
        .is_some_and(|s| s.dirty)
}

/// Best-effort push on app quit, bounded to 3 seconds so quit never stalls offline or on slow networks.
pub async fn flush_on_quit(app: Arc<App>) {
    let _ = tokio::time::timeout(QUIT_FLUSH_TIMEOUT, run_background_sync(&app, "quit")).await;
}

fn require_store_path(app: &App) -> Result<std::path::PathBuf> {
    app.store_path
        .clone()
        .ok_or_else(|| AppError::other("GitHub sync requires a local gliide database on disk."))
}

fn os_tag() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "windows") {
        "Windows"
    } else {
        "desktop"
    }
}

fn account_view(
    login: String,
    name: Option<String>,
    repos: Vec<resume_sync::RepoInfo>,
) -> SyncAccountView {
    SyncAccountView {
        login,
        name,
        repos: repos
            .into_iter()
            .map(|r| SyncRepoOption {
                owner: r.owner,
                name: r.name,
                default_branch: r.default_branch,
                html_url: r.html_url,
                empty: r.empty,
            })
            .collect(),
    }
}

fn map_repo_kind(k: RepoKind) -> SyncRepoKind {
    match k {
        RepoKind::Empty => SyncRepoKind::Empty,
        RepoKind::GliideRepo => SyncRepoKind::GliideRepo,
        RepoKind::OtherFiles => SyncRepoKind::OtherFiles,
    }
}

fn map_manifest(m: BackupManifest) -> SyncBackupManifest {
    SyncBackupManifest {
        has_bank: m.has_bank,
        owner_name: m.owner_name,
        entries: m.entries as u32,
        bullets: m.bullets as u32,
        master_titles: m.master_titles,
        stories: m.stories as u32,
        applications: m.applications as u32,
        rounds: m.rounds as u32,
        debriefs: m.debriefs as u32,
        has_preferences: m.has_preferences,
    }
}

fn map_report(r: ImportReport) -> SyncImportReport {
    SyncImportReport {
        has_bank: r.has_bank,
        masters: r.masters as u32,
        stories: r.stories as u32,
        applications: r.applications as u32,
        rounds: r.rounds as u32,
        debriefs: r.debriefs as u32,
    }
}

fn empty_report() -> SyncImportReport {
    SyncImportReport {
        has_bank: false,
        masters: 0,
        stories: 0,
        applications: 0,
        rounds: 0,
        debriefs: 0,
    }
}

fn format_restore_summary(r: &ImportReport) -> String {
    let mut parts = Vec::new();
    if r.has_bank {
        parts.push("1 bank".to_owned());
    }
    if r.masters > 0 {
        parts.push(format!(
            "{} {}",
            r.masters,
            if r.masters == 1 { "master" } else { "masters" }
        ));
    }
    if r.stories > 0 {
        parts.push(format!(
            "{} {}",
            r.stories,
            if r.stories == 1 { "story" } else { "stories" }
        ));
    }
    if r.applications > 0 {
        parts.push(format!(
            "{} {}",
            r.applications,
            if r.applications == 1 {
                "application"
            } else {
                "applications"
            }
        ));
    }
    if parts.is_empty() {
        "Restored preferences from GitHub".to_owned()
    } else {
        format!("Restored {}", parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use resume_sync::{SyncState, save_sync_state};

    use super::*;

    fn test_app() -> App {
        let store = Store::open_in_memory().unwrap();
        App::new(store, Box::new(|_| {})).unwrap()
    }

    fn connect_row(app: &App) {
        let store = lock(&app.store);
        save_sync_state(
            store.conn(),
            &SyncState {
                repo_owner: "jane".into(),
                repo_name: "gliide-data".into(),
                branch: "main".into(),
                remote_head_sha: Some("abc123".into()),
                remote_tree_sha: Some("tree123".into()),
                etag: Some("\"etag1\"".into()),
                last_synced_at: Some("2026-12-28T00:00:00Z".into()),
                dirty: false,
            },
        )
        .unwrap();
    }

    #[test]
    fn normalize_branch_ignores_blank_values() {
        assert_eq!(normalize_branch(None), None);
        assert_eq!(normalize_branch(Some("")), None);
        assert_eq!(normalize_branch(Some("   ")), None);
        assert_eq!(normalize_branch(Some(" main ")), Some("main"));
    }

    #[test]
    fn live_sync_states_and_error_classification() {
        let app = test_app();

        // Not connected -> Disconnected.
        let view = status_with_token(&app, false).unwrap();
        assert_eq!(view.state, SyncLiveState::Disconnected);

        // Connected without token -> still Disconnected.
        connect_row(&app);
        assert_eq!(
            status_with_token(&app, false).unwrap().state,
            SyncLiveState::Disconnected
        );

        // Connected + token -> Idle.
        assert_eq!(
            status_with_token(&app, true).unwrap().state,
            SyncLiveState::Idle
        );

        // Pending files -> Pending.
        lock(&app.sync_live).pending_files = 2;
        let pending = status_with_token(&app, true).unwrap();
        assert_eq!(pending.state, SyncLiveState::Pending);
        assert_eq!(pending.pending_files, 2);

        // Transient network error -> Offline, does NOT auto-pause.
        record_sync_error(&app, &SyncError::Http("connection reset".into()));
        let offline = status_with_token(&app, true).unwrap();
        assert_eq!(offline.state, SyncLiveState::Offline);
        assert!(!lock(&app.sync_live).auto_paused);
        assert!(offline.error.is_some());

        // Validation error -> Attention and pauses auto-push.
        record_sync_error(
            &app,
            &SyncError::Validation {
                path: "bank.json".into(),
                message: "duplicate id".into(),
            },
        );
        let attention = status_with_token(&app, true).unwrap();
        assert_eq!(attention.state, SyncLiveState::Attention);
        assert!(lock(&app.sync_live).auto_paused);

        // Syncing takes precedence while in flight.
        lock(&app.sync_live).syncing = true;
        assert_eq!(
            status_with_token(&app, true).unwrap().state,
            SyncLiveState::Syncing
        );
        lock(&app.sync_live).syncing = false;

        // Clearing errors bumps data_rev on pull and returns to Idle.
        clear_live_errors(&app, true);
        let clean = status_with_token(&app, true).unwrap();
        assert_eq!(clean.state, SyncLiveState::Idle);
        assert_eq!(clean.pending_files, 0);
        assert_eq!(clean.data_rev, 1);
        assert!(clean.error.is_none());
        assert!(!lock(&app.sync_live).auto_paused);
    }
}
