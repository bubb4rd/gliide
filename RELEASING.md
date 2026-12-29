# Releasing (maintainers)

Official releases ship macOS (Developer ID signed, notarized, and updater-signed) and Windows (`x86_64` NSIS installer,
updater-signed), sharing a single multi-platform `latest.json` on GitHub Releases. Contributors never need any signing
credentials; a local `pnpm tauri build` from `app/` is unsigned, which is fine on the machine that built it.

## 1. Bump version and tag

Bump the version in `app/package.json`, `app/src-tauri/Cargo.toml`, and `app/src-tauri/tauri.conf.json` (both release
scripts refuse to run while they differ); commit, tag `vX.Y.Z`, and push both.

## 2. Build and publish macOS

Run `pnpm release:mac` from `app/`, with `RELEASE_NOTES` set to show beside the update in Settings → About. It needs:

- A Developer ID Application certificate in the login keychain (`APPLE_SIGNING_IDENTITY` if more than one).
- A `notarytool` keychain profile (`APPLE_NOTARY_PROFILE`, defaults to `notary`) or an App Store Connect API key
  (`APPLE_API_ISSUER` + `APPLE_API_KEY`).
- The update key (`~/.tauri/gliide-updater.key` and its password); `app/scripts/release-macos.sh` lists everything it
  reads.

It writes the `.dmg`, `gliide.app.tar.gz` (with its `.sig`), and `latest.json` (assembled via
`app/scripts/merge-latest-json.mjs`; set `EXISTING_LATEST_JSON` to preserve an existing platform entry when rebuilding).

Create the GitHub release `vX.Y.Z`, marked latest (the script prints the `gh release create` line), attaching the
`.dmg`, `gliide.app.tar.gz`, and `latest.json`. Installed copies read `releases/latest/download/latest.json`, so a
release without it updates no one. The release's notes are also what the first launch on the new version shows
(What's new); attach its picture as `whats-new.webp` (or `.png`, `.jpg`): 640×336, nothing that matters in its lower
40%, which fades into the card. Without one, the card shows the app icon.

## 3. Attach Windows and merge `latest.json`

Publishing a GitHub Release automatically triggers `.github/workflows/release-windows.yml`, which builds the Windows
`x86_64` NSIS installer and uploads the `gliide-windows-x86_64-vX.Y.Z` workflow artifact:

- **Automatic (recommended, when updater secrets are set):** When `TAURI_SIGNING_PRIVATE_KEY` (and
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, if the key has a passphrase) are configured in GitHub Actions secrets, the
  workflow signs the updater artifact, downloads the existing `latest.json` from `vX.Y.Z`, merges `windows-x86_64` into
  it via `app/scripts/merge-latest-json.mjs` (preserving `darwin-aarch64` / `darwin-x86_64`), and uploads
  `*-setup.exe`, `*-setup.exe.sig`, `checksums-windows.txt`, and the merged `latest.json`. To re-run or attach Windows
  assets to an existing release manually, run **Actions → Release Windows → Run workflow** with `version: X.Y.Z` and
  `publish: true` (leave `publish: false` for an artifact-only test build).
- **Manual local sign & merge (when updater secrets are not set in CI):** Without `TAURI_SIGNING_PRIVATE_KEY`, the
  release run still uploads an unsigned `gliide-windows-x86_64-vX.Y.Z` artifact and skips publishing with a warning.
  Download the artifact, sign the installer with `~/.tauri/gliide-updater.key`, merge it into the macOS `latest.json`,
  and upload:

  ```sh
  pnpm --dir app tauri signer sign \
    -f ~/.tauri/gliide-updater.key \
    --app-version X.Y.Z \
    path/to/dist-windows/gliide_X.Y.Z_x64-setup.exe

  node app/scripts/merge-latest-json.mjs \
    --base path/to/macos/latest.json \
    --version X.Y.Z \
    --platform windows-x86_64 \
    --url https://github.com/bubb4rd/gliide/releases/download/vX.Y.Z/gliide_X.Y.Z_x64-setup.exe \
    --sig-file path/to/dist-windows/gliide_X.Y.Z_x64-setup.exe.sig \
    --out latest.json

  gh release upload vX.Y.Z \
    path/to/dist-windows/gliide_X.Y.Z_x64-setup.exe \
    path/to/dist-windows/gliide_X.Y.Z_x64-setup.exe.sig \
    path/to/dist-windows/checksums-windows.txt \
    latest.json \
    --clobber
  ```

## 4. Browser extension bundles

Publishing a GitHub Release automatically triggers `.github/workflows/release-extension.yml`, which type-checks and
tests `extension/`, packages the Chrome/Helium bundle (`gliide-extension-<version>-chrome.zip`), Firefox bundle
(`gliide-extension-<version>-firefox.zip`), AMO source archive (`gliide-extension-<version>-sources.zip`), and
`checksums-extension.txt`, and uploads them to the release. To attach them to an existing release manually, run
**Actions → Release Extension → Run workflow** with `tag: vX.Y.Z` and `publish: true`.

## GitHub Actions secrets (`bubb4rd/gliide`)

| Secret | Required for | Notes |
|---|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | Windows updater signing (`.exe.sig` + `latest.json`) | Contents of `~/.tauri/gliide-updater.key` (same minisign key as macOS). Without it, `release-windows.yml` still builds an unsigned artifact for testing, and blocks `publish: true`. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Windows updater signing | Password for `TAURI_SIGNING_PRIVATE_KEY` (leave empty if the key has no passphrase). |
| `WINDOWS_CERTIFICATE` *(optional)* | Windows Authenticode code signing (SmartScreen) | Base64-encoded PFX or Azure Trusted Signing setup once configured; gracefully skipped while unset. |
| `WINDOWS_CERTIFICATE_PASSWORD` *(optional)* | Windows Authenticode code signing | Password for `WINDOWS_CERTIFICATE`. |

## The update key

Made once with `pnpm tauri signer generate -w ~/.tauri/gliide-updater.key`; its public half is
`plugins.updater.pubkey` in `app/src-tauri/tauri.conf.json`. Both macOS (`release-macos.sh`) and Windows
(`release-windows.yml`) sign updater artifacts with this same key. Keep it with its password somewhere safe: without it,
installed copies can never take another update; anyone holding both can ship one to them.
