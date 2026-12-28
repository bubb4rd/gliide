# GitHub Private Repo Data Store & Sync

A design spec for backing up and syncing gliide's data through a user's own private GitHub repository.

## Why GitHub

gliide runs without a hosted backend, user accounts, or gliide-owned servers: model calls run through the user's own agent CLIs (`claude -p`, `codex exec`, `agy -p`). Sync should follow the same contract:

- **Zero gliide infrastructure.** No sync server, no database hosting, no subscription, no third-party access to resumes or interview notes.
- **Full ownership and portability.** Your career data lives as readable, schema-validated JSON in a private repo you control. You get Git version history for free, and you can inspect, diff, or edit files directly on GitHub or in an editor.
- **Cross-platform by default.** Talking to GitHub over HTTPS via the GitHub REST & Git Data API (`reqwest`, already in the workspace) works identically on macOS, Windows, and future iOS—no `git` binary or SSH setup required.
- **Two goals, one mechanism.** Works both as **cloud backup + restore on a new machine** and as **two-way multi-device sync** across machines.

## Principles

| Principle | Mechanism |
|---|---|
| Private only | gliide verifies `private == true` on connect and before every push; public repos are refused |
| SQLite stays local | `gliide.sqlite` remains the fast local runtime store and cache; it is never committed as a binary blob |
| Clean, diffable files | Canonical records are projected into deterministic, pretty-printed JSON files (sorted keys, trailing newline) |
| Human-editable safely | Hand edits to `bank.json`, `masters/*.json`, or `stories/*.json` are validated on pull before touching SQLite; invalid edits surface a clear error and never corrupt local data |
| No secrets in Git | Tokens, agent paths, local export paths, and feed credentials are excluded by an explicit allowlist |
| Atomic remote commits | Pushes use the GitHub Git Data API (blobs -> tree -> commit -> ref) so multi-file updates land in one commit with no partial writes |
| Offline-first | gliide never blocks UI edits or app quit on the network; pending changes push when back online |

## Auth & Transport

### Authentication

Two supported flows, both storing the token only in the OS credential store via the `keyring` crate (macOS Keychain, Windows Credential Manager, iOS Keychain):

1. **GitHub OAuth Device Flow (primary UX).**
   - Uses a public GitHub App / OAuth App client ID (no client secret needed; zero backend).
   - User clicks **Connect GitHub** -> gliide shows a short code and opens `github.com/login/device` -> polls until authorized -> stores token in OS Keychain.
   - Ideally a **GitHub App** with per-repository selection so the user can grant access to *only* their single `gliide-data` repo rather than every private repo in their account.
2. **Fine-Grained Personal Access Token (fallback).**
   - User pastes a Fine-Grained PAT scoped strictly to `Contents: Read and write` + `Metadata: Read-only` on the chosen repository.
   - Useful for power users, GitHub Enterprise Server, or anyone who prefers explicit PAT rotation.

The token is never written to `gliide.sqlite`, `settings.json`, logs, or the synced repository.

### Transport: GitHub Git Data API

No dependency on a local `git` CLI, SSH agent, or `libgit2`:

- **Check remote head:** `GET /repos/{owner}/{repo}/git/ref/heads/{branch}` with `If-None-Match` (ETag). A `304 Not Modified` costs almost nothing and does not count against the primary rate limit.
- **Pull changes:** `GET /repos/{owner}/{repo}/git/trees/{sha}?recursive=1` -> diff blob SHAs against the locally cached `sync_tree` -> fetch only changed blobs (`GET /repos/{owner}/{repo}/git/blobs/{blob_sha}`).
- **Push changes (atomic):**
  1. Upload blobs only for files whose content hash changed (`POST /git/blobs`).
  2. Create a new tree anchored on `base_tree: last_synced_tree_sha`, including deletions (`sha: null`) (`POST /git/trees`).
  3. Create a commit with `parents: [remote_head_sha]` and a readable message (e.g. `sync: update bank, 2 applications (macOS)` or `sync: add debrief for Acme Technical`) (`POST /git/commits`).
  4. Fast-forward the branch ref (`PATCH /git/refs/heads/{branch}` with `force: false`).
  5. If step 4 returns `422` (another device or human pushed in the meantime), re-pull, run the three-way merge, and retry once.

### Repo Setup Guardrails

- **Create repo in-app:** `POST /user/repos` with `{ "name": "gliide-data", "private": true, "auto_init": true }`.
- **Link existing repo:** Fetch `GET /repos/{owner}/{repo}`. If `private != true`, block connection with a clear explanation (resumes, phone numbers, salary notes, and interview debriefs must not be pushed to a public repo). Re-check `private == true` periodically and before pushing after a visibility change or auth refresh.
- **Auto-generated `README.md`:** Written on repo initialization explaining the folder structure, which files are safe to edit by hand, and a warning not to make the repository public.

## Repository Layout

One canonical file per top-level entity keeps diffs readable, lets humans edit directly, and prevents unrelated edits across devices from colliding.

```text
gliide-data/
  README.md                          # Explains layout, hand-editing rules, privacy reminder
  gliide.json                        # Manifest: format version, gliide version, last sync metadata
  settings.json                      # Portable preferences only (explicit allowlist)
  bank.json                          # Current experience bank (human-editable)
  masters/
    swe.json                         # Current master definitions (human-editable)
    design.json
  stories/
    <story-id>.json                  # Interview stories (human-editable)
  applications/
    <app-id>.json                    # Application + status_changes + rounds + preps + debriefs + cover + sent resume
  postings/
    <posting-id>.json                # Only postings linked to an application or saved draft (plus extracted requirements)
  analyses/
    <analysis-id>.json               # Analysis + draft_events (only for open/referenced postings)
  logos/
    index.json                       # Synced company logo metadata + removed-logo tombstones
    <company-key>.png                # User-uploaded and referenced company logos (128px PNG or SVG)
  practice/
    <practice-id>.json               # Practiced answers & feedback (plus live_runs / live_turns per round)
  revisions/
    bank/<hash>.json                 # Immutable content-addressed bank revisions referenced by analyses
    masters/<master-id>/<hash>.json  # Immutable content-addressed master revisions referenced by analyses
```

### Exact Table Mapping (`gliide.sqlite` -> GitHub)

Every table in `crates/resume-store` is explicitly classified so nothing is synced by accident.

| SQLite Table | Synced? | Repo Path | Notes |
|---|---|---|---|
| `bank_revs` (current) | Yes | `bank.json` | Pretty-printed `Bank` JSON; human-editable |
| `bank_revs` (historical) | Yes (referenced) | `revisions/bank/<hash>.json` | Only revisions referenced by a synced `analysis` (or all if small); immutable |
| `masters` + `master_revs` (current) | Yes | `masters/<id>.json` | Pretty-printed `Master` JSON; human-editable |
| `master_revs` (historical) | Yes (referenced) | `revisions/masters/<master_id>/<hash>.json` | Only revisions referenced by a synced `analysis`; immutable |
| `stories` | Yes | `stories/<id>.json` | Pretty-printed `Story` JSON; human-editable |
| `applications` | Yes | `applications/<id>.json` | Bundled with `status_changes`, `rounds`, `debriefs`, `covers`, `sent` resume JSON, `sent_template`; strips machine-local `resume_path` / `cover_path` |
| `status_changes` | Yes | inside `applications/<id>.json` | Ordered append-only list; union-merged by `(status, at)` |
| `rounds` | Yes | inside `applications/<id>.json` | Keyed by `round.id` + `updated_at` |
| `debriefs` | Yes | inside `applications/<id>.json` | Keyed by `round_id` + `at` |
| `covers` | Yes | inside `applications/<id>.json` | Keyed by `analysis_id` + `updated_at` |
| `postings` | Selective | `postings/<id>.json` | Only postings referenced by an application or active draft (excludes transient feed lookups); bundles extracted `requirements` so synced jobs never re-run Extract/Suggest on another device |
| `requirements` | Selective | inside `postings/<id>.json` | Bundled per synced posting; reused across models/devices by `extract_key` |
| `preps` | Yes | inside `applications/<id>.json` | Bundled per interview round so synced rounds keep their prep questions and match synced `practice` / `live_runs` |
| `analyses` + `draft_events` | Selective | `analyses/<id>.json` | Bundled per analysis; `draft_events` merged by `seq` / event `id`; reused on open across models/devices unless explicitly re-run |
| `companies`, `logo_lookups` | Selective | `logos/index.json` + `logos/<key>.<ext>` | All user-uploaded (`yours`) logos, fetched logos referenced by synced postings/applications (already resized to 128px PNG or SVG), and `removed` tombstones; unreferenced local feed logos stay local. Missing logos also backfill automatically in the background after sync |
| `practice` + `live_runs` + `live_turns` | Yes | `practice/<id>.json` (or per-round) | Preserves interview practice history and story tellings |
| `dig_answers` | Yes | `digs/<id>.json` | Grounding source for stories with `source.from`; small and immutable |
| `settings` | Allowlist only | `settings.json` | **Synced:** `suggestions_from`, `routes` (role -> agent/model preferences), `theme`, `backdrop`, feed filter rules & watchlist boards. **Never synced:** agent binary paths, `export_dir`, `onboarded`, `whats_new_seen`, Apify API token, `notifications` OS permissions, `check_updates` |
| `digs` | No (cache) | — | Regenerable Dig question cache |
| `feed` | No | — | Polled every 3h; high churn, low value in Git |
| `places` | No | — | Nominatim geocoding cache |
| `notified` | No | — | Device-local banner state |
| `usage`, `bench_runs`, `change_outcomes` | No (v1) | — | Machine-specific latency & telemetry; could later sync as append-only per-device logs if desired |
| Exported PDFs | No | — | Binary bloat; Typst re-renders the exact PDF deterministically from `applications.sent` + `sent_template` |

## Sync Lifecycle & Triggers

Relying solely on "push on app quit" is brittle on desktop: macOS users leave apps open for weeks, sleep the machine, or restart via auto-update, and OS quit hooks time out quickly on slow networks.

gliide uses a layered trigger model:

1. **Pull on launch** (non-blocking background task once `App::open` completes).
2. **Pull on window focus** (throttled: at most once every 2 minutes, using ETag `If-None-Match`).
3. **Debounced auto-push on durable writes** (e.g. 30 seconds after the last write to a synced table, max wait 2 minutes during continuous editing).
4. **Explicit "Sync now"** button in Settings -> Sync and a subtle status indicator in the sidebar foot (Idle / Syncing / N pending / Offline / Needs attention).
5. **Best-effort push on quit** (bounded to e.g. 3 seconds; if offline or unfinished, quit proceeds cleanly and pending changes push on the next launch).

## Three-Way Merge, Deletions & Human Edits

To sync cleanly across multiple devices **and** support direct human edits on GitHub, gliide stores a small local `sync_state` table (never synced):

- `remote_head_sha`: last commit SHA synced with GitHub
- `remote_tree`: map of `repo_path -> (blob_sha, local_content_hash)` representing the common ancestor ("base") at `remote_head_sha`
- `dirty`: whether local writes occurred since the last push

### Per-File Three-Way Decision

On every sync, gliide computes the projected JSON bytes for every local record, hashes them, and compares `(base, local, remote)` per path:

| Base | Local | Remote | Result |
|---|---|---|---|
| X | X | X | No-op |
| X | Y | X | Push `Y` |
| X | X | Z | Pull `Z` into SQLite |
| absent | Y | absent | Push new file `Y` |
| absent | absent | Z | Pull new file `Z` into SQLite |
| X | deleted | X | Delete remotely (`sha: null`) |
| X | X | deleted | Delete locally from SQLite |
| X | Y | deleted | Keep `Y` (edit wins over delete) |
| X | deleted | Z | Keep `Z` (edit wins over delete) |
| X | Y | Z (`Y == Z`) | Converged; update base |
| X | Y | Z (`Y != Z`) | **Conflict** (resolved per record type below) |

### Conflict Resolution by File Type

1. **Immutable files (`revisions/bank/<hash>.json`, `revisions/masters/...`, `dig_answers`):** Content-addressed—cannot conflict.
2. **Structured bundles (`applications/<id>.json`):** Field-level merge before declaring a conflict:
   - `status_changes`: set union by `(status, at)`.
   - `rounds`, `debriefs`, `covers`: merge by child ID + `updated_at`.
   - Scalar fields (`status`, `url`, `notes`): newest `updated_at` wins (with `notes` conflict surfaced if both sides modified non-empty notes).
3. **Human-authored prose (`bank.json`, `masters/<id>.json`, `stories/<id>.json`):** Never silently discard career writing.
   - If both devices (or a human on GitHub + local gliide) edited the same file since `base`, try clean structural merge first (e.g. different entries/bullets touched in `bank.json` merge cleanly by stable entry/bullet ID!).
   - If the *same* bullet text, fact, master selection, or story body changed on both sides, pause sync for that file and present a clear choice in the UI:
     - **Keep this device's version**
     - **Keep GitHub's version**
     - **Keep both** (for bullets: save the other wording as a `variant`; for stories: save a copy)

### Handling Direct Human Edits on GitHub

When a user edits `bank.json`, `masters/<id>.json`, or `stories/<id>.json` directly in GitHub's web editor or VS Code and pushes:

1. gliide pulls the modified blob and parses it with `serde_json` + `resume-core` validation (schema version, unique entry/bullet IDs, valid master -> bank references, date parsing).
2. **If valid:**
   - Computes the new content hash.
   - Inserts a new immutable row into `bank_revs` (marking it `current = 1`) or `master_revs` (updating `masters.rev`), or updates `stories` with the commit's timestamp.
   - Preserves any referenced older revisions so existing analyses stay intact.
   - Recomputes `start`/`end` dates if the user only edited printed `dates`.
3. **If invalid** (syntax error, broken bullet ID, unknown master reference):
   - **Never** overwrites SQLite and **never** pushes over the human's commit.
   - Moves Sync status to **Needs attention** with the exact file path and validation message (e.g. `bank.json: line 42 — duplicate bullet id "acme.2"`), plus actions: **Open file on GitHub**, **Retry pull**, or **Overwrite remote with local**.

## Connect & Restore Flows

Three initial-link scenarios when a user connects a repo in Settings -> Sync:

1. **New / empty repo, existing local data (Backup bootstrap):**
   - gliide confirms `private == true`, initializes `README.md` + `gliide.json`, and pushes the full projected snapshot in one commit.
2. **Existing gliide repo, fresh install (Restore on a new machine):**
   - Offered both in `/welcome` (**Restore from GitHub** on the Experience step, alongside importing a resume) and in Settings -> Sync.
   - Downloads the tree, validates every file, hydrates `gliide.sqlite` in a single SQLite transaction, applies synced portable settings, and reports what was restored (e.g. `1 bank, 3 masters, 14 stories, 28 applications`).
3. **Non-empty gliide repo AND non-empty local store:**
   - Prompts explicitly before moving any data:
     - **Merge both** (union records by ID; prompt on conflicts in `bank.json` / matching master IDs)
     - **Replace this device with GitHub** (creates a local timestamped backup of `gliide.sqlite` first)
     - **Replace GitHub with this device** (new commit on top of remote head—Git history preserves the old remote state)

### Onboarding (`/welcome`) Restore Flow

When someone opens gliide on a new machine (or reinstalls), they should be able to pull their data immediately during setup instead of importing a PDF and re-entering everything later:

- **Placement:** Step 2 (`Experience`, `/welcome?step=resume`), directly under the resume `FileDrop` in the **Other ways to start** card (above **Build a resume with your agent**).
- **Works without an agent:** Unlike importing a PDF/DOCX resume (which runs the `Import` model call), restoring from GitHub needs no agent CLI installed or signed in. Even when the `agentMissing` notice is shown, **Restore from GitHub** remains immediately available.
- **Step-by-step restore UX (2C-2 Split Connect — Unified Two-Pane):**
  1. **Connect:** Clicking **Connect…** on **Restore from GitHub** opens the inline auth card without leaving `/welcome`: OAuth Device Flow (when `GLIIDE_GITHUB_CLIENT_ID` is configured) or Fine-Grained PAT (with a pre-filled GitHub link scoping `Contents: Read and write` + `Metadata: Read-only`). The token is stored only in the OS credential store (`keyring`).
  2. **Pick & verify repo:** Auto-lists accessible private repositories and defaults to `<username>/gliide-data` (or lets the user switch/enter `owner/repo`). gliide runs `preview_repo` (`ensure_private`) and blocks public repositories with a clear explanation.
  3. **Unified two-pane preview & selective restore:** Left pane holds repository selection and three category checkboxes (`Experience & stories`, `Applications & notes`, `Preferences & feed`, backed by `ImportSelection`). Right pane displays the live validated **Backup preview** (`Verified` badge, owner name, experience bank entries/bullets, master titles, story/application counts, and latest commit message) before touching SQLite.
  4. **Hydrate:** Clicking **Restore to this device** runs `pull_restore_selected` transactionally into `gliide.sqlite`, reloads `app.library`, `app.settings` (applying theme/feed preferences immediately), jobs, applications, and feed, and returns to Step 2 showing the restored bank card with the `Restored from owner/gliide-data` status strip.
- **How the remaining `/welcome` steps adapt after restore:**
  - **What it says (`says`):** Pre-filled with the restored bank's auto-derived filters plus any synced custom feed filters and watchlist boards from `settings.json`.
  - **Agents (`agent`):** Still shown because agent CLI binaries and logins are machine-local (never synced); pre-selects the synced default role agent so the user can verify it's installed and signed in on this device.
  - **Appearance (`look`):** Pre-selected to the synced theme from `settings.json` (applied immediately upon restore).
  - **Ready (`ready`):** Summarizes the restored bank, connected GitHub repo (`Synced with owner/gliide-data`), feed filters, and local agent status. Users who already have an agent ready can also use **Skip setup** right after restoring to jump straight to Home.
- **Edge cases:**
  - **Empty repo chosen during onboarding:** Tell the user the repo has no gliide data yet, and offer to keep it linked for backup after they import a resume (or pick another repo).
  - **Invalid hand-edited JSON in the repo:** Never write partial data to SQLite; surface `{path}: {message}` with **Open file on GitHub** and **Try again**.
  - **Local bank already exists:** Once a bank is present on Step 2, connecting a non-empty repo routes through the standard Scenario 3 prompt (**Merge both** / **Replace this device** / **Replace GitHub**) in Settings -> Sync.

## Proposed Implementation Architecture

### New Crate: `crates/resume-sync`

Pure Rust, testable offline against an in-memory mock `Remote` trait (no GitHub calls in unit tests):

- `format.rs` — Deterministic JSON projection (`Store -> BTreeMap<RepoPath, Vec<u8>>`) and validated ingestion (`RepoSnapshot -> Store`), plus `settings.json` allowlist filtering.
- `merge.rs` — Three-way tree diff, deletion handling, structural merge for `Bank` (by entry/bullet ID) and `Application` bundles, and typed `Conflict` descriptors.
- `github.rs` — `Remote` implementation over `reqwest` using GitHub REST + Git Data API, ETag support, privacy check, repo creation, and OAuth Device Flow polling.
- `engine.rs` — Orchestrates pull -> validate -> merge -> apply -> push with retry on fast-forward `422`.

### App Integration (`app/src-tauri/src/sync.rs` + `app/src/lib/SyncRestore.svelte` + `app/src/routes/settings/Sync.svelte`)

- Keychain storage via `keyring` (`service = "dev.bubb4rd.gliide"`, `account = "github-sync-token"`).
- Local `sync_state` and `sync_tree` tables managed idempotently by `resume-sync::state` inside `gliide.sqlite`.
- Tauri commands (`sync_status`, `sync_auth_pat`, `sync_device_start`, `sync_device_poll`, `sync_list_repos`, `sync_preview_repo`, `sync_create_repo`, `sync_restore_repo`, `sync_push`, `sync_now`, `sync_disconnect`) serialized via `app.sync_lane` without holding `app.store` across network awaits.
- Shared 2C-2 Split Connect UI (`SyncRestore.svelte`) used in both `/welcome` (Experience step) and `Settings -> Sync` (`Sync.svelte`), plus full two-way **Sync now**, **Push backup**, conflict resolution (`This device` / `GitHub` / `Keep both`), and **Disconnect** / **Sign out**.

### Rollout Phases

| Phase | Status | Scope | Exit criteria |
|---|---|---|---|
| **S1: Projection + Local Snapshot** | Done | `resume-sync` format/import/validation + `sync_state` schema; unit tests proving lossless round-trip of a populated `Store` (all synced tables) | `export -> fresh Store -> import -> export` is byte-identical |
| **S2: Backup & Restore** | Done | GitHub API client (`Remote`), `private == true` guardrail, Device Flow + PAT in Keychain, create/link repo, push & fresh-machine restore (Settings -> Sync and `/welcome` Experience step) | Full backup from Mac A -> clean restore onto Mac B (or Windows) during `/welcome` or Settings works end-to-end |
| **S3: Two-Way Sync & Human Edits** | Done | Three-way merge, structural `Bank` merge, deletions, SQLite update hook + debounced auto-push (30 s / 2 min max), launch & throttled focus pull (ETag `If-None-Match`), bounded 3 s push on quit, sidebar foot status indicator, conflict UI, human-edit validation errors | Concurrent edits across two machines + direct GitHub web edit merge cleanly or surface exact conflict/validation UI |
