//! GitHub REST + Git Data API client (`Remote` implementation) and OAuth Device Flow over `reqwest`.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, ETAG, IF_NONE_MATCH, RETRY_AFTER, USER_AGENT};
use reqwest::{Client, Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::SyncError;
use crate::remote::{CommitMeta, GitHubUser, HeadCheck, Remote, RemoteTree, RepoInfo, RepoRef, TreeUpdate};

const DEFAULT_API_BASE: &str = "https://api.github.com";
const DEFAULT_AUTH_BASE: &str = "https://github.com";
const API_VERSION_HEADER: &str = "X-GitHub-Api-Version";
const API_VERSION: &str = "2022-11-28";
const APP_USER_AGENT: &str = "gliide-sync";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// GitHub API client backed by a bearer token (OAuth Device Flow token or Fine-Grained PAT).
#[derive(Clone, Debug)]
pub struct GitHubClient {
    http: Client,
    api_base: String,
    token: String,
}

impl GitHubClient {
    /// Creates a client targeting `https://api.github.com` authenticated with `token`.
    pub fn new(token: impl Into<String>) -> Result<Self, SyncError> {
        Self::with_api_base(DEFAULT_API_BASE, token)
    }

    /// Creates a client targeting a custom API base URL (e.g. GitHub Enterprise Server or a local test server).
    pub fn with_api_base(
        api_base: impl Into<String>,
        token: impl Into<String>,
    ) -> Result<Self, SyncError> {
        let http = Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| SyncError::Http(e.to_string()))?;
        Ok(Self {
            http,
            api_base: api_base.into().trim_end_matches('/').to_owned(),
            token: token.into(),
        })
    }

    /// Returns the authenticated GitHub user (`GET /user`).
    pub async fn authenticated_user(&self) -> Result<GitHubUser, SyncError> {
        let resp = self.send(Method::GET, "/user", None, None).await?;
        let v = Self::read_json(resp).await?;
        let login = v
            .get("login")
            .and_then(Value::as_str)
            .ok_or_else(|| SyncError::Remote("user response missing login".into()))?
            .to_owned();
        let name = v
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        Ok(GitHubUser { login, name })
    }

    /// Lists private repositories accessible to the authenticated user, most recently updated first.
    /// Public repositories are never returned.
    pub async fn list_private_repos(&self) -> Result<Vec<RepoInfo>, SyncError> {
        let resp = self
            .send(
                Method::GET,
                "/user/repos?visibility=private&affiliation=owner,collaborator&sort=updated&per_page=50",
                None,
                None,
            )
            .await?;
        let v = Self::read_json(resp).await?;
        let arr = v
            .as_array()
            .ok_or_else(|| SyncError::Remote("list_private_repos response was not an array".into()))?;
        let mut repos = Vec::new();
        for item in arr {
            if let Ok(info) = parse_repo_info(item)
                && info.private
            {
                repos.push(info);
            }
        }
        Ok(repos)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        if_none_match: Option<&str>,
    ) -> Result<Response, SyncError> {
        let url = format!("{}{}", self.api_base, path);
        let mut req = self
            .http
            .request(method, &url)
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .header(ACCEPT, "application/vnd.github+json")
            .header(API_VERSION_HEADER, API_VERSION)
            .header(USER_AGENT, APP_USER_AGENT);
        if let Some(etag) = if_none_match {
            req = req.header(IF_NONE_MATCH, etag);
        }
        if let Some(payload) = body {
            let bytes = serde_json::to_vec(payload)?;
            req = req
                .header(CONTENT_TYPE, "application/json")
                .body(bytes);
        }
        req.send().await.map_err(|e| SyncError::Http(e.to_string()))
    }

    async fn read_json(resp: Response) -> Result<Value, SyncError> {
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| SyncError::Http(e.to_string()))?;
        if status.is_success() {
            return serde_json::from_slice(&bytes).map_err(SyncError::from);
        }
        Err(map_error(status, &headers, &bytes))
    }
}

impl Remote for GitHubClient {
    async fn repo_info(&self, owner: &str, name: &str) -> Result<RepoInfo, SyncError> {
        let resp = self
            .send(Method::GET, &format!("/repos/{owner}/{name}"), None, None)
            .await?;
        let v = Self::read_json(resp).await?;
        parse_repo_info(&v)
    }

    async fn create_private_repo(
        &self,
        name: &str,
        description: Option<&str>,
    ) -> Result<RepoInfo, SyncError> {
        let payload = json!({
            "name": name,
            "description": description.unwrap_or("Private gliide career data backup and sync"),
            "private": true,
            "auto_init": true,
        });
        let resp = self
            .send(Method::POST, "/user/repos", Some(&payload), None)
            .await?;
        let v = Self::read_json(resp).await?;
        parse_repo_info(&v)
    }

    async fn check_head(
        &self,
        repo: &RepoRef,
        etag: Option<&str>,
    ) -> Result<HeadCheck, SyncError> {
        let path = format!(
            "/repos/{}/{}/git/ref/heads/{}",
            repo.owner, repo.name, repo.branch
        );
        let resp = self.send(Method::GET, &path, None, etag).await?;
        let status = resp.status();
        if status == StatusCode::NOT_MODIFIED {
            return Ok(HeadCheck::NotModified);
        }
        if status == StatusCode::NOT_FOUND || status == StatusCode::CONFLICT {
            return Ok(HeadCheck::EmptyRepo);
        }
        let next_etag = resp
            .headers()
            .get(ETAG)
            .and_then(|h| h.to_str().ok())
            .map(str::to_owned);
        let v = Self::read_json(resp).await?;
        let commit_sha = v
            .get("object")
            .and_then(|o| o.get("sha"))
            .and_then(Value::as_str)
            .ok_or_else(|| SyncError::Remote("git ref response missing object.sha".into()))?
            .to_owned();
        Ok(HeadCheck::Head {
            commit_sha,
            etag: next_etag,
        })
    }

    async fn get_tree(&self, repo: &RepoRef, commit_sha: &str) -> Result<RemoteTree, SyncError> {
        let commit_resp = self
            .send(
                Method::GET,
                &format!(
                    "/repos/{}/{}/git/commits/{commit_sha}",
                    repo.owner, repo.name
                ),
                None,
                None,
            )
            .await?;
        let commit_json = Self::read_json(commit_resp).await?;
        let tree_sha = commit_json
            .get("tree")
            .and_then(|t| t.get("sha"))
            .and_then(Value::as_str)
            .ok_or_else(|| SyncError::Remote("git commit response missing tree.sha".into()))?
            .to_owned();

        let tree_resp = self
            .send(
                Method::GET,
                &format!(
                    "/repos/{}/{}/git/trees/{tree_sha}?recursive=1",
                    repo.owner, repo.name
                ),
                None,
                None,
            )
            .await?;
        let tree_json = Self::read_json(tree_resp).await?;
        if tree_json
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            return Err(SyncError::Remote(
                "remote repository tree was truncated by GitHub API".into(),
            ));
        }

        let mut entries = BTreeMap::new();
        if let Some(items) = tree_json.get("tree").and_then(Value::as_array) {
            for item in items {
                if item.get("type").and_then(Value::as_str) != Some("blob") {
                    continue;
                }
                if let (Some(path), Some(sha)) = (
                    item.get("path").and_then(Value::as_str),
                    item.get("sha").and_then(Value::as_str),
                ) {
                    entries.insert(path.to_owned(), sha.to_owned());
                }
            }
        }
        Ok(RemoteTree {
            commit_sha: commit_sha.to_owned(),
            tree_sha,
            entries,
        })
    }

    async fn get_blob(&self, repo: &RepoRef, blob_sha: &str) -> Result<Vec<u8>, SyncError> {
        let resp = self
            .send(
                Method::GET,
                &format!("/repos/{}/{}/git/blobs/{blob_sha}", repo.owner, repo.name),
                None,
                None,
            )
            .await?;
        let v = Self::read_json(resp).await?;
        let content = v
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| SyncError::Remote("git blob response missing content".into()))?;
        let encoding = v
            .get("encoding")
            .and_then(Value::as_str)
            .unwrap_or("base64");
        if encoding == "base64" {
            let cleaned: String = content.chars().filter(|c| !c.is_ascii_whitespace()).collect();
            BASE64
                .decode(cleaned.as_bytes())
                .map_err(|e| SyncError::Remote(format!("invalid base64 in blob {blob_sha}: {e}")))
        } else {
            Ok(content.as_bytes().to_vec())
        }
    }

    async fn create_blob(&self, repo: &RepoRef, bytes: &[u8]) -> Result<String, SyncError> {
        let payload = json!({
            "content": BASE64.encode(bytes),
            "encoding": "base64",
        });
        let resp = self
            .send(
                Method::POST,
                &format!("/repos/{}/{}/git/blobs", repo.owner, repo.name),
                Some(&payload),
                None,
            )
            .await?;
        let v = Self::read_json(resp).await?;
        v.get("sha")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| SyncError::Remote("create_blob response missing sha".into()))
    }

    async fn create_tree(
        &self,
        repo: &RepoRef,
        base_tree: Option<&str>,
        updates: &[TreeUpdate],
    ) -> Result<String, SyncError> {
        let items: Vec<Value> = updates
            .iter()
            .map(|u| match u {
                TreeUpdate::Upsert { path, blob_sha } => json!({
                    "path": path,
                    "mode": "100644",
                    "type": "blob",
                    "sha": blob_sha,
                }),
                TreeUpdate::Delete { path } => json!({
                    "path": path,
                    "mode": "100644",
                    "type": "blob",
                    "sha": Value::Null,
                }),
            })
            .collect();
        let payload = match base_tree {
            Some(base) => json!({ "base_tree": base, "tree": items }),
            None => json!({ "tree": items }),
        };
        let resp = self
            .send(
                Method::POST,
                &format!("/repos/{}/{}/git/trees", repo.owner, repo.name),
                Some(&payload),
                None,
            )
            .await?;
        let v = Self::read_json(resp).await?;
        v.get("sha")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| SyncError::Remote("create_tree response missing sha".into()))
    }

    async fn create_commit(
        &self,
        repo: &RepoRef,
        message: &str,
        tree_sha: &str,
        parents: &[String],
    ) -> Result<String, SyncError> {
        let payload = json!({
            "message": message,
            "tree": tree_sha,
            "parents": parents,
        });
        let resp = self
            .send(
                Method::POST,
                &format!("/repos/{}/{}/git/commits", repo.owner, repo.name),
                Some(&payload),
                None,
            )
            .await?;
        let v = Self::read_json(resp).await?;
        v.get("sha")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| SyncError::Remote("create_commit response missing sha".into()))
    }

    async fn update_ref(
        &self,
        repo: &RepoRef,
        commit_sha: &str,
        create: bool,
    ) -> Result<(), SyncError> {
        let resp = if create {
            let payload = json!({
                "ref": format!("refs/heads/{}", repo.branch),
                "sha": commit_sha,
            });
            self.send(
                Method::POST,
                &format!("/repos/{}/{}/git/refs", repo.owner, repo.name),
                Some(&payload),
                None,
            )
            .await?
        } else {
            let payload = json!({
                "sha": commit_sha,
                "force": false,
            });
            self.send(
                Method::PATCH,
                &format!(
                    "/repos/{}/{}/git/refs/heads/{}",
                    repo.owner, repo.name, repo.branch
                ),
                Some(&payload),
                None,
            )
            .await?
        };
        if resp.status() == StatusCode::UNPROCESSABLE_ENTITY {
            return Err(SyncError::FastForwardRejected);
        }
        let _ = Self::read_json(resp).await?;
        Ok(())
    }

    async fn seed_empty_repo(
        &self,
        repo: &RepoRef,
        path: &str,
        bytes: &[u8],
        message: &str,
    ) -> Result<String, SyncError> {
        let payload = json!({
            "message": message,
            "content": BASE64.encode(bytes),
            "branch": repo.branch,
        });
        let resp = self
            .send(
                Method::PUT,
                &format!("/repos/{}/{}/contents/{path}", repo.owner, repo.name),
                Some(&payload),
                None,
            )
            .await?;
        let v = Self::read_json(resp).await?;
        v.get("commit")
            .and_then(|c| c.get("sha"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| SyncError::Remote("seed_empty_repo response missing commit.sha".into()))
    }

    async fn commit_meta(&self, repo: &RepoRef, commit_sha: &str) -> Result<CommitMeta, SyncError> {
        let resp = self
            .send(
                Method::GET,
                &format!(
                    "/repos/{}/{}/git/commits/{commit_sha}",
                    repo.owner, repo.name
                ),
                None,
                None,
            )
            .await?;
        let v = Self::read_json(resp).await?;
        let message = v
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_owned();
        let committed_at = v
            .get("committer")
            .and_then(|c| c.get("date"))
            .and_then(Value::as_str)
            .or_else(|| v.get("author").and_then(|a| a.get("date")).and_then(Value::as_str))
            .map(str::to_owned);
        Ok(CommitMeta {
            sha: commit_sha.to_owned(),
            message,
            committed_at,
        })
    }
}

fn parse_repo_info(v: &Value) -> Result<RepoInfo, SyncError> {
    let owner = v
        .get("owner")
        .and_then(|o| o.get("login"))
        .and_then(Value::as_str)
        .ok_or_else(|| SyncError::Remote("repo response missing owner.login".into()))?
        .to_owned();
    let name = v
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| SyncError::Remote("repo response missing name".into()))?
        .to_owned();
    let default_branch = v
        .get("default_branch")
        .and_then(Value::as_str)
        .unwrap_or("main")
        .to_owned();
    let private = v
        .get("private")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let html_url = v
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let empty = v.get("size").and_then(Value::as_u64).unwrap_or(0) == 0;
    Ok(RepoInfo {
        owner,
        name,
        default_branch,
        private,
        html_url,
        empty,
    })
}

fn map_error(status: StatusCode, headers: &reqwest::header::HeaderMap, body: &[u8]) -> SyncError {
    let msg = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).trim().to_owned());

    let retry_after = headers
        .get(RETRY_AFTER)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    let rate_remaining = headers
        .get("x-ratelimit-remaining")
        .and_then(|h| h.to_str().ok());

    match status {
        StatusCode::TOO_MANY_REQUESTS => SyncError::RateLimited {
            retry_after_secs: retry_after,
        },
        StatusCode::FORBIDDEN if rate_remaining == Some("0") || retry_after.is_some() => {
            SyncError::RateLimited {
                retry_after_secs: retry_after,
            }
        }
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => SyncError::Unauthorized,
        StatusCode::NOT_FOUND => SyncError::NotFound(msg),
        _ => SyncError::Remote(format!("HTTP {}: {msg}", status.as_u16())),
    }
}

// --- OAuth Device Flow (RFC 8628, zero backend) ---

/// Response from `POST /login/device/code` shown to the user while they authorize gliide on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

/// Result of one Device Flow poll (`POST /login/oauth/access_token`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePoll {
    Authorized { access_token: String },
    Pending { interval_secs: u64 },
}

/// Starts GitHub's OAuth Device Flow for `client_id` and `scope` (e.g. `"repo"` for an OAuth App, or `""` for a
/// GitHub App with per-repository permissions).
pub async fn start_device_flow(client_id: &str, scope: &str) -> Result<DeviceCode, SyncError> {
    start_device_flow_at(DEFAULT_AUTH_BASE, client_id, scope).await
}

pub async fn start_device_flow_at(
    auth_base: &str,
    client_id: &str,
    scope: &str,
) -> Result<DeviceCode, SyncError> {
    let http = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| SyncError::Http(e.to_string()))?;
    let payload = if scope.is_empty() {
        json!({ "client_id": client_id })
    } else {
        json!({ "client_id": client_id, "scope": scope })
    };
    let resp = http
        .post(format!("{}/login/device/code", auth_base.trim_end_matches('/')))
        .header(ACCEPT, "application/json")
        .header(CONTENT_TYPE, "application/json")
        .header(USER_AGENT, APP_USER_AGENT)
        .body(serde_json::to_vec(&payload)?)
        .send()
        .await
        .map_err(|e| SyncError::Http(e.to_string()))?;
    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| SyncError::Http(e.to_string()))?;
    if !status.is_success() {
        return Err(SyncError::Remote(format!(
            "device flow start failed (HTTP {}): {}",
            status.as_u16(),
            String::from_utf8_lossy(&bytes).trim()
        )));
    }
    serde_json::from_slice(&bytes).map_err(SyncError::from)
}

/// Polls GitHub's token endpoint once during Device Flow. Callers sleep `interval_secs` between polls.
pub async fn poll_device_flow_once(
    client_id: &str,
    device_code: &str,
    current_interval_secs: u64,
) -> Result<DevicePoll, SyncError> {
    poll_device_flow_once_at(
        DEFAULT_AUTH_BASE,
        client_id,
        device_code,
        current_interval_secs,
    )
    .await
}

pub async fn poll_device_flow_once_at(
    auth_base: &str,
    client_id: &str,
    device_code: &str,
    current_interval_secs: u64,
) -> Result<DevicePoll, SyncError> {
    let http = Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| SyncError::Http(e.to_string()))?;
    let payload = json!({
        "client_id": client_id,
        "device_code": device_code,
        "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
    });
    let resp = http
        .post(format!(
            "{}/login/oauth/access_token",
            auth_base.trim_end_matches('/')
        ))
        .header(ACCEPT, "application/json")
        .header(CONTENT_TYPE, "application/json")
        .header(USER_AGENT, APP_USER_AGENT)
        .body(serde_json::to_vec(&payload)?)
        .send()
        .await
        .map_err(|e| SyncError::Http(e.to_string()))?;
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| SyncError::Http(e.to_string()))?;
    let v: Value = serde_json::from_slice(&bytes)?;
    parse_device_poll(&v, current_interval_secs)
}

fn parse_device_poll(v: &Value, current_interval_secs: u64) -> Result<DevicePoll, SyncError> {
    if let Some(token) = v.get("access_token").and_then(Value::as_str) {
        return Ok(DevicePoll::Authorized {
            access_token: token.to_owned(),
        });
    }
    match v.get("error").and_then(Value::as_str) {
        Some("authorization_pending") => Ok(DevicePoll::Pending {
            interval_secs: current_interval_secs.max(5),
        }),
        Some("slow_down") => {
            let next = v
                .get("interval")
                .and_then(Value::as_u64)
                .unwrap_or(current_interval_secs + 5);
            Ok(DevicePoll::Pending {
                interval_secs: next,
            })
        }
        Some("expired_token") => Err(SyncError::AuthExpired),
        Some("access_denied") => Err(SyncError::AuthDenied),
        Some(other) => {
            let desc = v
                .get("error_description")
                .and_then(Value::as_str)
                .unwrap_or(other);
            Err(SyncError::Remote(desc.to_owned()))
        }
        None => Err(SyncError::Remote(
            "unexpected device flow poll response".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_device_poll_states() {
        assert_eq!(
            parse_device_poll(&json!({ "access_token": "ghu_123" }), 5).unwrap(),
            DevicePoll::Authorized {
                access_token: "ghu_123".into()
            }
        );
        assert_eq!(
            parse_device_poll(&json!({ "error": "authorization_pending" }), 5).unwrap(),
            DevicePoll::Pending { interval_secs: 5 }
        );
        assert_eq!(
            parse_device_poll(&json!({ "error": "slow_down", "interval": 12 }), 5).unwrap(),
            DevicePoll::Pending { interval_secs: 12 }
        );
        assert!(matches!(
            parse_device_poll(&json!({ "error": "expired_token" }), 5),
            Err(SyncError::AuthExpired)
        ));
        assert!(matches!(
            parse_device_poll(&json!({ "error": "access_denied" }), 5),
            Err(SyncError::AuthDenied)
        ));
    }
}
