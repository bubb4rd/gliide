#!/usr/bin/env node
// Merges one or more platform manifests / platform entries into a single valid Tauri v2 `latest.json`.
// Preserves existing platforms (e.g. `darwin-aarch64`, `darwin-x86_64`) when adding `windows-x86_64` or vice versa.
// Zero external dependencies.
//
// Usage:
//   node app/scripts/merge-latest-json.mjs \
//     [--base <existing-latest.json>] [--allow-missing-base] \
//     [--input <manifest.json>]... \
//     [--platform <target> --url <https-url> (--sig <text> | --sig-file <path>)]... \
//     [--version <X.Y.Z>] \
//     [--notes <text> | --notes-file <path>] \
//     [--pub-date <iso8601>] \
//     --out <latest.json>

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SEMVER_RE = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;
const TARGET_RE = /^[a-z0-9]+-[a-z0-9_]+(?:-[a-z0-9_]+)?$/;

/**
 * Validates a Tauri v2 updater manifest (`latest.json`) and returns a normalized copy with sorted platform keys.
 */
export function validateManifest(manifest) {
  if (!manifest || typeof manifest !== "object" || Array.isArray(manifest)) {
    throw new Error("manifest must be a JSON object");
  }
  const version = typeof manifest.version === "string" ? manifest.version.trim() : "";
  if (!SEMVER_RE.test(version)) {
    throw new Error(`invalid manifest version "${manifest.version}" (expected semver without leading "v")`);
  }
  const notes = manifest.notes === undefined || manifest.notes === null ? "" : manifest.notes;
  if (typeof notes !== "string") {
    throw new Error("manifest notes must be a string");
  }
  const pubDate = typeof manifest.pub_date === "string" ? manifest.pub_date.trim() : "";
  if (!pubDate || Number.isNaN(Date.parse(pubDate))) {
    throw new Error(`invalid manifest pub_date "${manifest.pub_date}" (expected ISO-8601 timestamp)`);
  }
  if (!manifest.platforms || typeof manifest.platforms !== "object" || Array.isArray(manifest.platforms)) {
    throw new Error("manifest platforms must be an object");
  }

  const keys = Object.keys(manifest.platforms).sort();
  if (keys.length === 0) {
    throw new Error("manifest must contain at least one platform entry");
  }

  const platforms = {};
  for (const key of keys) {
    if (!TARGET_RE.test(key)) {
      throw new Error(`invalid Tauri platform target "${key}"`);
    }
    const entry = manifest.platforms[key];
    if (!entry || typeof entry !== "object" || Array.isArray(entry)) {
      throw new Error(`platform "${key}" must be an object with url and signature`);
    }
    const url = typeof entry.url === "string" ? entry.url.trim() : "";
    let parsed;
    try {
      parsed = new URL(url);
    } catch {
      throw new Error(`platform "${key}" has invalid url "${entry.url}"`);
    }
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
      throw new Error(`platform "${key}" url must use http(s): "${url}"`);
    }
    const signature = typeof entry.signature === "string" ? entry.signature.trim() : "";
    if (!signature) {
      throw new Error(`platform "${key}" is missing a non-empty signature`);
    }
    platforms[key] = { signature, url };
  }

  return {
    version,
    notes,
    pub_date: pubDate,
    platforms,
  };
}

/**
 * Combines an optional `base` manifest, any number of `inputs` manifests, and direct `entries` into one valid
 * Tauri v2 `latest.json`. Refuses to merge manifests with mismatched versions so older release URLs cannot leak.
 */
export function mergeLatestJson({ base = null, inputs = [], entries = [], version = "", notes, pubDate } = {}) {
  const sources = [];
  if (base) sources.push(base);
  for (const input of inputs) {
    if (input) sources.push(input);
  }

  let resolvedVersion = typeof version === "string" ? version.trim().replace(/^v(?=\d)/, "") : "";
  for (const src of sources) {
    if (src.version) {
      const srcVer = String(src.version).trim().replace(/^v(?=\d)/, "");
      if (!resolvedVersion) {
        resolvedVersion = srcVer;
      } else if (srcVer !== resolvedVersion) {
        throw new Error(
          `version mismatch: cannot merge manifest for "${srcVer}" into release "${resolvedVersion}"`,
        );
      }
    }
  }
  if (!resolvedVersion) {
    throw new Error("no version provided (pass --version or include a manifest with version)");
  }

  let resolvedNotes = typeof notes === "string" ? notes : undefined;
  if (resolvedNotes === undefined) {
    for (const src of [...sources].reverse()) {
      if (typeof src.notes === "string" && src.notes.length > 0) {
        resolvedNotes = src.notes;
        break;
      }
    }
  }
  if (resolvedNotes === undefined) resolvedNotes = "";

  let resolvedPubDate = typeof pubDate === "string" && pubDate.trim() ? pubDate.trim() : "";
  if (!resolvedPubDate) {
    resolvedPubDate = new Date().toISOString();
  }

  const platforms = {};
  for (const src of sources) {
    if (!src.platforms || typeof src.platforms !== "object") continue;
    for (const [target, info] of Object.entries(src.platforms)) {
      platforms[target] = {
        signature: typeof info?.signature === "string" ? info.signature.trim() : info?.signature,
        url: typeof info?.url === "string" ? info.url.trim() : info?.url,
      };
    }
  }
  for (const entry of entries) {
    if (!entry.platform) throw new Error("platform entry is missing platform target name");
    platforms[entry.platform.trim()] = {
      signature: typeof entry.signature === "string" ? entry.signature.trim() : "",
      url: typeof entry.url === "string" ? entry.url.trim() : "",
    };
  }

  return validateManifest({
    version: resolvedVersion,
    notes: resolvedNotes,
    pub_date: resolvedPubDate,
    platforms,
  });
}

function readJsonFile(path) {
  const raw = readFileSync(path, "utf8");
  try {
    return JSON.parse(raw);
  } catch (e) {
    throw new Error(`failed to parse JSON at ${path}: ${e.message}`);
  }
}

export function parseArgs(argv) {
  const opts = {
    basePath: null,
    allowMissingBase: false,
    inputPaths: [],
    entries: [],
    version: "",
    notes: undefined,
    notesFile: null,
    pubDate: "",
    outPath: null,
  };

  let pending = null;
  const flushPending = () => {
    if (!pending) return;
    opts.entries.push(pending);
    pending = null;
  };

  const next = (i, flag) => {
    if (i + 1 >= argv.length) throw new Error(`missing value for ${flag}`);
    return argv[i + 1];
  };

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    switch (arg) {
      case "--base":
        opts.basePath = next(i++, arg);
        break;
      case "--allow-missing-base":
        opts.allowMissingBase = true;
        break;
      case "--input":
        opts.inputPaths.push(next(i++, arg));
        break;
      case "--platform":
        flushPending();
        pending = { platform: next(i++, arg), url: "", signature: "", sigFile: null };
        break;
      case "--url":
        if (!pending) throw new Error("--url must follow --platform");
        pending.url = next(i++, arg);
        break;
      case "--sig":
        if (!pending) throw new Error("--sig must follow --platform");
        pending.signature = next(i++, arg);
        break;
      case "--sig-file":
        if (!pending) throw new Error("--sig-file must follow --platform");
        pending.sigFile = next(i++, arg);
        break;
      case "--version":
        opts.version = next(i++, arg);
        break;
      case "--notes":
        opts.notes = next(i++, arg);
        break;
      case "--notes-file":
        opts.notesFile = next(i++, arg);
        break;
      case "--pub-date":
        opts.pubDate = next(i++, arg);
        break;
      case "--out":
        opts.outPath = next(i++, arg);
        break;
      default:
        throw new Error(`unknown argument: ${arg}`);
    }
  }
  flushPending();
  return opts;
}

export function runCli(argv) {
  const opts = parseArgs(argv);

  let base = null;
  if (opts.basePath) {
    if (existsSync(opts.basePath)) {
      base = readJsonFile(opts.basePath);
    } else if (!opts.allowMissingBase) {
      throw new Error(`base manifest not found: ${opts.basePath}`);
    }
  }

  const inputs = opts.inputPaths.map((p) => readJsonFile(p));
  const entries = opts.entries.map((e) => ({
    platform: e.platform,
    url: e.url,
    signature: e.sigFile ? readFileSync(e.sigFile, "utf8").trim() : e.signature,
  }));

  const notes = opts.notesFile ? readFileSync(opts.notesFile, "utf8") : opts.notes;
  const merged = mergeLatestJson({
    base,
    inputs,
    entries,
    version: opts.version,
    notes,
    pubDate: opts.pubDate,
  });

  const json = JSON.stringify(merged, null, 2) + "\n";
  if (opts.outPath) {
    const out = resolve(opts.outPath);
    mkdirSync(dirname(out), { recursive: true });
    writeFileSync(out, json, "utf8");
  } else {
    process.stdout.write(json);
  }
  return merged;
}

const isMain = process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  try {
    runCli(process.argv.slice(2));
  } catch (err) {
    console.error(`merge-latest-json: ${err.message}`);
    process.exit(1);
  }
}
