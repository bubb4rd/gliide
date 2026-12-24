import { describe, expect, it } from "vitest";
import { connectionState, excerpt, plainTextClip } from "../lib/preview";
import type { BridgeHealthState, CapturePreview } from "../lib/types";

const preview: CapturePreview = {
  title: "Product Designer",
  company: "Acme",
  hostname: "jobs.example.org",
  sourceKind: "json-ld",
  copyText: "Product Designer\nAcme\n\nOwn the product.\nWork with customers.",
  charCount: 58,
};

describe("popup excerpt", () => {
  it("skips repeated headings without changing what gets copied", () => {
    const original = preview.copyText;
    expect(excerpt(preview)).toBe("Own the product. Work with customers.");
    expect(preview.copyText).toBe(original);
  });

  it("preserves the start of a selection even when it includes the role and company", () => {
    expect(excerpt({ ...preview, sourceKind: "selection" })).toMatch(/^Product Designer Acme Own/);
  });

  it("keeps a heading that is part of a sentence", () => {
    expect(excerpt({ ...preview, copyText: "Acme is hiring." })).toBe("Acme is hiring.");
  });

  it("skips a company heading on a page with no title", () => {
    expect(excerpt({ ...preview, title: null, copyText: "Acme\n\nAbout us" })).toBe("About us");
  });
});

describe("popup connection", () => {
  const connected: BridgeHealthState = {
    status: "connected", version: "1", port: 47821, protocol: 1,
    pairingRequired: false, tokenConfigured: false,
  };

  it("keeps the pending state separate from offline and permission recovery", () => {
    expect(connectionState(null)).toBe("checking");
    expect(connectionState({ status: "disconnected", reason: "not-running", checkedPorts: [] })).toBe("offline");
    expect(connectionState({ status: "disconnected", reason: "protocol-mismatch", checkedPorts: [] })).toBe("update");
    expect(connectionState({ status: "permission-required" })).toBe("permission");
  });

  it("offers direct send only when the app is reachable and pairing allows it", () => {
    expect(connectionState(connected)).toBe("connected");
    const paired = { ...connected, pairingRequired: true, tokenConfigured: true };
    expect(connectionState(paired)).toBe("connected");
    expect(connectionState({ ...paired, tokenConfigured: false })).toBe("pairing");
    expect(connectionState(paired, true)).toBe("pairing");
  });
});

describe("manual job clips", () => {
  it("sends only the edited text and source link as posting content", () => {
    const url = "https://example.org/job";
    const payload = plainTextClip(preview.copyText, url);
    expect(payload).toMatchObject({
      url, selectedText: preview.copyText, jsonLd: [], mainHtml: null, mainText: null,
      meta: null, pageTitle: null, canonicalUrl: null, logoUrl: null,
    });
  });

  it("accepts pasted text without attaching a restricted tab URL", () => {
    expect(plainTextClip(preview.copyText, "")).toMatchObject({ url: "", selectedText: preview.copyText });
  });
});
