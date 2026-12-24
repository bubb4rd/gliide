import type { BridgeHealthState, CapturePreview, ClipPayload } from "./types";

// Do not include hidden page content or stale metadata in an edited clip.
// An empty URL is valid for pasted jobs from restricted tabs.
export function plainTextClip(text: string, url: string): ClipPayload {
  return {
    url,
    selectedText: text,
    mainText: null,
    mainHtml: null,
    jsonLd: [],
    canonicalUrl: null,
    pageTitle: null,
    meta: null,
    logoUrl: null,
    focusWindow: true,
  };
}

export function connectionState(health: BridgeHealthState | null, rejected = false) {
  if (!health) return "checking";
  if (health.status === "permission-required") return "permission";
  if (health.status === "disconnected") {
    return health.reason === "protocol-mismatch" ? "update" : "offline";
  }
  if (rejected || (health.pairingRequired && !health.tokenConfigured)) return "pairing";
  return "connected";
}

export const connectionLabels = {
  checking: "Checking…",
  permission: "Access needed",
  update: "Update needed",
  offline: "Offline",
  pairing: "Pairing needed",
  connected: "Connected",
};

// The extractor may prepend the title and company. Skip only matching leading
// lines in the excerpt. The expanded view always shows the exact clipboard text.
export function excerpt({ copyText, title, company, sourceKind }: CapturePreview) {
  let body = copyText;
  if (sourceKind !== "selection") {
    for (const line of [title, company]) {
      if (line && body.startsWith(line + "\n")) body = body.slice(line.length).trimStart();
    }
  }
  return (body || copyText).slice(0, 512).replace(/\s+/g, " ");
}
