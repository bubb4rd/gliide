//! Opt-in local loopback HTTP bridge for the gliide browser helper extension (`docs/browser-extension.md`).
//!
//! Binds strictly to `127.0.0.1` (ports `47821..=47825`) only while `settings.extension.enabled` is true.
//! Starts and stops dynamically at runtime when toggled in Settings → Sources, with no app restart.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use resume_ingest::BrowserCapture;
use resume_store::ClippedPage;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex as AsyncMutex, oneshot};
use tokio::task::JoinHandle;
use url::Url;

use crate::dto::{ExtensionBridgeStatus, ProfileClipEvent};
use crate::state::{App, Event, blocking, lock};
use crate::{home_chat, jobs};

/// First loopback port the bridge attempts to bind on `127.0.0.1`.
pub const PORT_START: u16 = 47821;
/// Last loopback port (inclusive) in the discovery range.
pub const PORT_END: u16 = 47825;

const PROTOCOL_VERSION: u8 = 1;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);
const RATE_LIMIT_MAX: usize = 15;

pub type FocusFn = Arc<dyn Fn() + Send + Sync>;

/// Builds a [`FocusFn`] that unminimizes, shows and focuses the main Tauri window.
pub fn focus_handle(handle: tauri::AppHandle) -> FocusFn {
    use tauri::Manager;
    Arc::new(move || {
        if let Some(w) = handle.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    })
}

/// Manages the lifecycle of the opt-in loopback listener.
pub struct ClipBridge {
    version: String,
    inner: AsyncMutex<BridgeInner>,
}

struct BridgeInner {
    handle: Option<JoinHandle<()>>,
    shutdown: Option<oneshot::Sender<()>>,
    status: ExtensionBridgeStatus,
}

impl ClipBridge {
    pub fn new(version: String) -> Self {
        Self {
            version,
            inner: AsyncMutex::new(BridgeInner {
                handle: None,
                shutdown: None,
                status: ExtensionBridgeStatus {
                    enabled: false,
                    listening: false,
                    port: None,
                    error: None,
                },
            }),
        }
    }

    pub async fn status(&self) -> ExtensionBridgeStatus {
        self.inner.lock().await.status.clone()
    }

    /// Starts or stops the loopback listener so its live state matches `app.settings().extension.enabled`.
    pub async fn reconcile(&self, app: Arc<App>, focus: FocusFn) -> ExtensionBridgeStatus {
        let enabled = app.settings().extension.enabled;
        let mut inner = self.inner.lock().await;

        if !enabled {
            stop_inner(&mut inner).await;
            inner.status = ExtensionBridgeStatus {
                enabled: false,
                listening: false,
                port: None,
                error: None,
            };
            return inner.status.clone();
        }

        if inner.status.listening && inner.handle.as_ref().is_some_and(|h| !h.is_finished()) {
            return inner.status.clone();
        }

        // Clean up any stale handle before binding anew.
        stop_inner(&mut inner).await;

        match bind_loopback(PORT_START..=PORT_END).await {
            Ok((listener, port)) => {
                let (tx, rx) = oneshot::channel();
                let ctx = Arc::new(ServerCtx {
                    app,
                    version: self.version.clone(),
                    focus,
                    limiter: Mutex::new(VecDeque::new()),
                });
                let handle = tokio::spawn(serve(listener, rx, ctx));
                inner.handle = Some(handle);
                inner.shutdown = Some(tx);
                inner.status = ExtensionBridgeStatus {
                    enabled: true,
                    listening: true,
                    port: Some(port),
                    error: None,
                };
            }
            Err(err) => {
                inner.status = ExtensionBridgeStatus {
                    enabled: true,
                    listening: false,
                    port: None,
                    error: Some(err),
                };
            }
        }

        inner.status.clone()
    }
}

async fn stop_inner(inner: &mut BridgeInner) {
    if let Some(tx) = inner.shutdown.take() {
        let _ = tx.send(());
    }
    if let Some(handle) = inner.handle.take() {
        let _ = handle.await;
    }
}

async fn bind_loopback(ports: std::ops::RangeInclusive<u16>) -> Result<(TcpListener, u16), String> {
    let start = *ports.start();
    let end = *ports.end();
    for port in ports {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        if let Ok(listener) = TcpListener::bind(addr).await {
            return Ok((listener, port));
        }
    }
    Err(format!(
        "Ports {start}–{end} on 127.0.0.1 are already in use by another app."
    ))
}

struct ServerCtx {
    app: Arc<App>,
    version: String,
    focus: FocusFn,
    limiter: Mutex<VecDeque<Instant>>,
}

impl ServerCtx {
    fn check_rate_limit(&self) -> bool {
        let mut times = self.limiter.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        while times
            .front()
            .is_some_and(|t| now.duration_since(*t) > RATE_LIMIT_WINDOW)
        {
            times.pop_front();
        }
        if times.len() >= RATE_LIMIT_MAX {
            return false;
        }
        times.push_back(now);
        true
    }
}

async fn serve(listener: TcpListener, mut shutdown: oneshot::Receiver<()>, ctx: Arc<ServerCtx>) {
    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            accepted = listener.accept() => {
                let Ok((stream, _peer)) = accepted else {
                    continue;
                };
                let ctx = Arc::clone(&ctx);
                tokio::spawn(async move {
                    let _ = handle_connection(stream, ctx).await;
                });
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClipRequest {
    #[serde(flatten)]
    capture: BrowserCapture,
    #[serde(default = "default_true")]
    focus_window: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileClipRequest {
    url: String,
    canonical_url: Option<String>,
    page_title: Option<String>,
    platform: Option<String>,
    section_key: Option<String>,
    profile_name: Option<String>,
    selected_text: Option<String>,
    text: Option<String>,
    #[serde(default)]
    truncations: Vec<String>,
    #[serde(default = "default_true")]
    focus_window: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse<'a> {
    app: &'static str,
    version: &'a str,
    protocol: u8,
    pairing_required: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClipOkResponse {
    ok: bool,
    job_id: String,
    title: Option<String>,
    company: Option<String>,
    method: &'static str,
    duplicate: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileClipOkResponse {
    ok: bool,
    profile_id: String,
    label: String,
    platform: String,
    section_key: String,
    page_count: usize,
    updated: bool,
    truncations: Vec<String>,
}

#[derive(Serialize)]
struct ErrorResponse<'a> {
    ok: bool,
    error: &'a str,
}

struct ParsedHead {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body_prefix: Vec<u8>,
}

async fn handle_connection(mut stream: TcpStream, ctx: Arc<ServerCtx>) -> std::io::Result<()> {
    let head = match read_head(&mut stream).await {
        Ok(Some(head)) => head,
        Ok(None) => return Ok(()),
        Err(status) => {
            return write_json(
                &mut stream,
                status,
                None,
                &ErrorResponse {
                    ok: false,
                    error: "Malformed HTTP request",
                },
            )
            .await;
        }
    };

    let origin = head.headers.get("origin").map(String::as_str);
    let allowed_origin = match origin {
        Some(o) if is_allowed_extension_origin(o) => Some(o),
        Some(_) => {
            return write_json(
                &mut stream,
                403,
                None,
                &ErrorResponse {
                    ok: false,
                    error: "Requests from web pages are not allowed",
                },
            )
            .await;
        }
        None => None,
    };

    let path = head.path.split('?').next().unwrap_or(&head.path);

    if head.method == "OPTIONS" {
        if let Some(origin) = allowed_origin {
            if matches!(path, "/v1/health" | "/v1/clip" | "/v1/clip/profile") {
                return write_preflight(&mut stream, origin).await;
            }
            return write_json(
                &mut stream,
                404,
                Some(origin),
                &ErrorResponse {
                    ok: false,
                    error: "Not found",
                },
            )
            .await;
        }
        return write_json(
            &mut stream,
            403,
            None,
            &ErrorResponse {
                ok: false,
                error: "Preflight requires a browser extension origin",
            },
        )
        .await;
    }

    match (head.method.as_str(), path) {
        ("GET", "/v1/health") => {
            let ext = ctx.app.settings().extension;
            let body = HealthResponse {
                app: "gliide",
                version: &ctx.version,
                protocol: PROTOCOL_VERSION,
                pairing_required: ext.require_token && !ext.token.is_empty(),
            };
            write_json(&mut stream, 200, allowed_origin, &body).await
        }
        ("POST", "/v1/clip") => {
            handle_clip(&mut stream, &head, allowed_origin, &ctx).await
        }
        ("POST", "/v1/clip/profile") => {
            handle_profile_clip(&mut stream, &head, allowed_origin, &ctx).await
        }
        _ => {
            write_json(
                &mut stream,
                404,
                allowed_origin,
                &ErrorResponse {
                    ok: false,
                    error: "Not found",
                },
            )
            .await
        }
    }
}

/// Validates extension headers, bridge toggle, optional pairing token, body size, and rate limit, then reads the
/// JSON body. Writes the appropriate HTTP error response and returns `Ok(None)` when rejected.
async fn read_authorized_clip_body(
    stream: &mut TcpStream,
    head: &ParsedHead,
    allowed_origin: Option<&str>,
    ctx: &Arc<ServerCtx>,
) -> std::io::Result<Option<(Vec<u8>, crate::dto::ExtensionSettings)>> {
    if head.headers.get("x-gliide-ext").map(String::as_str) != Some("1") {
        write_json(
            stream,
            403,
            allowed_origin,
            &ErrorResponse {
                ok: false,
                error: "Missing X-Gliide-Ext header",
            },
        )
        .await?;
        return Ok(None);
    }

    let is_json = head
        .headers
        .get("content-type")
        .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("application/json"));
    if !is_json {
        write_json(
            stream,
            400,
            allowed_origin,
            &ErrorResponse {
                ok: false,
                error: "Content-Type must be application/json",
            },
        )
        .await?;
        return Ok(None);
    }

    let ext = ctx.app.settings().extension;
    if !ext.enabled {
        write_json(
            stream,
            503,
            allowed_origin,
            &ErrorResponse {
                ok: false,
                error: "Browser extension bridge is turned off in gliide Settings",
            },
        )
        .await?;
        return Ok(None);
    }

    if ext.require_token && !ext.token.is_empty() {
        let provided = head
            .headers
            .get("x-gliide-token")
            .map(String::as_str)
            .unwrap_or("");
        if !constant_time_eq(provided.as_bytes(), ext.token.as_bytes()) {
            write_json(
                stream,
                403,
                allowed_origin,
                &ErrorResponse {
                    ok: false,
                    error: "Pairing token required. Copy it from gliide Settings → Sources.",
                },
            )
            .await?;
            return Ok(None);
        }
    }

    let Some(content_len) = head
        .headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
    else {
        write_json(
            stream,
            400,
            allowed_origin,
            &ErrorResponse {
                ok: false,
                error: "Missing or invalid Content-Length",
            },
        )
        .await?;
        return Ok(None);
    };

    if content_len > MAX_BODY_BYTES {
        write_json(
            stream,
            413,
            allowed_origin,
            &ErrorResponse {
                ok: false,
                error: "Clipped page is too large (limit 2 MB). Try highlighting just the relevant section.",
            },
        )
        .await?;
        return Ok(None);
    }

    if !ctx.check_rate_limit() {
        write_json(
            stream,
            429,
            allowed_origin,
            &ErrorResponse {
                ok: false,
                error: "Too many clips in a minute; wait a moment and try again.",
            },
        )
        .await?;
        return Ok(None);
    }

    let body = match read_body(stream, &head.body_prefix, content_len).await {
        Ok(b) => b,
        Err(_) => {
            write_json(
                stream,
                400,
                allowed_origin,
                &ErrorResponse {
                    ok: false,
                    error: "Timed out or disconnected while reading clip body",
                },
            )
            .await?;
            return Ok(None);
        }
    };

    Ok(Some((body, ext)))
}

async fn handle_clip(
    stream: &mut TcpStream,
    head: &ParsedHead,
    allowed_origin: Option<&str>,
    ctx: &Arc<ServerCtx>,
) -> std::io::Result<()> {
    let Some((body, ext)) = read_authorized_clip_body(stream, head, allowed_origin, ctx).await?
    else {
        return Ok(());
    };

    let req: ClipRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => {
            return write_json(
                stream,
                400,
                allowed_origin,
                &ErrorResponse {
                    ok: false,
                    error: "Invalid JSON payload",
                },
            )
            .await;
        }
    };

    let logo_url = req.capture.logo_url.clone();
    let capture = req.capture;
    let saved = blocking(&ctx.app, move |app| jobs::add_browser_job(app, capture)).await;
    match saved {
        Ok((job, duplicate)) => {
            if !job.company.is_empty() {
                if let Some(url) = logo_url {
                    tokio::spawn(crate::logo::fetch_from_url(
                        Arc::clone(&ctx.app),
                        job.company.clone(),
                        url,
                    ));
                } else {
                    tokio::spawn(crate::logo::fetch_logos(Arc::clone(&ctx.app)));
                }
            } else if let Some(url) = logo_url {
                // LinkedIn clips often lack a company name until Extract runs; keep the hint until then.
                crate::logo::remember_url(&ctx.app, &job.id, url);
            }
            (ctx.app.emit)(Event::Clip(&job));
            if req.focus_window && ext.focus_window {
                (ctx.focus)();
            }
            let resp = ClipOkResponse {
                ok: true,
                job_id: job.id,
                title: (!job.role.is_empty()).then_some(job.role),
                company: (!job.company.is_empty()).then_some(job.company),
                method: "browser",
                duplicate,
            };
            write_json(stream, 200, allowed_origin, &resp).await
        }
        Err(err) => {
            let status = match err.kind {
                crate::dto::ErrorKind::Ingest => 400,
                _ => 500,
            };
            write_json(
                stream,
                status,
                allowed_origin,
                &ErrorResponse {
                    ok: false,
                    error: &err.message,
                },
            )
            .await
        }
    }
}

async fn handle_profile_clip(
    stream: &mut TcpStream,
    head: &ParsedHead,
    allowed_origin: Option<&str>,
    ctx: &Arc<ServerCtx>,
) -> std::io::Result<()> {
    let Some((body, ext)) = read_authorized_clip_body(stream, head, allowed_origin, ctx).await?
    else {
        return Ok(());
    };

    let req: ProfileClipRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => {
            return write_json(
                stream,
                400,
                allowed_origin,
                &ErrorResponse {
                    ok: false,
                    error: "Invalid profile clip payload",
                },
            )
            .await;
        }
    };

    let focus_window = req.focus_window;
    let normalized = match normalize_profile_capture(req) {
        Ok(n) => n,
        Err(msg) => {
            return write_json(
                stream,
                400,
                allowed_origin,
                &ErrorResponse {
                    ok: false,
                    error: &msg,
                },
            )
            .await;
        }
    };

    let saved = blocking(&ctx.app, move |app| {
        let page = ClippedPage {
            section_key: normalized.section_key.clone(),
            url: normalized.page_url,
            title: normalized.page_title,
            text: normalized.text,
            truncations: normalized.truncations,
            captured_at: String::new(),
        };
        let (row, updated) = lock(&app.store).upsert_clipped_profile(
            &normalized.platform,
            &normalized.label,
            &normalized.canonical_url,
            page,
        )?;
        Ok((home_chat::profile_dto(&row), normalized.section_key, updated))
    })
    .await;

    match saved {
        Ok((profile, section_key, updated)) => {
            let event = ProfileClipEvent {
                profile: profile.clone(),
                section_key: section_key.clone(),
                updated,
            };
            (ctx.app.emit)(Event::ProfileClip(&event));
            if focus_window && ext.focus_window {
                (ctx.focus)();
            }
            let truncations: Vec<String> = profile
                .pages
                .iter()
                .flat_map(|p| p.truncations.iter().cloned())
                .collect();
            let resp = ProfileClipOkResponse {
                ok: true,
                profile_id: profile.id,
                label: profile.label,
                platform: profile.platform,
                section_key,
                page_count: profile.pages.len(),
                updated,
                truncations,
            };
            write_json(stream, 200, allowed_origin, &resp).await
        }
        Err(err) => {
            write_json(
                stream,
                500,
                allowed_origin,
                &ErrorResponse {
                    ok: false,
                    error: &err.message,
                },
            )
            .await
        }
    }
}

struct NormalizedProfileCapture {
    platform: String,
    label: String,
    canonical_url: String,
    section_key: String,
    page_url: String,
    page_title: String,
    text: String,
    truncations: Vec<String>,
}

fn normalize_profile_capture(req: ProfileClipRequest) -> Result<NormalizedProfileCapture, String> {
    const MIN_PROFILE_CHARS: usize = 40;
    const MAX_PROFILE_PAGE_CHARS: usize = 24_000;

    let parsed = Url::parse(req.url.trim())
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .ok_or_else(|| "Profile link must start with http:// or https://".to_owned())?;

    let raw_text = req
        .selected_text
        .as_deref()
        .map(str::trim)
        .filter(|s| s.chars().count() >= MIN_PROFILE_CHARS)
        .or_else(|| req.text.as_deref().map(str::trim))
        .unwrap_or("");
    if raw_text.chars().count() < MIN_PROFILE_CHARS {
        return Err(
            "Not enough profile text found on this page. Scroll down or highlight your bio and try again."
                .to_owned(),
        );
    }

    let text = if raw_text.chars().count() > MAX_PROFILE_PAGE_CHARS {
        raw_text.chars().take(MAX_PROFILE_PAGE_CHARS).collect()
    } else {
        raw_text.to_owned()
    };

    let host = parsed
        .host_str()
        .unwrap_or("")
        .to_ascii_lowercase();
    let display_host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    let segs: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();

    let clean_name = req
        .profile_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let page_title = req
        .page_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&display_host)
        .to_owned();

    let (platform, canonical_url, section_key, label) =
        if (host == "linkedin.com" || host.ends_with(".linkedin.com"))
            && segs.len() >= 2
            && segs[0].eq_ignore_ascii_case("in")
        {
            let handle = segs[1].to_ascii_lowercase();
            let canon = format!("https://www.linkedin.com/in/{handle}");
            let section = if segs.len() >= 4 && segs[2].eq_ignore_ascii_case("details") {
                format!("details/{}", segs[3].to_ascii_lowercase())
            } else if let Some(sk) = req.section_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                sk.to_ascii_lowercase()
            } else {
                "main".to_owned()
            };
            let display = clean_name
                .or_else(|| clean_linkedin_title(&page_title))
                .unwrap_or_else(|| handle.clone());
            ("linkedin".to_owned(), canon, section, format!("LinkedIn · {display}"))
        } else if (host == "github.com" || host == "www.github.com") && !segs.is_empty() {
            let handle = segs[0].to_owned();
            let canon = format!("https://github.com/{}", handle.to_ascii_lowercase());
            let tab = parsed
                .query_pairs()
                .find(|(k, _)| k == "tab")
                .map(|(_, v)| v.trim().to_ascii_lowercase())
                .filter(|v| !v.is_empty());
            let section = tab
                .or_else(|| req.section_key.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_ascii_lowercase))
                .unwrap_or_else(|| "main".to_owned());
            let display = clean_name.unwrap_or_else(|| handle.clone());
            ("github".to_owned(), canon, section, format!("GitHub · {display}"))
        } else if (host == "x.com" || host == "www.x.com" || host == "twitter.com" || host == "www.twitter.com")
            && !segs.is_empty()
        {
            let handle = segs[0].to_ascii_lowercase();
            let canon = format!("https://x.com/{handle}");
            let display = clean_name.unwrap_or_else(|| format!("@{handle}"));
            ("x".to_owned(), canon, "main".to_owned(), format!("X · {display}"))
        } else if host == "bsky.app" && segs.len() >= 2 && segs[0] == "profile" {
            let handle = segs[1].to_ascii_lowercase();
            let canon = format!("https://bsky.app/profile/{handle}");
            let display = clean_name.unwrap_or_else(|| handle.clone());
            ("bluesky".to_owned(), canon, "main".to_owned(), format!("Bluesky · {display}"))
        } else {
            let platform = req
                .platform
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase)
                .unwrap_or_else(|| display_host.clone());
            let base_url = req
                .canonical_url
                .as_deref()
                .and_then(|u| Url::parse(u.trim()).ok())
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .unwrap_or_else(|| parsed.clone());
            let mut canon = format!(
                "{}://{}{}",
                base_url.scheme(),
                base_url.host_str().unwrap_or(&display_host).to_ascii_lowercase(),
                base_url.path().trim_end_matches('/')
            );
            if canon.ends_with("://") {
                canon = req.url.trim().to_owned();
            }
            let section = req
                .section_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase)
                .unwrap_or_else(|| "main".to_owned());
            let label = clean_name
                .or_else(|| {
                    let t = page_title.trim();
                    (!t.is_empty() && t.len() <= 80).then(|| t.to_owned())
                })
                .unwrap_or_else(|| display_host.clone());
            (platform, canon, section, label)
        };

    let mut truncations: Vec<String> = Vec::new();
    for raw in req.truncations {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !truncations.iter().any(|t| t.eq_ignore_ascii_case(trimmed)) {
            truncations.push(trimmed.chars().take(180).collect());
        }
        if truncations.len() >= 10 {
            break;
        }
    }

    Ok(NormalizedProfileCapture {
        platform,
        label,
        canonical_url,
        section_key,
        page_url: parsed.to_string(),
        page_title,
        text,
        truncations,
    })
}

fn clean_linkedin_title(title: &str) -> Option<String> {
    let trimmed = title.trim();
    let stripped = trimmed
        .strip_suffix("| LinkedIn")
        .or_else(|| trimmed.strip_suffix("- LinkedIn"))
        .unwrap_or(trimmed)
        .trim();
    // Sub-pages often have titles like `"Skills | Jane Doe"` — take the person's name when present.
    let candidate = stripped
        .split('|')
        .next_back()
        .map(str::trim)
        .unwrap_or(stripped);
    let candidate = candidate
        .split(" - ")
        .next()
        .map(str::trim)
        .unwrap_or(candidate);
    (!candidate.is_empty() && candidate.len() <= 80).then(|| candidate.to_owned())
}

fn is_allowed_extension_origin(origin: &str) -> bool {
    if origin.is_empty()
        || origin.bytes().any(|b| b.is_ascii_control() || b == b' ')
        || origin == "null"
    {
        return false;
    }
    origin.starts_with("chrome-extension://")
        || origin.starts_with("moz-extension://")
        || origin.starts_with("safari-web-extension://")
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

async fn read_head(stream: &mut TcpStream) -> Result<Option<ParsedHead>, u16> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    let split_at = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() >= MAX_HEADER_BYTES {
            return Err(431);
        }
        let n = tokio::time::timeout(READ_TIMEOUT, stream.read(&mut tmp))
            .await
            .map_err(|_| 408u16)?
            .map_err(|_| 400u16)?;
        if n == 0 {
            return if buf.is_empty() { Ok(None) } else { Err(400) };
        }
        buf.extend_from_slice(&tmp[..n]);
    };

    let head_str = std::str::from_utf8(&buf[..split_at]).map_err(|_| 400u16)?;
    let mut lines = head_str.split("\r\n");
    let request_line = lines.next().ok_or(400u16)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or(400u16)?.to_owned();
    let path = parts.next().ok_or(400u16)?.to_owned();
    let _version = parts.next().ok_or(400u16)?;

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(400);
        };
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
    }

    let body_prefix = buf[split_at + 4..].to_vec();
    Ok(Some(ParsedHead {
        method,
        path,
        headers,
        body_prefix,
    }))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn read_body(
    stream: &mut TcpStream,
    prefix: &[u8],
    content_len: usize,
) -> std::io::Result<Vec<u8>> {
    let mut body = Vec::with_capacity(content_len);
    let take = prefix.len().min(content_len);
    body.extend_from_slice(&prefix[..take]);
    if body.len() < content_len {
        let remaining = content_len - body.len();
        let start = body.len();
        body.resize(content_len, 0);
        tokio::time::timeout(READ_TIMEOUT, stream.read_exact(&mut body[start..start + remaining]))
            .await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "body read timed out"))??;
    }
    Ok(body)
}

async fn write_preflight(stream: &mut TcpStream, origin: &str) -> std::io::Result<()> {
    let resp = format!(
        "HTTP/1.1 204 No Content\r\n\
         Access-Control-Allow-Origin: {origin}\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, X-Gliide-Ext, X-Gliide-Token\r\n\
         Access-Control-Allow-Private-Network: true\r\n\
         Access-Control-Max-Age: 600\r\n\
         Vary: Origin\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await
}

async fn write_json<T: Serialize>(
    stream: &mut TcpStream,
    status: u16,
    origin: Option<&str>,
    payload: &T,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let cors = match origin {
        Some(o) => format!(
            "Access-Control-Allow-Origin: {o}\r\n\
             Access-Control-Allow-Private-Network: true\r\n\
             Vary: Origin\r\n"
        ),
        None => String::new(),
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         {cors}\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.flush().await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::state::App;

    async fn test_server(
        name: &str,
        configure: impl FnOnce(&mut crate::dto::Settings),
    ) -> (u16, Arc<App>, Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>, oneshot::Sender<()>, JoinHandle<()>) {
        let dir = std::env::temp_dir().join(format!("gliide-clip-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let clipped = Arc::new(Mutex::new(Vec::<String>::new()));
        let clipped_emit = Arc::clone(&clipped);
        let app = Arc::new(
            App::open(
                &dir,
                Box::new(move |ev| {
                    if let Event::Clip(job) = ev {
                        clipped_emit.lock().unwrap().push(job.id.clone());
                    }
                }),
            )
            .unwrap(),
        );
        let mut s = app.settings();
        s.extension.enabled = true;
        configure(&mut s);
        app.put_settings(&s).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let focused = Arc::new(AtomicUsize::new(0));
        let focused_cb = Arc::clone(&focused);
        let (tx, rx) = oneshot::channel();
        let ctx = Arc::new(ServerCtx {
            app: Arc::clone(&app),
            version: "0.14.0-test".into(),
            focus: Arc::new(move || {
                focused_cb.fetch_add(1, Ordering::SeqCst);
            }),
            limiter: Mutex::new(VecDeque::new()),
        });
        let handle = tokio::spawn(serve(listener, rx, ctx));
        (port, app, focused, clipped, tx, handle)
    }

    async fn send_raw(port: u16, raw: &str) -> (u16, String, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(raw.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        stream.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8(out).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, head.to_owned(), body.to_owned())
    }

    #[tokio::test]
    async fn health_and_cors_preflight_work_for_extension_origins() {
        let (port, _app, _focused, _clipped, tx, handle) = test_server("health", |_| {}).await;

        let (status, head, body) = send_raw(
            port,
            "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abcdefghijklmnop\r\n\r\n",
        )
        .await;
        assert_eq!(status, 200);
        assert!(head.contains("Access-Control-Allow-Origin: chrome-extension://abcdefghijklmnop"));
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["app"], "gliide");
        assert_eq!(v["protocol"], 1);
        assert_eq!(v["pairingRequired"], false);

        let (status, head, _) = send_raw(
            port,
            "OPTIONS /v1/clip HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: moz-extension://1234-5678\r\n\r\n",
        )
        .await;
        assert_eq!(status, 204);
        assert!(head.contains("Access-Control-Allow-Origin: moz-extension://1234-5678"));
        assert!(head.contains("Access-Control-Allow-Private-Network: true"));

        let _ = tx.send(());
        let _ = handle.await;
    }

    #[tokio::test]
    async fn rejects_web_and_null_origins_and_missing_custom_header() {
        let (port, _app, _focused, _clipped, tx, handle) = test_server("security", |_| {}).await;

        let (status, _, _) = send_raw(
            port,
            "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\n\r\n",
        )
        .await;
        assert_eq!(status, 403);

        let (status, _, _) = send_raw(
            port,
            "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: null\r\n\r\n",
        )
        .await;
        assert_eq!(status, 403);

        let payload = r#"{"url":"https://acme.com/jobs/1","mainText":"Short"}"#;
        let req = format!(
            "POST /v1/clip HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        );
        let (status, _, _) = send_raw(port, &req).await;
        assert_eq!(status, 403);

        let _ = tx.send(());
        let _ = handle.await;
    }

    #[tokio::test]
    async fn post_clip_stores_posting_focuses_emits_event_and_detects_duplicates() {
        let (port, _app, focused, clipped, tx, handle) = test_server("clip", |_| {}).await;

        let payload = serde_json::json!({
            "url": "https://www.indeed.com/viewjob?jk=abc&utm_source=test",
            "pageTitle": "Rust Engineer - Acme",
            "mainText": "We are hiring a Rust Engineer at Acme to build low-latency desktop and distributed storage systems, work with SQLite, and ship clean cross-platform tools for macOS and Windows.",
            "focusWindow": true
        })
        .to_string();

        let req = format!(
            "POST /v1/clip HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\nContent-Type: application/json\r\nX-Gliide-Ext: 1\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        );

        let (status, _, body) = send_raw(port, &req).await;
        assert_eq!(status, 200, "body: {body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["duplicate"], false);
        assert_eq!(v["method"], "browser");
        let job_id = v["jobId"].as_str().unwrap().to_owned();
        assert_eq!(focused.load(Ordering::SeqCst), 1);
        assert_eq!(
            clipped.lock().unwrap().as_slice(),
            std::slice::from_ref(&job_id)
        );

        // Clipping the exact same posting again reports duplicate: true with the same jobId.
        let (status, _, body) = send_raw(port, &req).await;
        assert_eq!(status, 200);
        let v2: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v2["duplicate"], true);
        assert_eq!(v2["jobId"], job_id);

        let _ = tx.send(());
        let _ = handle.await;
    }

    #[tokio::test]
    async fn enforces_pairing_token_and_body_size_limit() {
        let (port, _app, _focused, _clipped, tx, handle) = test_server("token", |s| {
            s.extension.require_token = true;
            s.extension.token = "secret-token-123".into();
        })
        .await;

        let payload = serde_json::json!({
            "url": "https://acme.com/jobs/1",
            "mainText": "Senior Systems Engineer working on Rust, SQLite, networking, and developer tooling across Windows and macOS desktop platforms."
        })
        .to_string();

        // Wrong token → 403.
        let req_bad = format!(
            "POST /v1/clip HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\nContent-Type: application/json\r\nX-Gliide-Ext: 1\r\nX-Gliide-Token: nope\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        );
        let (status, _, _) = send_raw(port, &req_bad).await;
        assert_eq!(status, 403);

        // Oversized Content-Length → 413.
        let req_big = format!(
            "POST /v1/clip HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\nContent-Type: application/json\r\nX-Gliide-Ext: 1\r\nX-Gliide-Token: secret-token-123\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY_BYTES + 1
        );
        let (status, _, _) = send_raw(port, &req_big).await;
        assert_eq!(status, 413);

        // Correct token → 200.
        let req_ok = format!(
            "POST /v1/clip HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\nContent-Type: application/json\r\nX-Gliide-Ext: 1\r\nX-Gliide-Token: secret-token-123\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        );
        let (status, _, _) = send_raw(port, &req_ok).await;
        assert_eq!(status, 200);

        let _ = tx.send(());
        let _ = handle.await;
    }

    #[tokio::test]
    async fn bridge_is_opt_in_and_toggles_dynamically() {
        let dir = std::env::temp_dir().join(format!("gliide-clip-toggle-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = Arc::new(App::open(&dir, Box::new(|_| {})).unwrap());
        assert!(!app.settings().extension.enabled, "bridge must be opt-in by default");

        let bridge = ClipBridge::new("0.14.0".into());
        let focus: FocusFn = Arc::new(|| {});

        let st = bridge.reconcile(Arc::clone(&app), Arc::clone(&focus)).await;
        assert!(!st.enabled && !st.listening && st.port.is_none());

        // Turn on at runtime.
        let mut s = app.settings();
        s.extension.enabled = true;
        app.put_settings(&s).unwrap();
        let st = bridge.reconcile(Arc::clone(&app), Arc::clone(&focus)).await;
        assert!(st.enabled && st.listening);
        let port = st.port.expect("bound port");

        let (code, _, _) = send_raw(port, "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await;
        assert_eq!(code, 200);

        // Turn off at runtime — listener releases port immediately.
        s.extension.enabled = false;
        app.put_settings(&s).unwrap();
        let st = bridge.reconcile(Arc::clone(&app), Arc::clone(&focus)).await;
        assert!(!st.enabled && !st.listening && st.port.is_none());
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    }

    #[tokio::test]
    async fn post_clip_profile_stores_merges_subpages_and_emits_event() {
        let dir = std::env::temp_dir().join(format!("gliide-clip-prof-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let events = Arc::new(Mutex::new(Vec::<(String, String, bool)>::new()));
        let events_emit = Arc::clone(&events);
        let app = Arc::new(
            App::open(
                &dir,
                Box::new(move |ev| {
                    if let Event::ProfileClip(p) = ev {
                        events_emit.lock().unwrap().push((
                            p.profile.id.clone(),
                            p.section_key.clone(),
                            p.updated,
                        ));
                    }
                }),
            )
            .unwrap(),
        );
        let mut s = app.settings();
        s.extension.enabled = true;
        app.put_settings(&s).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let focused = Arc::new(AtomicUsize::new(0));
        let focused_cb = Arc::clone(&focused);
        let (tx, rx) = oneshot::channel();
        let ctx = Arc::new(ServerCtx {
            app: Arc::clone(&app),
            version: "0.16.3-test".into(),
            focus: Arc::new(move || {
                focused_cb.fetch_add(1, Ordering::SeqCst);
            }),
            limiter: Mutex::new(VecDeque::new()),
        });
        let handle = tokio::spawn(serve(listener, rx, ctx));

        // Preflight on /v1/clip/profile succeeds for extension origins.
        let (status, head, _) = send_raw(
            port,
            "OPTIONS /v1/clip/profile HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\n\r\n",
        )
        .await;
        assert_eq!(status, 204);
        assert!(head.contains("Access-Control-Allow-Origin: chrome-extension://abc"));

        // 1. Clip LinkedIn main page with a skills truncation flag.
        let main_payload = serde_json::json!({
            "url": "https://www.linkedin.com/in/Jane-Doe/?trk=public",
            "pageTitle": "Jane Doe | LinkedIn",
            "profileName": "Jane Doe",
            "text": "Jane Doe\nSoftware Engineer at Acme Widgets Co.\nAbout: Building reliable backend services in Rust and TypeScript.",
            "truncations": ["Show all 24 skills"],
            "focusWindow": true
        })
        .to_string();
        let req1 = format!(
            "POST /v1/clip/profile HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\nContent-Type: application/json\r\nX-Gliide-Ext: 1\r\nContent-Length: {}\r\n\r\n{}",
            main_payload.len(),
            main_payload
        );
        let (status, _, body) = send_raw(port, &req1).await;
        assert_eq!(status, 200, "body: {body}");
        let v1: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v1["ok"], true);
        assert_eq!(v1["platform"], "linkedin");
        assert_eq!(v1["label"], "LinkedIn · Jane Doe");
        assert_eq!(v1["sectionKey"], "main");
        assert_eq!(v1["pageCount"], 1);
        assert_eq!(v1["updated"], false);
        assert_eq!(v1["truncations"], serde_json::json!(["Show all 24 skills"]));
        let profile_id = v1["profileId"].as_str().unwrap().to_owned();

        // 2. Clip LinkedIn /details/skills/ — merges into same profile, preserves label, resolves skills truncation.
        let skills_payload = serde_json::json!({
            "url": "https://www.linkedin.com/in/jane-doe/details/skills/",
            "pageTitle": "Skills | Jane Doe | LinkedIn",
            "text": "Skills\nRust\nTypeScript\nPostgreSQL\nDocker\nCompTIA Security+\nLinux administration",
            "truncations": [],
            "focusWindow": true
        })
        .to_string();
        let req2 = format!(
            "POST /v1/clip/profile HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\nContent-Type: application/json\r\nX-Gliide-Ext: 1\r\nContent-Length: {}\r\n\r\n{}",
            skills_payload.len(),
            skills_payload
        );
        let (status, _, body) = send_raw(port, &req2).await;
        assert_eq!(status, 200, "body: {body}");
        let v2: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v2["profileId"], profile_id);
        assert_eq!(v2["label"], "LinkedIn · Jane Doe");
        assert_eq!(v2["sectionKey"], "details/skills");
        assert_eq!(v2["pageCount"], 2);
        assert_eq!(v2["updated"], true);
        assert_eq!(v2["truncations"], serde_json::json!([]));
        assert_eq!(focused.load(Ordering::SeqCst), 2);
        assert_eq!(
            events.lock().unwrap().as_slice(),
            &[
                (profile_id.clone(), "main".to_owned(), false),
                (profile_id, "details/skills".to_owned(), true),
            ]
        );

        // 3. Too-short profile payload → 400.
        let short_payload = serde_json::json!({
            "url": "https://github.com/janedoe",
            "text": "hi"
        })
        .to_string();
        let req3 = format!(
            "POST /v1/clip/profile HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: chrome-extension://abc\r\nContent-Type: application/json\r\nX-Gliide-Ext: 1\r\nContent-Length: {}\r\n\r\n{}",
            short_payload.len(),
            short_payload
        );
        let (status, _, _) = send_raw(port, &req3).await;
        assert_eq!(status, 400);

        let _ = tx.send(());
        let _ = handle.await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
