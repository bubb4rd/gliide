// OS-specific presentation: modifier glyphs, file manager labels, device wording, and map links.
// `window.__EZ_PLATFORM__` is injected by `window.rs` before any script runs; browser dev falls back to `navigator`.

export type Platform = "macos" | "windows" | "other";

export interface PlatformProbe {
  ezPlatform?: string | null;
  platform?: string | null;
  userAgent?: string | null;
}

/** Detects the host OS from the Tauri init flag, falling back to `navigator`. */
export function detectPlatform(probe?: PlatformProbe): Platform {
  const ez =
    probe && "ezPlatform" in probe
      ? probe.ezPlatform
      : (globalThis as { __EZ_PLATFORM__?: unknown }).__EZ_PLATFORM__;
  if (ez === "macos") return "macos";
  if (ez === "windows") return "windows";
  if (typeof ez === "string" && ez.length > 0) return "other";

  const nav = typeof navigator !== "undefined" ? navigator : undefined;
  const raw = `${probe?.platform ?? nav?.platform ?? ""} ${probe?.userAgent ?? nav?.userAgent ?? ""}`;
  if (/Mac|iPhone|iPad|iPod/i.test(raw)) return "macos";
  if (/Win/i.test(raw)) return "windows";
  return "other";
}

export const platform: Platform = detectPlatform();
export const isMac: boolean = platform === "macos";
export const isWindows: boolean = platform === "windows";

/** Primary shortcut modifier prefix (`⌘` on macOS, `Ctrl+` elsewhere). */
export const modKey: string = isMac ? "⌘" : "Ctrl+";

/** True when the platform's primary shortcut modifier (⌘ on macOS, Ctrl elsewhere) is held. */
export function isModKey(e: { metaKey: boolean; ctrlKey: boolean }, mac: boolean = isMac): boolean {
  return mac ? e.metaKey : e.ctrlKey;
}

const KEY_LABELS: Record<string, string> = {
  enter: "⏎",
  return: "⏎",
  "⏎": "⏎",
  backspace: "⌫",
  "⌫": "⌫",
  escape: "Esc",
  esc: "Esc",
  tab: "Tab",
  space: "Space",
  " ": "Space",
  arrowup: "↑",
  arrowdown: "↓",
  arrowleft: "←",
  arrowright: "→",
};

const MAC_MODS = ["ctrl", "alt", "shift", "mod"] as const;
const OTHER_MODS = ["mod", "ctrl", "alt", "shift"] as const;

const MAC_GLYPH: Record<(typeof MAC_MODS)[number], string> = {
  ctrl: "⌃",
  alt: "⌥",
  shift: "⇧",
  mod: "⌘",
};

const OTHER_GLYPH: Record<(typeof OTHER_MODS)[number], string> = {
  mod: "Ctrl",
  ctrl: "Ctrl",
  alt: "Alt",
  shift: "Shift",
};

/**
 * Formats a `bindKeys`-style chord (`"mod+k"`, `"shift+mod+z"`, `"mod+Enter"`, `"mod+Backspace"`, `"shift+Enter"`)
 * for display on the current OS (`"⌘K"` / `"Ctrl+K"`, `"⇧⌘Z"` / `"Ctrl+Shift+Z"`, `"⌘⏎"` / `"Ctrl+⏎"`).
 */
export function fmtKbd(binding: string, mac: boolean = isMac): string {
  const parts = binding === "+" ? ["+"] : binding.split("+").map((p) => (p === "" ? "+" : p));
  const rawKey = parts.pop() ?? "";
  const mods = new Set(parts.map((p) => p.toLowerCase()));

  const lowerKey = rawKey.toLowerCase();
  if (parts.length === 0 && (lowerKey === "mod" || lowerKey === "shift" || lowerKey === "alt" || lowerKey === "ctrl")) {
    return mac
      ? MAC_GLYPH[lowerKey as (typeof MAC_MODS)[number]]
      : OTHER_GLYPH[lowerKey as (typeof OTHER_MODS)[number]];
  }

  const keyLabel =
    KEY_LABELS[lowerKey] ?? (rawKey.length === 1 && /^[a-z]$/.test(lowerKey) ? rawKey.toUpperCase() : rawKey);

  if (mac) {
    const prefix = MAC_MODS.filter((m) => mods.has(m))
      .map((m) => MAC_GLYPH[m])
      .join("");
    return `${prefix}${keyLabel}`;
  }

  const tokens: string[] = [];
  for (const m of OTHER_MODS) {
    if (!mods.has(m)) continue;
    // Avoid duplicating Ctrl if both mod and ctrl were specified off macOS.
    if (m === "ctrl" && mods.has("mod")) continue;
    tokens.push(OTHER_GLYPH[m]);
  }
  if (keyLabel) tokens.push(keyLabel);
  return tokens.join("+");
}

/** File manager name (`Finder` on macOS, `Explorer` on Windows, `file manager` elsewhere). */
export function fileManagerFor(p: Platform = platform): string {
  if (p === "macos") return "Finder";
  if (p === "windows") return "Explorer";
  return "file manager";
}

/** Action label for revealing a file (`Show in Finder` / `Show in Explorer` / `Show in file manager`). */
export function revealLabelFor(p: Platform = platform): string {
  return `Show in ${fileManagerFor(p)}`;
}

/** Tooltip / phrase for revealing a specific item (`Show <target> in Finder` / `Show <target> in Explorer`). */
export function revealTargetLabel(target: string, p: Platform = platform): string {
  return `Show ${target} in ${fileManagerFor(p)}`;
}

/** Lowercase device phrase (`this Mac` / `this PC` / `this device`). */
export function deviceLabelFor(p: Platform = platform): string {
  if (p === "macos") return "this Mac";
  if (p === "windows") return "this PC";
  return "this device";
}

/** Capitalized device phrase (`This Mac` / `This PC` / `This device`). */
export function deviceLabelCapFor(p: Platform = platform): string {
  if (p === "macos") return "This Mac";
  if (p === "windows") return "This PC";
  return "This device";
}

/** OS display name (`macOS` / `Windows` / `your system`). */
export function osLabelFor(p: Platform = platform): string {
  if (p === "macos") return "macOS";
  if (p === "windows") return "Windows";
  return "your system";
}

export const fileManagerLabel: string = fileManagerFor(platform);
export const revealLabel: string = revealLabelFor(platform);
export const deviceLabel: string = deviceLabelFor(platform);
export const deviceLabelCap: string = deviceLabelCapFor(platform);
export const osLabel: string = osLabelFor(platform);

/** External map link for a job's location (Apple Maps on macOS, OpenStreetMap elsewhere). */
export function mapUrl(lat: number, lon: number, label?: string, mac: boolean = isMac): string {
  if (mac) {
    const q = label ? `q=${encodeURIComponent(label)}&` : "";
    return `https://maps.apple.com/?${q}ll=${lat},${lon}`;
  }
  return `https://www.openstreetmap.org/?mlat=${lat}&mlon=${lon}#map=12/${lat}/${lon}`;
}
