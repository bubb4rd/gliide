//! Transport-agnostic remote repository interface (`Remote`) implemented by [`crate::github::GitHubClient`] and
//! offline mock remotes in tests.

use std::collections::BTreeMap;
use std::future::Future;

use serde::{Deserialize, Serialize};

use crate::{RepoSnapshot, SyncError};

/// Identifies a remote repository and branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRef {
    pub owner: String,
    pub name: String,
    pub branch: String,
}

/// Authenticated GitHub user profile (`GET /user`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubUser {
    pub login: String,
    pub name: Option<String>,
}

/// Summary metadata for one Git commit (`GET /repos/{owner}/{repo}/git/commits/{sha}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitMeta {
    pub sha: String,
    pub message: String,
    pub committed_at: Option<String>,
}

/// Metadata about a remote repository, including its privacy flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoInfo {
    pub owner: String,
    pub name: String,
    pub default_branch: String,
    pub private: bool,
    pub html_url: String,
    pub empty: bool,
}

/// Result of a conditional head check (`If-None-Match` ETag).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadCheck {
    /// Remote branch has not changed since the provided ETag (`304 Not Modified`).
    NotModified,
    /// Remote repository or branch has no commits yet.
    EmptyRepo,
    /// Current head commit SHA and updated ETag (if returned by the server).
    Head {
        commit_sha: String,
        etag: Option<String>,
    },
}

/// Recursive file listing of a remote commit (`path -> blob_sha`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTree {
    pub commit_sha: String,
    pub tree_sha: String,
    pub entries: BTreeMap<String, String>,
}

/// One path mutation inside an atomic Git tree update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeUpdate {
    Upsert { path: String, blob_sha: String },
    Delete { path: String },
}

/// Remote Git hosting operations needed by the sync engine (Git Data API semantics).
pub trait Remote: Send + Sync {
    fn repo_info(
        &self,
        owner: &str,
        name: &str,
    ) -> impl Future<Output = Result<RepoInfo, SyncError>> + Send;

    fn create_private_repo(
        &self,
        name: &str,
        description: Option<&str>,
    ) -> impl Future<Output = Result<RepoInfo, SyncError>> + Send;

    fn check_head(
        &self,
        repo: &RepoRef,
        etag: Option<&str>,
    ) -> impl Future<Output = Result<HeadCheck, SyncError>> + Send;

    fn get_tree(
        &self,
        repo: &RepoRef,
        commit_sha: &str,
    ) -> impl Future<Output = Result<RemoteTree, SyncError>> + Send;

    fn get_blob(
        &self,
        repo: &RepoRef,
        blob_sha: &str,
    ) -> impl Future<Output = Result<Vec<u8>, SyncError>> + Send;

    fn create_blob(
        &self,
        repo: &RepoRef,
        bytes: &[u8],
    ) -> impl Future<Output = Result<String, SyncError>> + Send;

    fn create_tree(
        &self,
        repo: &RepoRef,
        base_tree: Option<&str>,
        updates: &[TreeUpdate],
    ) -> impl Future<Output = Result<String, SyncError>> + Send;

    fn create_commit(
        &self,
        repo: &RepoRef,
        message: &str,
        tree_sha: &str,
        parents: &[String],
    ) -> impl Future<Output = Result<String, SyncError>> + Send;

    /// Fast-forwards `repo.branch` to `commit_sha` (or creates the branch ref when `create` is true).
    /// Must fail with [`SyncError::FastForwardRejected`] if the branch moved concurrently.
    fn update_ref(
        &self,
        repo: &RepoRef,
        commit_sha: &str,
        create: bool,
    ) -> impl Future<Output = Result<(), SyncError>> + Send;

    /// Seeds a completely empty repository (0 commits) by creating an initial file on `repo.branch`, returning the
    /// created commit SHA. Used only when a user links a manually-created empty repo (`auto_init: false`).
    fn seed_empty_repo(
        &self,
        repo: &RepoRef,
        path: &str,
        bytes: &[u8],
        message: &str,
    ) -> impl Future<Output = Result<String, SyncError>> + Send;

    /// Returns commit metadata (subject line and commit timestamp) for `commit_sha`.
    fn commit_meta(
        &self,
        _repo: &RepoRef,
        commit_sha: &str,
    ) -> impl Future<Output = Result<CommitMeta, SyncError>> + Send {
        let sha = commit_sha.to_owned();
        async move {
            Ok(CommitMeta {
                sha,
                message: String::new(),
                committed_at: None,
            })
        }
    }

    /// Optional fast-path to download the full synced snapshot for `commit_sha` in a single archive request
    /// (for example GitHub's `/tarball/{commit_sha}`). Returns `Ok(None)` when unsupported or unavailable so
    /// callers seamlessly fall back to [`Remote::get_blob`].
    fn get_archive(
        &self,
        _repo: &RepoRef,
        _commit_sha: &str,
    ) -> impl Future<Output = Result<Option<RepoSnapshot>, SyncError>> + Send {
        async { Ok(None) }
    }
}
