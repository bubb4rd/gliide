//! Local sync metadata (`sync_state` and `sync_tree`), stored in `gliide.sqlite` and never exported to GitHub.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::SyncError;

const SYNC_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS sync_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    repo_owner TEXT NOT NULL,
    repo_name TEXT NOT NULL,
    branch TEXT NOT NULL,
    remote_head_sha TEXT,
    remote_tree_sha TEXT,
    etag TEXT,
    last_synced_at TEXT,
    dirty INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS sync_tree (
    path TEXT PRIMARY KEY,
    blob_sha TEXT NOT NULL,
    content_hash TEXT NOT NULL
);
"#;

/// Local connection and sync progress for the linked GitHub repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    pub repo_owner: String,
    pub repo_name: String,
    pub branch: String,
    pub remote_head_sha: Option<String>,
    pub remote_tree_sha: Option<String>,
    pub etag: Option<String>,
    pub last_synced_at: Option<String>,
    pub dirty: bool,
}

/// One file in the last-synced common-ancestor tree (`sync_tree`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeEntry {
    pub blob_sha: String,
    pub content_hash: String,
}

/// Ensures `sync_state` and `sync_tree` exist in `conn` (idempotent; does not alter `PRAGMA user_version`).
pub fn ensure_sync_tables(conn: &Connection) -> Result<(), SyncError> {
    conn.execute_batch(SYNC_SCHEMA)?;
    Ok(())
}

/// Loads the linked repository's sync state, or `None` when sync is not configured.
pub fn load_sync_state(conn: &Connection) -> Result<Option<SyncState>, SyncError> {
    ensure_sync_tables(conn)?;
    let row = conn
        .query_row(
            "SELECT repo_owner, repo_name, branch, remote_head_sha, remote_tree_sha, etag, last_synced_at, dirty
             FROM sync_state WHERE id = 1",
            [],
            |r| {
                Ok(SyncState {
                    repo_owner: r.get(0)?,
                    repo_name: r.get(1)?,
                    branch: r.get(2)?,
                    remote_head_sha: r.get(3)?,
                    remote_tree_sha: r.get(4)?,
                    etag: r.get(5)?,
                    last_synced_at: r.get(6)?,
                    dirty: r.get::<_, i64>(7)? != 0,
                })
            },
        )
        .optional()?;
    Ok(row)
}

/// Saves or updates the singleton `sync_state` row.
pub fn save_sync_state(conn: &Connection, state: &SyncState) -> Result<(), SyncError> {
    ensure_sync_tables(conn)?;
    conn.execute(
        "INSERT INTO sync_state (id, repo_owner, repo_name, branch, remote_head_sha, remote_tree_sha, etag, last_synced_at, dirty)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET
           repo_owner = excluded.repo_owner,
           repo_name = excluded.repo_name,
           branch = excluded.branch,
           remote_head_sha = excluded.remote_head_sha,
           remote_tree_sha = excluded.remote_tree_sha,
           etag = excluded.etag,
           last_synced_at = excluded.last_synced_at,
           dirty = excluded.dirty",
        params![
            state.repo_owner,
            state.repo_name,
            state.branch,
            state.remote_head_sha,
            state.remote_tree_sha,
            state.etag,
            state.last_synced_at,
            i64::from(state.dirty),
        ],
    )?;
    Ok(())
}

/// Marks the local store dirty (or clean) if sync is configured.
pub fn mark_dirty(conn: &Connection, dirty: bool) -> Result<(), SyncError> {
    ensure_sync_tables(conn)?;
    conn.execute(
        "UPDATE sync_state SET dirty = ?1 WHERE id = 1",
        params![i64::from(dirty)],
    )?;
    Ok(())
}

/// Loads the last-synced tree map (`path -> TreeEntry`).
pub fn load_sync_tree(conn: &Connection) -> Result<BTreeMap<String, TreeEntry>, SyncError> {
    ensure_sync_tables(conn)?;
    let mut stmt = conn.prepare("SELECT path, blob_sha, content_hash FROM sync_tree ORDER BY path")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            TreeEntry {
                blob_sha: r.get(1)?,
                content_hash: r.get(2)?,
            },
        ))
    })?;
    let mut map = BTreeMap::new();
    for row in rows {
        let (path, entry) = row?;
        map.insert(path, entry);
    }
    Ok(map)
}

/// Atomically replaces `sync_tree` with `tree`.
pub fn replace_sync_tree(
    conn: &Connection,
    tree: &BTreeMap<String, TreeEntry>,
) -> Result<(), SyncError> {
    ensure_sync_tables(conn)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM sync_tree", [])?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO sync_tree (path, blob_sha, content_hash) VALUES (?1, ?2, ?3)",
        )?;
        for (path, entry) in tree {
            stmt.execute(params![path, entry.blob_sha, entry.content_hash])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Clears `sync_state` and `sync_tree` (disconnects the repository without touching any user data).
pub fn clear_sync_state(conn: &Connection) -> Result<(), SyncError> {
    ensure_sync_tables(conn)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM sync_state", [])?;
    tx.execute("DELETE FROM sync_tree", [])?;
    tx.commit()?;
    Ok(())
}
