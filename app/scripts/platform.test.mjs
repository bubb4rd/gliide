import assert from "node:assert/strict";
import test from "node:test";
import {
  detectPlatform,
  deviceLabelCapFor,
  deviceLabelFor,
  fmtKbd,
  isModKey,
  mapUrl,
  osLabelFor,
  revealLabelFor,
  revealTargetLabel,
} from "../src/lib/platform.ts";

test("detectPlatform prefers __EZ_PLATFORM__ over navigator", () => {
  assert.equal(detectPlatform({ ezPlatform: "windows", platform: "MacIntel" }), "windows");
  assert.equal(detectPlatform({ ezPlatform: "macos", platform: "Win32" }), "macos");
  assert.equal(detectPlatform({ ezPlatform: "linux", platform: "MacIntel" }), "other");
});

test("detectPlatform falls back to navigator platform and userAgent", () => {
  assert.equal(detectPlatform({ ezPlatform: null, platform: "MacIntel" }), "macos");
  assert.equal(detectPlatform({ ezPlatform: null, platform: "Win32" }), "windows");
  assert.equal(
    detectPlatform({ ezPlatform: null, platform: "", userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)" }),
    "windows",
  );
  assert.equal(detectPlatform({ ezPlatform: null, platform: "Linux x86_64", userAgent: "Linux" }), "other");
});

test("fmtKbd formats chords for macOS and Windows", () => {
  assert.equal(fmtKbd("mod+k", true), "⌘K");
  assert.equal(fmtKbd("mod+k", false), "Ctrl+K");

  assert.equal(fmtKbd("mod+v", true), "⌘V");
  assert.equal(fmtKbd("mod+v", false), "Ctrl+V");

  assert.equal(fmtKbd("mod+z", true), "⌘Z");
  assert.equal(fmtKbd("mod+z", false), "Ctrl+Z");

  assert.equal(fmtKbd("shift+mod+z", true), "⇧⌘Z");
  assert.equal(fmtKbd("shift+mod+z", false), "Ctrl+Shift+Z");

  assert.equal(fmtKbd("mod+,", true), "⌘,");
  assert.equal(fmtKbd("mod+,", false), "Ctrl+,");

  assert.equal(fmtKbd("mod+.", true), "⌘.");
  assert.equal(fmtKbd("mod+.", false), "Ctrl+.");

  assert.equal(fmtKbd("mod+[", true), "⌘[");
  assert.equal(fmtKbd("mod+[", false), "Ctrl+[");

  assert.equal(fmtKbd("mod+Enter", true), "⌘⏎");
  assert.equal(fmtKbd("mod+Enter", false), "Ctrl+⏎");

  assert.equal(fmtKbd("mod+Backspace", true), "⌘⌫");
  assert.equal(fmtKbd("mod+Backspace", false), "Ctrl+⌫");

  assert.equal(fmtKbd("shift+Enter", true), "⇧⏎");
  assert.equal(fmtKbd("shift+Enter", false), "Shift+⏎");

  assert.equal(fmtKbd("mod", true), "⌘");
  assert.equal(fmtKbd("mod", false), "Ctrl");
});

test("isModKey checks metaKey on macOS and ctrlKey elsewhere", () => {
  assert.equal(isModKey({ metaKey: true, ctrlKey: false }, true), true);
  assert.equal(isModKey({ metaKey: false, ctrlKey: true }, true), false);
  assert.equal(isModKey({ metaKey: false, ctrlKey: true }, false), true);
  assert.equal(isModKey({ metaKey: true, ctrlKey: false }, false), false);
});

test("platform labels adapt cleanly across macOS, Windows, and other", () => {
  assert.equal(revealLabelFor("macos"), "Show in Finder");
  assert.equal(revealLabelFor("windows"), "Show in Explorer");
  assert.equal(revealLabelFor("other"), "Show in file manager");

  assert.equal(revealTargetLabel("resume.pdf", "macos"), "Show resume.pdf in Finder");
  assert.equal(revealTargetLabel("resume.pdf", "windows"), "Show resume.pdf in Explorer");

  assert.equal(deviceLabelFor("macos"), "this Mac");
  assert.equal(deviceLabelFor("windows"), "this PC");
  assert.equal(deviceLabelFor("other"), "this device");

  assert.equal(deviceLabelCapFor("macos"), "This Mac");
  assert.equal(deviceLabelCapFor("windows"), "This PC");
  assert.equal(deviceLabelCapFor("other"), "This device");

  assert.equal(osLabelFor("macos"), "macOS");
  assert.equal(osLabelFor("windows"), "Windows");
  assert.equal(osLabelFor("other"), "your system");
});

test("mapUrl uses Apple Maps on macOS and OpenStreetMap elsewhere", () => {
  assert.equal(
    mapUrl(33.0198, -96.6989, "Plano, TX", true),
    "https://maps.apple.com/?q=Plano%2C%20TX&ll=33.0198,-96.6989",
  );
  assert.equal(mapUrl(33.0198, -96.6989, undefined, true), "https://maps.apple.com/?ll=33.0198,-96.6989");
  assert.equal(
    mapUrl(33.0198, -96.6989, "Plano, TX", false),
    "https://www.openstreetmap.org/?mlat=33.0198&mlon=-96.6989#map=12/33.0198/-96.6989",
  );
});
