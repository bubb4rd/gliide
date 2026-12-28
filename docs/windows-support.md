# Windows Support Scope & Plan

A scoping and implementation plan for shipping gliide on Windows (`x86_64` first, `aarch64` optional), grounded in an audit of the current codebase.

## Current Readiness

Most of gliide's architecture is already portable:

- **Core crates are pure Rust:** `resume-core`, `resume-render` (embedded Typst + bundled OFL fonts + pure-Rust `hayro` PDF readback), `resume-ingest`, `resume-store` (SQLite via `rusqlite`), `resume-tailor`, `resume-pipeline`, and `resume-bench` have no macOS dependencies.
- **Tauri shell already separates macOS-only APIs:**
  - `app/src-tauri/Cargo.toml` gates all `objc2*` and `block2` crates under `[target.'cfg(target_os = "macos")'.dependencies]`.
  - `app/src-tauri/src/export.rs` already falls back to `resume_render::pdf_text` off macOS (`#[cfg(not(target_os = "macos"))]`).
  - `app/src-tauri/src/window.rs` already has a `#[cfg(not(target_os = "macos"))]` window builder path.
  - `app/src-tauri/src/notify.rs`, `background.rs`, and `speech.rs` already compile off macOS with safe stubs.
  - `app/src-tauri/src/feed.rs` uses `std::fs::File::try_lock` (cross-platform in Rust 1.89+).
  - `app/src-tauri/src/state.rs::data_dir()` already uses `dirs::data_dir()` (`%APPDATA%\dev.bubb4rd.gliide` on Windows).
  - `app/src/lib/keys.ts` already maps `mod+` to `Ctrl` off macOS (`MAC ? e.metaKey : e.ctrlKey`).

The remaining work falls into **P0 (required for a real, installable Windows v1)** and **P1 (native Windows feature parity after v1)**.

---

## P0 — Required for Windows v1

### 1. Agent CLI discovery & subprocess execution (`crates/resume-llm`)

Every model call currently assumes a Unix environment in `crates/resume-llm/src/cli.rs`:

- **Binary discovery (`cli::find`):**
  - Currently inspects `$HOME/.local/bin`, `$HOME/.claude/local`, `/opt/homebrew/bin`, `/usr/local/bin`, `~/.nvm/versions/node`, and falls back to `/bin/zsh -lic "command -v <name>"`.
  - **Windows changes:**
    - Check `%USERPROFILE%\.local\bin`, `%USERPROFILE%\.claude\local`, `%APPDATA%\npm`, `%LOCALAPPDATA%\Programs`, `%LOCALAPPDATA%\Microsoft\WinGet\Links`, `%USERPROFILE%\scoop\shims`, `nvm-windows` (`%NVM_HOME%`), and `PATH`.
    - Resolve Windows executable extensions (`.exe`, `.cmd`, `.bat`) in order; npm-installed CLIs (`claude`, `codex`, `agy`) are frequently `.cmd` shims on Windows.
    - Replace `/bin/zsh -lic` fallback with `where.exe <name>` on Windows.
- **Subprocess spawning (`cli::run` and provider files):**
  - Set `creation_flags(0x08000000)` (`CREATE_NO_WINDOW`) via `std::os::windows::process::CommandExt` on every spawned `Command` (`claude`, `codex`, `agy`, `where.exe`, version/auth probes) so headless calls never flash a black console window over the Tauri UI.
  - Handle `.cmd` / `.bat` invocation cleanly (either invoke via `cmd.exe /C` when the discovered path ends in `.cmd`/`.bat`, or resolve the underlying Node script / `.exe` directly to avoid `cmd.exe` quoting and argument-splitting pitfalls).
  - `cli::path_with`: don't fall back to `["/usr/bin", "/bin"]` when `PATH` is unset on Windows.
- **Antigravity (`agy`) Windows command-line length limit (resolved):**
  - `crates/resume-llm/src/antigravity.rs` previously passed the full prompt, schema, and settings as CLI arguments (`agy -p ...`), hitting Windows' 8,191-char (`cmd.exe`) and 32,767-char (`CreateProcessW`) limits on large prompts.
  - Resolved by using `agy --input-format stream-json --output-format stream-json` with the prompt sent on stdin as an NDJSON `user` event, and passing `--json-schema` and `--settings` via temp files.
  - `cli::find` on Windows also checks `%LOCALAPPDATA%\<name>\bin` and prefers native `.exe` binaries ahead of `.cmd`/`.bat` shims across candidate directories.
- **Provider tests on Windows:**
  - `crates/resume-llm/tests/{claude,codex,antigravity}_cli.rs` are currently `#![cfg(unix)]` because `tests/fake/mod.rs` writes `#!/bin/sh` scripts with `PermissionsExt`.
  - Add a tiny Rust fake-agent test binary (or `.cmd` wrapper) so `cargo test --workspace` verifies CLI flags, JSON parsing, repair turns, and timeouts on `windows-latest` CI too.

### 2. Paths & Desktop Defaults (`app/src-tauri`)

- **`state.rs::default_settings()`:** Currently computes `export_dir` from `std::env::var_os("HOME")` falling back to `"/"` -> `"/Documents/Resumes"` on Windows! Switch to `dirs::document_dir().or_else(dirs::home_dir)` joining `"Resumes"`.
- **`lib.rs` startup error:** Line 66 says `"no data folder: HOME isn't set"` -> change to OS-neutral `"no app data folder available"`.
- **File naming & paths:** Verify `export.rs` slugging strips Windows-illegal filename characters (`< > : " / \ | ? *`) and reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`LPT9`).
- **Tauri config & capabilities:** Verify `app/src-tauri/tauri.conf.json` works cleanly on Windows:
  - `app.windows[0].transparent: true` + `titleBarStyle: "Overlay"` + `macOSPrivateApi: true` are macOS-centric. On Windows, use a clean native titlebar (or `window.rs` conditional configuration without `transparent: true` unless Mica is explicitly applied and tested) so WebView2 renders crisp borders, native snap layouts, and minimize/maximize/close controls with zero visual artifacts.

### 3. UI Platform Adaptation (`app/src`)

Even though `app/src/lib/keys.ts` already maps `mod+` to `Ctrl` on Windows, the UI currently hardcodes macOS glyphs, chrome spacing, and copy:

- **Platform helper (`app/src/lib/platform.ts`):**
  - Export `isMac`, `modKey` (`"⌘"` vs `"Ctrl+"`), `fmtKbd("mod+k")` -> `"⌘K"` / `"Ctrl+K"`, `revealLabel` (`"Show in Finder"` vs `"Show in Explorer"`), `deviceLabel` (`"this Mac"` vs `"this PC"` or OS-neutral `"this device"`), and `mapUrl(lat, lon, label)` (`maps.apple.com` on macOS, OpenStreetMap or Google Maps on Windows).
- **Shortcut badges & tooltips:** Replace hardcoded `"⌘K"`, `"⌘V"`, `"⌘Z"`, `"⌘,"`, `"⌘D"`, `"⌘J"`, `"⌘R"`, `"⌘."`, `"⌘⏎"` across `app/src/lib/ui/` and `app/src/routes/` with the platform formatter.
- **Direct `e.metaKey` checks:** Audit components like `Debrief.svelte` (lines 320, 352) that check `e.metaKey` directly instead of `isMac ? e.metaKey : e.ctrlKey`.
- **Window chrome & sidebar top inset:**
  - `+layout.svelte` and `Toolbar.svelte` currently reserve 52px at the top of the sidebar for macOS traffic lights and apply `data-vibrancy`. On Windows with a native titlebar, remove the 52px traffic-light spacer (set a CSS custom property or `data-platform="windows"` on `<html>`) so the sidebar starts cleanly at the top.
- **OS-specific copy cleanup:** Replace remaining `"on this Mac"`, `"macOS asks once"`, and `"System Settings"` strings in Settings, Benchmark, Usage, Startup, and Interview screens with platform-aware or OS-neutral wording.
- **Feature gating in UI:** On Windows v1, hide or cleanly label unsupported macOS-only controls rather than showing dead buttons:
  - **Spoken practice (`Speak` button):** Already hides/disables via `speech.off` when `speech_status()` returns unavailable; ensure copy doesn't say `"macOS"`.
  - **Background feed pull (`Pull while gliide is closed`):** Already returns `BackgroundStatus::Unsupported`; ensure Settings -> Feed hides the macOS Login Items row cleanly until Windows Task Scheduler ships.
  - **Round notifications:** Hide or mark as unavailable in Settings -> Notifications until Windows Toast notifications ship.

### 4. CI, Packaging, Signing & Auto-Update

- **CI matrix (`.github/workflows/ci.yml`):**
  - Add a `windows-latest` job running `pnpm check`, `pnpm build`, `cargo test --workspace --locked`, and `cargo check --manifest-path app/src-tauri/Cargo.toml` (plus optional `pnpm tauri build --no-bundle` / installer smoke check on tags).
- **Installer format (`tauri.conf.json`):**
  - Ship **NSIS** (`*-setup.exe`, default for Tauri 2 updater on Windows) as the primary installer; optionally also emit `.msi` (WiX) for enterprise/IT users.
  - Verify `icons/icon.ico` is valid and crisp at 16/32/48/256px.
- **Updater (`latest.json` multi-platform manifest):**
  - Currently `app/scripts/release-macos.sh` generates `latest.json` with only `darwin-aarch64`.
  - Move release assembly (or add a merge script / GitHub Actions release workflow) that combines `darwin-aarch64` (and `darwin-x86_64` if desired) + `windows-x86_64` (`nsis` `.exe` + `.sig` signed with the same minisign key `gliide-updater.key`) into one `latest.json` uploaded to the GitHub release.
- **Code signing (Windows SmartScreen):**
  - Unsigned Windows installers trigger Windows Defender SmartScreen ("Windows protected your PC").
  - **Recommended:** Azure Trusted Signing (low monthly cost, integrates cleanly with GitHub Actions + `signtool.exe`, builds reputation fast) or an EV/OV code-signing certificate.
  - Document the signing env vars in `RELEASING.md` alongside macOS Developer ID / notarization.

---

## P1 — Native Windows Parity (Post-v1)

Once Windows v1 is shipping and stable, bring the three macOS-only OS integrations to parity:

| Feature | macOS Today | Windows (W4) | Notes |
|---|---|---|---|
| **Round notifications** (`notify.rs`) | `objc2-user-notifications` (`UNUserNotificationCenter`) | WinRT Toast notifications (`windows` crate `UI_Notifications`, `HKCU` AUMID registration, `ToastNotification::Activated`) | Supports day-before, hour-before, and debrief-due banners; clicking a toast brings gliide to front and navigates to `/jobs/<id>`; opens `ms-settings:notifications` when blocked |
| **Background feed pull** (`background.rs`) | `SMAppService` + LaunchAgent plist (`gliide --pull-feed`) | Windows Task Scheduler (`schtasks.exe` per-user `LeastPrivilege` XML task `gliide-feed-pull`, hidden window, `CREATE_NO_WINDOW`) | Same `feed.lock` coordination (`File::try_lock`); requires no admin rights; honors `every_hours`; opens `taskschd.msc` when disabled |
| **Spoken practice** (`speech.rs`) | `AVAudioEngine` + `SFSpeechRecognizer` (`requiresOnDeviceRecognition`) | WinRT `Windows.Media.SpeechRecognition.SpeechRecognizer` (`ContinuousRecognitionSession`) | Streams partial hypotheses and finalized utterances into the same `Transcript` / `Hearing` / `Heard` flow; opens `ms-settings:privacy-microphone` or `ms-settings:privacy-speech` when denied |
| **Window material** (`window.rs`) | `NSVisualEffectMaterial::Sidebar` | Windows 11 Mica (`window_vibrancy::apply_mica`) when build ≥ 22000 and transparency is enabled | Keeps opaque `--sidebar` fallback on Windows 10 and whenever transparency is disabled in Windows Personalization settings |

---

## Suggested Milestone Breakdown (M7a — Windows)

Split M7 in `ARCHITECTURE.md` so Windows ships independently of iOS:

| Step | Status | Work | Done when |
|---|---|---|---|
| **W1: Compiles & passes tests on Windows** | Done | Fix `cli.rs` (`find`, `path_with`, `CREATE_NO_WINDOW`, `.cmd` handling), `state.rs` (`default_settings` via `dirs`), `export.rs` filename sanitization, cross-platform `resume-llm` fake-binary tests, add `windows-latest` to `ci.yml` | Green `ci.yml` on both `macos-latest` and `windows-latest` |
| **W2: Native Windows UI polish** | Done | `platform.ts` helper, `Ctrl+` shortcut badges, `e.metaKey` audit, Windows titlebar & sidebar spacing (`window.rs` + `data-platform`), OS-neutral copy, clean hiding of macOS-only controls | Full walkthrough (import -> job -> tailor -> export PDF -> applications -> interview prep) on Windows 11 with zero layout glitches or macOS strings |
| **W3: Packaging, signing & updater** | Implemented (pending CI & Windows smoke test) | NSIS `currentUser` installer config, `agy -p` Windows 8 KB / 32 KB pre-flight guard (`antigravity.rs`), `.github/workflows/release-windows.yml`, multi-platform `app/scripts/merge-latest-json.mjs`, updated `RELEASING.md` | Fresh install on Windows 11 from `.exe`, auto-update from `vX.Y.Z` to `vX.Y.Z+1`, verified with `claude` / `codex` / `agy` |
| **W4: Platform parity (P1)** | Implemented (pending Windows smoke test) | WinRT Toast notifications (`notify.rs`), Task Scheduler `--pull-feed` (`background.rs`), WinRT continuous speech recognition (`speech.rs`), Windows 11 Mica with Win 10 opaque fallback (`window.rs`), Windows Notifications & Feed settings UI | Notifications, background feed pull, spoken practice, and Mica verified natively on Windows 11 |
