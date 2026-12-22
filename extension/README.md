# gliide Browser Helper Extension

A lightweight, cross-browser Manifest V3 extension built with [WXT](https://wxt.dev/) and TypeScript. It lets you:

- **Send to gliide** (`Enter` or `Alt+Shift+G`): captures the current job posting (selection, `JobPosting` JSON-LD, or split-pane posting container + canonical URL and metadata) and posts it to the local gliide bridge on `http://127.0.0.1:47821–47825`.
- **Copy text** (`C`, or automatic fallback when gliide is closed): copies clean, normalized plain text ready to paste anywhere.

Expand the preview to review or edit the full text. Generic pages open as editable **Raw page text**.
On unreadable pages, paste the job description. The editor uses **⌘ Enter** or **Ctrl Enter** for
the primary action and keeps Enter for new lines. Jobs need 80 characters to send.

## Privacy & Permissions

- **Zero hosted backend:** communicates only with `http://127.0.0.1` on your machine.
- **Click-to-read only:** uses `activeTab` + on-demand `scripting` only when you click the toolbar icon or press `Alt+Shift+G`. No `<all_urls>`, no persistent `content_scripts`, no `tabs`, `cookies`, or `history` permissions.

## Prerequisites

- Node.js `>= 20.19` (or `>= 22.12`)
- `pnpm` (v9.15+)

```bash
cd extension
pnpm install
```

The popup and settings use Svelte components from `app/src/lib/ui` and bundled fonts and tokens
from `design/`. Both directories are included in the Firefox source archive. Only the extension
dependencies need to be installed.

## Development & Verification

```bash
pnpm test            # Run Vitest unit tests
pnpm typecheck       # Check TypeScript and Svelte components
pnpm dev             # Launch WXT dev server for Chrome / Helium
pnpm dev:firefox     # Launch WXT dev server for Firefox
```

## Build

```bash
pnpm build           # Outputs unpacked Chrome/Helium/Edge/Brave/Arc build to .output/chrome-mv3/
pnpm build:firefox   # Outputs unpacked Firefox MV3 build to .output/firefox-mv3/
```

## Load Unpacked (Local Install)

You can either download and unzip `gliide-extension-<version>-chrome.zip` / `gliide-extension-<version>-firefox.zip` from the [latest GitHub Release](https://github.com/bubb4rd/gliide/releases/latest), or build locally from source below.

### Chrome, Helium, Edge, Brave, Arc, Vivaldi

1. Build the extension:
   ```bash
   cd extension && pnpm build
   ```
2. Open `chrome://extensions` (works in Chrome, Helium, Brave, Vivaldi, Arc; `edge://extensions` in Edge).
3. Turn on **Developer mode** (top right).
4. Click **Load unpacked** and select `extension/.output/chrome-mv3`.
5. In the gliide desktop app, turn on **Settings → Sources → Browser extension**.

### Firefox (Windows & macOS)

1. Build the Firefox target:
   ```bash
   cd extension && pnpm build:firefox
   ```
2. Open `about:debugging#/runtime/this-firefox`.
3. Click **Load Temporary Add-on…** and select `extension/.output/firefox-mv3/manifest.json`.
4. Note: Firefox lets users revoke host permissions independently. If `http://127.0.0.1/*` is revoked, click **Allow local connection** in the extension popup or options page.

## Packaging for Stores (Chrome Web Store & Firefox AMO)

```bash
pnpm zip             # Creates .output/gliide-extension-<version>-chrome.zip
pnpm zip:firefox     # Creates .output/gliide-extension-<version>-firefox.zip AND *-sources.zip (for AMO review)
```

### Reproducible Build Steps for Firefox AMO Reviewers

```bash
cd extension
pnpm install --frozen-lockfile
pnpm build:firefox
```

The built Firefox MV3 directory is written to `extension/.output/firefox-mv3/`.
