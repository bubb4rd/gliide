//! GitHub private-repo data store and sync for gliide (`docs/github-sync.md`).
//!
//! `gliide.sqlite` stays the fast local runtime store and cache. This crate projects canonical, portable user data
//! into deterministic, human-readable JSON files (`RepoSnapshot`), validates incoming snapshots (including direct
//! human edits) before touching SQLite, imports them transactionally, tracks local sync state, and syncs atomically
//! over the GitHub REST + Git Data API.

pub mod engine;
pub mod format;
pub mod github;
pub mod merge;
pub mod remote;
pub mod state;

use std::collections::BTreeMap;

pub use engine::{
    ConnectResult, PullOutcome, PushOutcome, RepoKind, RepoPreview, RepoProbe, SyncOutcome,
    connect_existing_repo, connect_new_repo, ensure_private, inspect_repo, is_synced_table,
    local_pending_count, preview_repo, pull_restore, pull_restore_selected, push_backup, sync_now,
};
pub use format::{
    BackupManifest, FORMAT_VERSION, ImportMode, ImportReport, ImportSelection, LogoIndex, LogoMeta,
    Manifest, ParsedSnapshot, PortableSettings, content_hash, export, import, import_selected,
    to_canonical_json, validate_snapshot,
};
pub use github::{
    DeviceCode, DevicePoll, GitHubClient, poll_device_flow_once, start_device_flow,
};
pub use merge::{Conflict, ConflictChoice, MergeResult, apply_resolutions, three_way_merge};
pub use remote::{CommitMeta, GitHubUser, HeadCheck, Remote, RemoteTree, RepoInfo, RepoRef, TreeUpdate};
pub use state::{
    SyncState, TreeEntry, clear_sync_state, ensure_sync_tables, load_sync_state, load_sync_tree,
    mark_dirty, replace_sync_tree, save_sync_state,
};

/// A deterministic repository snapshot: POSIX-style relative paths (`bank.json`, `masters/swe.json`, …) to UTF-8 bytes.
pub type RepoSnapshot = BTreeMap<String, Vec<u8>>;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("store: {0}")]
    Store(#[from] resume_store::StoreError),
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error(
        "repo format version {found} is newer than this gliide supports (up to {supported}): update gliide before syncing"
    )]
    UnsupportedFormat { found: u32, supported: u32 },
    #[error("{path}: {message}")]
    Validation { path: String, message: String },
    #[error(
        "refusing to sync with public repository `{owner}/{name}`: gliide only syncs to private repositories to protect your resume and interview notes"
    )]
    PublicRepo { owner: String, name: String },
    #[error("GitHub sync is not connected")]
    NotConnected,
    #[error("GitHub authentication failed or lacks repository Contents permission")]
    Unauthorized,
    #[error("not found: {0}")]
    NotFound(String),
    #[error("remote branch changed since the last sync; pull before pushing")]
    FastForwardRejected,
    #[error("GitHub rate limit reached")]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("GitHub sign-in expired; start sign-in again")]
    AuthExpired,
    #[error("GitHub sign-in was cancelled")]
    AuthDenied,
    #[error("network error: {0}")]
    Http(String),
    #[error("GitHub API error: {0}")]
    Remote(String),
}
