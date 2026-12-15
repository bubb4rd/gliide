import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { mergeLatestJson, runCli, validateManifest } from "./merge-latest-json.mjs";

const MAC_URL = "https://github.com/bubb4rd/gliide/releases/download/v0.14.0/gliide.app.tar.gz";
const WIN_URL = "https://github.com/bubb4rd/gliide/releases/download/v0.14.0/gliide_0.14.0_x64-setup.exe";

test("merges macOS and Windows NSIS entries into one valid Tauri v2 latest.json", () => {
  const macBase = {
    version: "0.14.0",
    notes: "Windows support and polish.",
    pub_date: "2026-12-14T20:00:00.000Z",
    platforms: {
      "darwin-aarch64": { signature: "MAC_SIG_ARM64", url: MAC_URL },
      "darwin-x86_64": { signature: "MAC_SIG_X64", url: MAC_URL },
    },
  };

  const merged = mergeLatestJson({
    base: macBase,
    entries: [
      {
        platform: "windows-x86_64",
        url: WIN_URL,
        signature: "  WIN_SIG_NSIS\n",
      },
    ],
    pubDate: "2026-12-14T22:00:00.000Z",
  });

  assert.deepEqual(Object.keys(merged.platforms), ["darwin-aarch64", "darwin-x86_64", "windows-x86_64"]);
  assert.equal(merged.version, "0.14.0");
  assert.equal(merged.notes, "Windows support and polish.");
  assert.equal(merged.pub_date, "2026-12-14T22:00:00.000Z");
  assert.deepEqual(merged.platforms["darwin-aarch64"], { signature: "MAC_SIG_ARM64", url: MAC_URL });
  assert.deepEqual(merged.platforms["windows-x86_64"], { signature: "WIN_SIG_NSIS", url: WIN_URL });
});

test("rejects merging manifests with mismatched versions", () => {
  assert.throws(
    () =>
      mergeLatestJson({
        base: {
          version: "0.13.0",
          notes: "",
          pub_date: "2026-11-01T00:00:00.000Z",
          platforms: { "darwin-aarch64": { signature: "OLD", url: MAC_URL } },
        },
        version: "0.14.0",
        entries: [{ platform: "windows-x86_64", url: WIN_URL, signature: "NEW" }],
      }),
    /version mismatch/,
  );
});

test("validateManifest enforces required Tauri v2 fields", () => {
  assert.throws(
    () =>
      validateManifest({
        version: "v0.14.0",
        notes: "",
        pub_date: "2026-12-14T22:00:00.000Z",
        platforms: { "windows-x86_64": { signature: "SIG", url: WIN_URL } },
      }),
    /invalid manifest version/,
  );

  assert.throws(
    () =>
      validateManifest({
        version: "0.14.0",
        notes: "",
        pub_date: "2026-12-14T22:00:00.000Z",
        platforms: { "windows-x86_64": { signature: "   ", url: WIN_URL } },
      }),
    /missing a non-empty signature/,
  );

  assert.throws(
    () =>
      validateManifest({
        version: "0.14.0",
        notes: "",
        pub_date: "2026-12-14T22:00:00.000Z",
        platforms: { "windows-x86_64": { signature: "SIG", url: "ftp://example.com/setup.exe" } },
      }),
    /must use http\(s\)/,
  );
});

test("CLI merges --base and --input / --sig-file into --out without clobbering existing platforms", () => {
  const dir = mkdtempSync(join(tmpdir(), "gliide-latest-"));
  try {
    const basePath = join(dir, "mac-latest.json");
    const winSigPath = join(dir, "gliide_0.14.0_x64-setup.exe.sig");
    const winMetaPath = join(dir, "windows-x86_64.json");
    const outPath = join(dir, "latest.json");

    writeFileSync(
      basePath,
      JSON.stringify({
        version: "0.14.0",
        notes: "Release highlights",
        pub_date: "2026-12-14T21:00:00.000Z",
        platforms: {
          "darwin-aarch64": { signature: "MAC_SIG", url: MAC_URL },
        },
      }),
    );
    writeFileSync(winSigPath, "WIN_SIG_FROM_FILE\n");

    // Step 1: produce platform metadata manifest (as Windows CI does).
    runCli([
      "--version",
      "0.14.0",
      "--platform",
      "windows-x86_64",
      "--url",
      WIN_URL,
      "--sig-file",
      winSigPath,
      "--pub-date",
      "2026-12-14T21:30:00.000Z",
      "--out",
      winMetaPath,
    ]);

    // Step 2: merge macOS base + Windows metadata into final latest.json.
    runCli([
      "--base",
      basePath,
      "--input",
      winMetaPath,
      "--version",
      "0.14.0",
      "--pub-date",
      "2026-12-14T22:00:00.000Z",
      "--out",
      outPath,
    ]);

    const parsed = JSON.parse(readFileSync(outPath, "utf8"));
    assert.deepEqual(parsed, {
      version: "0.14.0",
      notes: "Release highlights",
      pub_date: "2026-12-14T22:00:00.000Z",
      platforms: {
        "darwin-aarch64": { signature: "MAC_SIG", url: MAC_URL },
        "windows-x86_64": { signature: "WIN_SIG_FROM_FILE", url: WIN_URL },
      },
    });

    // Step 3: --allow-missing-base succeeds when no prior release manifest exists yet.
    const freshOut = join(dir, "fresh.json");
    runCli([
      "--base",
      join(dir, "does-not-exist.json"),
      "--allow-missing-base",
      "--input",
      winMetaPath,
      "--out",
      freshOut,
    ]);
    const fresh = JSON.parse(readFileSync(freshOut, "utf8"));
    assert.deepEqual(Object.keys(fresh.platforms), ["windows-x86_64"]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
