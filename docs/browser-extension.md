# Browser Helper Extension & Local Bridge

A design and implementation spec for a lightweight, cross-browser Manifest V3 (MV3) helper extension that lets users
either **copy clean job posting text** or **send a posting directly to gliide** on macOS and Windows.

## Why an Extension

gliide's Rust fetcher (`crates/resume-ingest`) reads public board APIs (Greenhouse, Lever, Ashby, Workday,
SmartRecruiters, Workable, Recruitee), LinkedIn guest pages, and static JSON-LD/HTML. Three classes of postings
structurally break HTTP-only fetching (`IngestError::Blocked`, `IngestError::RateLimited`, `IngestError::TooLittleText`):

1. **Bot-protected & authenticated sites:** Indeed (HTTP 401), Glassdoor/Cloudflare challenges, LinkedIn when
   rate-limited (429/999) or viewed inside the logged-in search pane, Handshake, and internal/SSO portals.
2. **Client-rendered SPAs:** Taleo, iCIMS, Oracle Cloud, Phenom, Eightfold, and custom React portals whose initial HTML
   contains fewer than 400 characters of text (`MIN_PAGE_TEXT`).
3. **Metadata loss on manual copy/paste:** Today `jobs::add_job` takes a single `input: &str` (a URL *or* pasted text).
   Manually pasting text from a blocked site drops the canonical job URL, JSON-LD `JobPosting` metadata (title,
   company, location, `baseSalary`), and company logo hints—requiring manual cleanup afterward.

A browser extension executes inside the user's already-authenticated, already-rendered tab and solves all three in one
click.

## Principles

| Principle | Mechanism |
|---|---|
| Zero hosted backend | Extension talks only to `http://127.0.0.1` on the same machine; no accounts, relays, or telemetry |
| Click-to-read privacy | Uses `activeTab` + on-demand `scripting` only when clicked or triggered by shortcut—no `<all_urls>`, no background scraping |
| Thin extension, smart Rust core | Extension grabs raw DOM signals (selection, JSON-LD, main HTML/text, URL, meta); `resume-ingest` parses and normalizes them in Rust |
| Always useful offline | Mode A (**Copy text**) works even when gliide is closed or not installed; Mode B (**Send to gliide**) falls back to Copy cleanly |
| One shared codebase | Single TypeScript MV3 source targets Chrome, Helium, Edge, Brave, Arc, Firefox (and Safari in Phase 2) |
| Same deduplication & cache | `Posting.hash` remains `SHA-256(text)` so clipped postings reuse existing Extract caches and deduplicate against pasted/feed jobs |

## User Flows

### Mode A — Copy clean job text
- Available on every page regardless of whether gliide is running.
- If the user highlighted text on the page, cleans and copies the selection; otherwise extracts the posting container
  text (excluding navigation, footers, sidebars, and recommended-job lists).
- Copies clean plain text straight to the clipboard ready to paste into gliide or anywhere else.

### Mode B — Send to gliide
1. User clicks the gliide toolbar icon (or presses the extension shortcut, e.g. `Alt+Shift+G`).
2. Popup opens, injects the on-demand extractor into the active tab, and pings `GET http://127.0.0.1:<port>/v1/health`
   (250 ms timeout).
3. Popup displays a compact preview of what was captured (detected role/company, character count, and source:
   `Selection`, `JobPosting data`, or `Page text`) alongside connection status (`Connected · gliide 0.14.0` or
   `gliide isn't running`).
4. User clicks **Send to gliide** (or presses `Enter`):
   - Background service worker `POST`s the payload to `http://127.0.0.1:<port>/v1/clip`.
   - gliide parses the capture via `resume_ingest::from_browser`, stores the `Posting` (with URL + metadata intact),
     emits the `clip` event to the Svelte UI, unminimizes/focuses the main window, and navigates to `/jobs/<id>` (which
     runs Extract automatically).
   - Popup confirms **Opened in gliide** (or **Already in gliide** if the exact posting text already exists).
5. **Fallback when gliide is closed:** Primary button becomes **Copy job text** with a short hint ("Open gliide to send
   directly, or copy text now").

## Architecture Overview

```mermaid
flowchart LR
  subgraph Browser["Browser (Chrome · Helium · Firefox · Safari*)"]
    TAB["Active Tab DOM<br/>(selection, JSON-LD, main HTML/text, URL)"]
    POP["Popup UI<br/>(Copy text / Send to gliide)"]
    BG["MV3 Background Worker<br/>(activeTab + fetch loopback)"]
    TAB -- "on-demand executeScript" --> POP
    POP -- "Mode A" --> CLIP["OS Clipboard"]
    POP -- "Mode B" --> BG
  end

  subgraph Desktop["gliide Desktop App (Tauri 2 · macOS & Windows)"]
    SRV["Loopback HTTP Bridge<br/>127.0.0.1:47821–47825"]
    ING["resume_ingest::from_browser<br/>(JSON-LD, HTML→text, salary, URL)"]
    DB[(gliide.sqlite)]
    UI["Svelte UI<br/>goto(/jobs/:id) → Extract"]
    BG -- "POST /v1/clip (JSON)" --> SRV
    SRV --> ING
    ING --> DB
    SRV -- "focus window + emit('clip')" --> UI
  end
```

*\*Safari is scoped in Phase 2 via an Xcode `.appex` wrapper embedded in `gliide.app`.*

---

## Local Loopback Bridge (`app/src-tauri/src/clip.rs`)

### Transport Choice
A loopback-only HTTP server (`127.0.0.1`) is chosen over Native Messaging and `gliide://` URL schemes:
- **Works identically across Chrome, Helium, Firefox, and Safari on Windows & macOS** with zero per-browser registry keys
  or `NativeMessagingHosts` manifests (which break across Chromium forks like Helium and require a separate Swift
  handler on Safari).
- **Handles large payloads** (rendered HTML + JSON-LD + text up to 2 MiB) without Windows/browser URL length limits.
- **Bidirectional:** Returns structured JSON (`jobId`, `duplicate`, validation errors) so the popup gives immediate,
  truthful feedback.
- **No OS firewall prompts:** Binding strictly to `127.0.0.1` does not trigger Windows Defender Firewall or macOS Local
  Network permission dialogs.

### Port Binding & Discovery
- Binds strictly to `127.0.0.1` (never `0.0.0.0` or `[::]`).
- Tries ports **`47821..=47825`** in order on app startup (`lib.rs::setup`) and records the bound port in `App` state
  (shown in Settings so users can verify it).
- Implemented directly on `tokio::net::TcpListener` (already in `app/src-tauri/Cargo.toml`) with a tiny HTTP/1.1
  handler—no heavy web framework dependency needed.
- On the extension side, the background worker probes `47821..=47825` via `GET /v1/health` (caching the last working
  port in `chrome.storage.session` so subsequent clicks hit in < 5 ms).

### HTTP Endpoints

#### `GET /v1/health`
Returns `200 OK`:
```json
{
  "app": "gliide",
  "version": "0.14.0",
  "protocol": 1,
  "pairingRequired": false
}
```

#### `POST /v1/clip`
Request headers:
- `Content-Type: application/json`
- `X-Gliide-Ext: 1`
- `X-Gliide-Token: <token>` *(required only when pairing is enabled in Settings)*

Request body (`ClipPayload`, max 2 MiB):
```json
{
  "url": "https://www.indeed.com/viewjob?jk=abc123",
  "canonicalUrl": "https://www.indeed.com/viewjob?jk=abc123",
  "pageTitle": "Software Engineer - Acme Corp | Indeed.com",
  "selectedText": null,
  "jsonLd": [
    "{\"@context\":\"https://schema.org\",\"@type\":\"JobPosting\",\"title\":\"Software Engineer\",\"description\":\"...\"}"
  ],
  "mainHtml": "<div id=\"jobDescriptionText\">...</div>",
  "mainText": "Software Engineer\nAcme Corp\n...",
  "meta": {
    "ogTitle": "Software Engineer - Acme Corp",
    "ogSiteName": "Acme Corp",
    "ogUrl": null
  },
  "logoUrl": "https://example.com/logo.png",
  "focusWindow": true
}
```

Responses:
- `200 OK`:
  ```json
  {
    "ok": true,
    "jobId": "8f2b...",
    "title": "Software Engineer",
    "company": "Acme Corp",
    "method": "browser",
    "duplicate": false
  }
  ```
- `400 Bad Request` (`{ "ok": false, "error": "Not enough job text found on this page..." }`)
- `403 Forbidden` (disallowed `Origin`, missing `X-Gliide-Ext`, or invalid pairing token)
- `413 Payload Too Large` (body exceeds 2 MiB)
- `429 Too Many Requests` (rate limit exceeded)
- `503 Service Unavailable` (app data failed to open / Startup error screen)

### Security Model (CSRF & Local Protection)
Because any browser tab can attempt requests to `127.0.0.1`, the listener enforces four layers:

1. **Loopback-only bind:** `127.0.0.1` rejects any network/LAN peer.
2. **Strict `Origin` check:**
   - Reject any request with an `http://` or `https://` `Origin` (`403 Forbidden`).
   - Allow only `chrome-extension://*`, `moz-extension://*`, and `safari-web-extension://*` origins.
   - Once official Chrome Web Store and AMO IDs exist, support an optional/default allowlist of published extension IDs
     while keeping `cfg!(debug_assertions)` (or a Settings "Allow unpacked extension" toggle) open for local dev builds.
3. **Preflight-forcing headers:** Require `Content-Type: application/json` and `X-Gliide-Ext: 1`. Plain HTML forms and
   simple cross-site requests cannot set custom headers or `application/json`, and `OPTIONS` preflight only emits
   `Access-Control-Allow-Origin` for validated extension origins.
4. **Optional pairing token (defense-in-depth):**
   - Settings → Sources (or Browser Extension) can optionally enable **Require pairing token**, generating a 32-byte
     random token stored locally in `gliide.sqlite` (never synced to GitHub). The user pastes it once into the extension
     options page; requests without a matching `X-Gliide-Token` return `403`.
5. **Resource guards:** 2 MiB max request body, 5 s read timeout per connection, and an in-memory sliding window rate
   limit (e.g., 15 clips/minute).

---

## Rust Core & Tauri Integration

### 1. `crates/resume-core/src/posting.rs`
Add one enum variant to `Method`:
```rust
/// Captured from the user's browser tab via the gliide helper extension.
Browser,
```
`Posting` requires no schema changes (`source`, `url`, `title`, `company`, `location`, `salary`, `text`, `hash` already
exist). `Posting::hash` remains `text_hash(&text)`, so clipping the same posting twice or clipping a posting already in
the feed resolves to the same record and Extract cache entry.

### 2. `crates/resume-ingest` (`from_browser`)
Add a public `BrowserCapture` struct and `pub fn from_browser(capture: BrowserCapture) -> Result<Posting, IngestError>`:

- **URL sanitization:** Validate `http`/`https` via `url::Url::parse`, prefer `canonicalUrl` when valid and same-site (or
  canonical employer URL), strip `utm_*` tracking parameters (reusing existing link cleanup logic), and store in both
  `Posting.source` (raw tab URL) and `Posting.url` (cleaned canonical URL).
- **Extraction precedence:**
  1. **User selection (`selected_text`):** If trimmed text is ≥ 80 characters, normalize with `text::tidy_pasted`. Pull
     optional metadata (`title`, `company`, `location`, `salary`) from `json_ld` / `meta` when available without
     replacing the user's chosen text.
  2. **JSON-LD `JobPosting` (`json_ld`):** Parse each string via existing `page::find_job` + `page::job_posting` (making
     them `pub(crate)` in `page.rs`). Use when description length ≥ `MIN_PAGE_TEXT` (400 chars). Gives structured
     `title`, `company`, `location`, `baseSalary`, and clean `html_to_text` output.
  3. **Rendered main HTML (`main_html`):** Run existing `page::read` / `text::html_to_text` when non-empty and resulting
     text ≥ 150 characters.
  4. **Rendered plain text (`main_text`):** Fallback via `text::tidy_pasted` (handles Shadow DOM / custom canvas-free
     widgets where `innerText` is cleaner than serialized HTML). Reject with `IngestError::TooLittleText` if final text
     is < 80 characters.
- **Metadata fallback:** If JSON-LD didn't supply `title`/`company`, fall back to `meta.ogTitle` / `pageTitle` and
  `meta.ogSiteName` (filtering out generic board names like `"LinkedIn"`, `"Indeed"`, `"Glassdoor"` so Extract names the
  real employer cleanly).
- **Salary:** Reuses `page::base_salary` on JSON-LD `baseSalary`; `resume_core::salary::find` runs automatically on
  display for text-only salaries.

### 3. `app/src-tauri` & `app/src`
- **`jobs::add_browser_job(app: &Arc<App>, capture: BrowserCapture) -> Result<(JobRow, bool)>`:**
  - Checks whether `store.posting_by_hash(&posting.hash)` already exists to report `duplicate: bool`.
  - Saves via `store.put_posting(&posting)`. If the posting already existed as `Method::Pasted` without a URL, updates
    its URL from the browser capture so clipping repairs prior manual pastes.
  - Optionally triggers background company logo fetch if `logo_url` is provided (and isn't a board-host icon; never
    overwrites user-set logos).
- **Tauri Event (`Event::Clip`):**
  - Add `Event::Clip(&'a JobRow)` in `app/src-tauri/src/state.rs`, emitted as `"clip"` in `app/src-tauri/src/lib.rs`.
  - When `focusWindow` is true (and enabled in Settings), unminimize, show, and focus the `"main"` `WebviewWindow`.
- **Svelte UI (`app/src/lib/api.ts`, `app/src/lib/stores/app.svelte.ts`, `app/src/routes/+layout.svelte`):**
  - `onClip(cb)` listener mirrors existing `onNotification((to) => void goto(to))` in `+layout.svelte`.
  - Updates `app.jobs` in place (inserting/moving the clipped `JobRow` to the top of Recent) and navigates to
    `/jobs/${job.id}` (skipped if `app.setupDue` is true, showing a toast instead).
- **Settings (`app/src-tauri/src/dto.rs`, `app/src/routes/settings/Settings.svelte`):**
  - Add a **Browser extension** card in Settings → Sources:
    - Toggle: **Accept clips from browser extension** (**off by default**, opt-in; dynamically starts/stops the
      loopback listener at runtime with no app restart).
    - Status readout: `Listening on 127.0.0.1:47821` (or `Off` / `Port unavailable`).
    - Toggle: **Bring gliide to front when a job is sent** (default: on when bridge is enabled).
    - Optional toggle: **Require pairing token** + copy/regenerate token button.
    - Links/instructions for installing the Chrome/Helium and Firefox extensions.
  - **Sync exclusion:** Keep all extension bridge settings (`extension`) strictly local—do **not** add them to the
    synced allowlist in [docs/github-sync.md](github-sync.md).

---

## Extension Design (`extension/`)

### Workspace Layout
Keep the extension in a standalone top-level `extension/` directory inside this monorepo (so the HTTP contract stays
versioned alongside `app/src-tauri/src/clip.rs` and `crates/resume-ingest`, while Tauri builds, Rust tests, and
`design/lint.mjs` remain decoupled):

```text
extension/
  README.md                    # Install (Chrome, Helium, Firefox), dev, build & store packaging
  package.json                 # WXT targeting chrome-mv3 & firefox-mv3
  tsconfig.json
  wxt.config.ts                # Manifest generation per target browser
  entrypoints/
    background.ts              # Loopback port discovery, GET /v1/health, POST /v1/clip, badge feedback
    popup/
      index.html               # Compact ~320px Paper & Ink popup (light/dark + reduced-motion)
      main.ts                  # Preview state, Send to gliide, Copy text, error/fallback handling
      style.css                # Matches design/tokens.css values (paper/ink/accent)
    options/
      index.html               # Optional pairing token input, custom port override, shortcut hint
      main.ts
  lib/
    extract.ts                 # Injected on-demand into active tab via scripting.executeScript
    bridge.ts                  # Loopback client (health check, port cache, POST /v1/clip)
    format.ts                  # Clean plain-text formatter for Mode A (Copy text)
    types.ts                   # Shared ClipPayload / ClipResponse types matching Rust DTOs
  icons/
    16.png, 32.png, 48.png, 128.png
```

### Manifest Permissions (Minimal Surface)
```json
{
  "manifest_version": 3,
  "permissions": ["activeTab", "scripting", "clipboardWrite", "storage"],
  "host_permissions": ["http://127.0.0.1/*"],
  "commands": {
    "clip-to-gliide": {
      "suggested_key": {
        "default": "Alt+Shift+G",
        "mac": "Alt+Shift+G"
      },
      "description": "Send current job posting to gliide"
    }
  }
}
```
- **No `<all_urls>`**, **no persistent `content_scripts`**, **no `tabs`**, **no `cookies`**, **no `history`**.
- **Firefox MV3 note:** Firefox allows users to revoke `host_permissions` independently. Before calling `fetch`, the
  background worker checks `browser.permissions.contains({ origins: ["http://127.0.0.1/*"] })`; if missing, the popup
  shows a one-click **Allow local connection** button (`browser.permissions.request(...)`) while keeping **Copy text**
  immediately usable.

### On-Demand DOM Extraction (`lib/extract.ts`)
Runs inside the active tab only when invoked. Must stay lightweight and resilient to markup churn:

1. **Selection first:** Capture `window.getSelection()?.toString().trim()`. If ≥ 80 chars, mark capture source as
   `selection` (still collect `url`, `jsonLd`, and `meta` for metadata enrichment).
2. **JSON-LD harvest:** Collect raw text of all `<script type="application/ld+json">` tags containing `JobPosting` (the
   heavy parsing happens in Rust).
3. **Container selection (split-pane aware):**
   - Check a small ordered list of high-signal job-detail container selectors for major split-pane boards where `<main>`
     otherwise contains dozens of sidebar search results:
     - LinkedIn: `.jobs-search__job-details`, `.job-view-layout`, `#job-details`
     - Indeed: `.jobsearch-ViewJobLayout--embedded`, `#jobDescriptionText`, `.jobsearch-JobComponent`
     - Glassdoor: `[data-test="job-details"]`, `[class*="JobDetails_jobDetailsContainer"]`
     - Workday: `[data-automation-id="jobPostingPage"]`, `[data-automation-id="jobPostingDescription"]`
     - Greenhouse / Lever / Ashby / Handshake: `#content`, `.posting-page`, `[data-testid="job-description"]`, `main`
   - Fallback chain: `main` → `[role="main"]` → `article` → `document.body`.
4. **Sanitized snapshot:**
   - Clone the chosen container, remove `<script>`, `<style>`, `<noscript>`, `<svg>`, `<nav>`, `<footer>`, `<aside>`,
     `<form>`, and `[aria-hidden="true"]` nodes.
   - Read `mainHtml` (capped at e.g. 512 KB) and `mainText` (`innerText`, capped at 128 KB).
5. **Metadata & logo:** Read `location.href`, `<link rel="canonical">`, `document.title`, `og:title`, `og:site_name`,
   `og:url`, and best non-board company image/icon URL.
6. **Clean plain-text copy (Mode A):** Normalize whitespace/bullets so pasting into gliide or a notes app is clean
   immediately.

### Popup UX & Visual Spec
- **Size:** `320px` wide, compact vertical rhythm, zero scrollbars on typical pages.
- **Visual language:** Follows gliide's **Paper & Ink** palette (`#FAF9F6` paper / `#18181B` ink in light; dark mode
  via `prefers-color-scheme: dark`; `prefers-reduced-motion: reduce` disables transitions).
- **States:**
  - *Ready + Connected:* Shows role/company preview, source pill (`Selection` / `JobPosting` / `Page text` + char
    count), green status dot (`gliide 0.14.0`), primary **Send to gliide** (`Enter`) button, secondary **Copy text** (`C`)
    button.
  - *Ready + gliide Closed:* Neutral status dot (`gliide isn't running`), primary **Copy text** (`Enter`) button,
    secondary muted note ("Start gliide to send directly").
  - *Sent:* Inline check state (`Opened in gliide` or `Already in gliide`) and auto-closes popup after ~900 ms (or on
    `Esc`).
  - *Unreadable / Restricted Page* (`chrome://`, `about:`, PDF viewer, `< 100` chars): Explains clearly ("Can't read
    this page—highlight the job description and try again").
- **Direct shortcut (`Alt+Shift+G`):** Clips immediately without opening the popup; flashes toolbar badge `✓` (green,
  2 s) on success, `📋` if copied via fallback, or `!` (amber) on error.

---

## Cross-Browser Packaging & Distribution

| Target | Build Output | Distribution Channel | Notes |
|---|---|---|---|
| **Chrome / Helium / Edge / Brave / Arc** | `extension/.output/chrome-mv3.zip` | Chrome Web Store ($5 one-time) + GitHub Release artifact | Helium installs directly from Chrome Web Store via its privacy proxy; unpacked zip works for local testing |
| **Firefox (Win + Mac)** | `extension/.output/firefox-mv3.zip` + source archive | Firefox Add-ons / AMO (free) | Include reproducible build instructions (`pnpm install --frozen-lockfile && pnpm build:firefox`) for AMO review |
| **Safari (macOS, Phase 2)** | Xcode `.appex` wrapping `chrome-mv3` assets | Bundled inside notarized `gliide.app/Contents/PlugIns/` | Uses existing Developer ID cert & `app/scripts/release-macos.sh`; requires sandboxed `.appex` entitlements (`com.apple.security.app-sandbox` + `com.apple.security.network.client`) |

---

## Suggested Milestone Breakdown

| Step | Status | Scope | Done when |
|---|---|---|---|
| **E1: Rust ingestion & loopback bridge** | Done | Add `Method::Browser` (`resume-core`), `BrowserCapture` + `from_browser` (`resume-ingest`), opt-in loopback server `app/src-tauri/src/clip.rs` (`GET /v1/health`, `POST /v1/clip`, Origin/CSRF/size/rate checks), `jobs::add_browser_job`, `Event::Clip` + Svelte navigation, Settings → Sources toggle & status | `cargo test --workspace` passes (including unit tests for `from_browser` + HTTP security & toggle tests); `pnpm check` / `pnpm build` / `node design/lint.mjs` pass |
| **E2: MV3 extension (Chrome & Helium)** | Done | Scaffold `extension/` with WXT + TypeScript, `lib/extract.ts`, `lib/bridge.ts`, Paper & Ink popup, Mode A (Copy) + Mode B (Send) + `Alt+Shift+G` quick clip, optional pairing token in Options | `tsc --noEmit`, 26 Vitest unit tests, and `chrome-mv3` build & zip succeed cleanly |
| **E3: Firefox parity & release pipeline** | Done (CI & zips ready; store listing manual) | `firefox-mv3` target (`browser_specific_settings.gecko`), revocable `127.0.0.1` permission UX, GitHub Actions CI (`extension` job) building Chrome/Helium + Firefox bundles, AMO source zip & publishing docs | `firefox-mv3` build, zip, and AMO source archive succeed cleanly with 0 warnings |
| **E4 (Phase 2): Safari `.appex` + `gliide://` wake-up** | Planned | Add `tauri-plugin-single-instance` + `tauri-plugin-deep-link` (`gliide://open`) so the extension can launch gliide when closed; embed signed Safari Web Extension `.appex` in `gliide.app/Contents/PlugIns/` via `release-macos.sh` | Safari user enables extension in Safari → Settings → Extensions after installing `gliide.app` with zero separate store download |
