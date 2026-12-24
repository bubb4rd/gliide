import { describe, expect, it, vi } from "vitest";
import {
  buildClipHeaders,
  buildPortOrder,
  checkHealth,
  getCachedPort,
  loadSettings,
  saveSettings,
  sendClip,
  sendProfileClip,
  setCachedPort,
  type BridgeDeps,
  type StorageAreaLike,
} from "../lib/bridge";
import {
  DEFAULT_PORTS,
  EXT_HEADER_NAME,
  EXT_HEADER_VALUE,
  TOKEN_HEADER_NAME,
  type ClipPayload,
  type ProfileClipPayload,
} from "../lib/types";

function createMemoryStorage(): StorageAreaLike & { store: Map<string, unknown> } {
  const store = new Map<string, unknown>();
  return {
    store,
    async get(keys) {
      const list = Array.isArray(keys) ? keys : [keys];
      const out: Record<string, unknown> = {};
      for (const key of list) {
        if (store.has(key)) out[key] = store.get(key);
      }
      return out;
    },
    async set(items) {
      for (const [k, v] of Object.entries(items)) {
        store.set(k, v);
      }
    },
    async remove(keys) {
      const list = Array.isArray(keys) ? keys : [keys];
      for (const key of list) store.delete(key);
    },
  };
}

function samplePayload(): ClipPayload {
  return {
    url: "https://www.indeed.com/viewjob?jk=abc123",
    canonicalUrl: "https://www.indeed.com/viewjob?jk=abc123",
    pageTitle: "Software Engineer - Acme Corp | Indeed.com",
    selectedText: null,
    jsonLd: [],
    mainHtml: "<div>Software Engineer</div>",
    mainText: "Software Engineer\nAcme Corp\nBuild great software.",
    meta: {
      ogTitle: "Software Engineer - Acme Corp",
      ogSiteName: "Acme Corp",
      ogUrl: null,
    },
    logoUrl: "https://acme.example/logo.png",
    focusWindow: true,
  };
}

describe("buildPortOrder & buildClipHeaders", () => {
  it("prioritizes cached default port without duplicates", () => {
    expect(buildPortOrder(null, null)).toEqual([...DEFAULT_PORTS]);
    expect(buildPortOrder(null, 47823)).toEqual([
      47823, 47821, 47822, 47824, 47825,
    ]);
    // Ignores out-of-range cached port when not custom.
    expect(buildPortOrder(null, 9999)).toEqual([...DEFAULT_PORTS]);
  });

  it("uses custom port exclusively when configured", () => {
    expect(buildPortOrder(49000, 47822)).toEqual([49000]);
  });

  it("builds exact required clip headers and optional pairing token", () => {
    expect(buildClipHeaders("")).toEqual({
      "Content-Type": "application/json",
      [EXT_HEADER_NAME]: EXT_HEADER_VALUE,
    });
    expect(buildClipHeaders("   ")).toEqual({
      "Content-Type": "application/json",
      [EXT_HEADER_NAME]: EXT_HEADER_VALUE,
    });
    expect(buildClipHeaders("  secret-token-123  ")).toEqual({
      "Content-Type": "application/json",
      [EXT_HEADER_NAME]: EXT_HEADER_VALUE,
      [TOKEN_HEADER_NAME]: "secret-token-123",
    });
  });
});

describe("checkHealth", () => {
  it("discovers gliide across ports 47821-47825 and caches the working port", async () => {
    const localStorage = createMemoryStorage();
    const sessionStorage = createMemoryStorage();
    const calledUrls: string[] = [];

    const fetchImpl: typeof fetch = vi.fn(async (input) => {
      const url = String(input);
      calledUrls.push(url);
      if (url === "http://127.0.0.1:47823/v1/health") {
        return new Response(
          JSON.stringify({
            app: "gliide",
            version: "0.14.0",
            protocol: 1,
            pairingRequired: false,
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }
      throw new Error("ECONNREFUSED");
    });

    const deps: BridgeDeps = {
      fetchImpl,
      localStorage,
      sessionStorage,
      permissions: {
        contains: async () => true,
        request: async () => true,
      },
    };

    const first = await checkHealth({ deps });
    expect(first).toEqual({
      status: "connected",
      port: 47823,
      version: "0.14.0",
      protocol: 1,
      pairingRequired: false,
      tokenConfigured: false,
    });
    expect(calledUrls).toEqual([
      "http://127.0.0.1:47821/v1/health",
      "http://127.0.0.1:47822/v1/health",
      "http://127.0.0.1:47823/v1/health",
    ]);

    // Subsequent health check hits cached port 47823 first.
    calledUrls.length = 0;
    const second = await checkHealth({ deps });
    expect(second.status).toBe("connected");
    expect(calledUrls).toEqual(["http://127.0.0.1:47823/v1/health"]);
  });

  it("falls back to storage.local when storage.session is unavailable", async () => {
    const localStorage = createMemoryStorage();
    const deps: BridgeDeps = { localStorage, sessionStorage: null };
    await setCachedPort(47824, deps);
    expect(await getCachedPort(deps)).toBe(47824);
  });

  it("returns permission-required when Firefox revoked 127.0.0.1 host permission", async () => {
    const fetchImpl = vi.fn();
    const state = await checkHealth({
      deps: {
        fetchImpl,
        localStorage: createMemoryStorage(),
        sessionStorage: createMemoryStorage(),
        permissions: {
          contains: async () => false,
          request: async () => false,
        },
      },
    });
    expect(state).toEqual({ status: "permission-required" });
    expect(fetchImpl).not.toHaveBeenCalled();
  });

  it("aborts ports that exceed timeout", async () => {
    const fetchImpl: typeof fetch = vi.fn(
      (_input, init) =>
        new Promise<Response>((_resolve, reject) => {
          init?.signal?.addEventListener("abort", () => {
            reject(new DOMException("Aborted", "AbortError"));
          });
        }),
    );

    const state = await checkHealth({
      timeoutMs: 25,
      overrideSettings: { customPort: 47821 },
      deps: {
        fetchImpl,
        localStorage: createMemoryStorage(),
        sessionStorage: createMemoryStorage(),
        permissions: null,
      },
    });
    expect(state).toEqual({
      status: "disconnected",
      reason: "not-running",
      checkedPorts: [47821],
    });
  });
});

describe("sendClip", () => {
  it("posts ClipPayload with exact headers and handles 200 OK", async () => {
    const localStorage = createMemoryStorage();
    const sessionStorage = createMemoryStorage();
    const deps: BridgeDeps = {
      localStorage,
      sessionStorage,
      permissions: { contains: async () => true, request: async () => true },
    };

    await saveSettings({ pairingToken: "tok-xyz", customPort: null }, deps);
    expect(await loadSettings(deps)).toEqual({
      pairingToken: "tok-xyz",
      customPort: null,
    });
    await setCachedPort(47821, deps);

    let capturedHeaders: Record<string, string> | undefined;
    let capturedBody: ClipPayload | undefined;

    deps.fetchImpl = vi.fn(async (input, init) => {
      expect(String(input)).toBe("http://127.0.0.1:47821/v1/clip");
      expect(init?.method).toBe("POST");
      capturedHeaders = init?.headers as Record<string, string>;
      capturedBody = JSON.parse(String(init?.body)) as ClipPayload;
      return new Response(
        JSON.stringify({
          ok: true,
          jobId: "job-42",
          title: "Software Engineer",
          company: "Acme Corp",
          method: "browser",
          duplicate: false,
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      );
    });

    const payload = samplePayload();
    const res = await sendClip(payload, { deps });
    expect(res).toEqual({
      ok: true,
      jobId: "job-42",
      title: "Software Engineer",
      company: "Acme Corp",
      method: "browser",
      duplicate: false,
    });
    expect(capturedHeaders).toEqual({
      "Content-Type": "application/json",
      "X-Gliide-Ext": "1",
      "X-Gliide-Token": "tok-xyz",
    });
    expect(capturedBody).toEqual(payload);
  });

  it("rediscovers port once if cached port stops responding", async () => {
    const localStorage = createMemoryStorage();
    const sessionStorage = createMemoryStorage();
    const deps: BridgeDeps = {
      localStorage,
      sessionStorage,
      permissions: null,
    };
    await setCachedPort(47821, deps);

    deps.fetchImpl = vi.fn(async (input) => {
      const url = String(input);
      if (url === "http://127.0.0.1:47822/v1/health") {
        return new Response(
          JSON.stringify({
            app: "gliide",
            version: "0.14.0",
            protocol: 1,
            pairingRequired: false,
          }),
          { status: 200 },
        );
      }
      if (url === "http://127.0.0.1:47822/v1/clip") {
        return new Response(
          JSON.stringify({
            ok: true,
            jobId: "job-99",
            title: "Software Engineer",
            company: "Acme Corp",
            method: "browser",
            duplicate: true,
          }),
          { status: 200 },
        );
      }
      throw new Error("ECONNREFUSED");
    });

    const res = await sendClip(samplePayload(), { deps });
    expect(res).toEqual({
      ok: true,
      jobId: "job-99",
      title: "Software Engineer",
      company: "Acme Corp",
      method: "browser",
      duplicate: true,
    });
    expect(await getCachedPort(deps)).toBe(47822);
  });

  it("surfaces 403 pairing rejection with auth-required code", async () => {
    const localStorage = createMemoryStorage();
    const sessionStorage = createMemoryStorage();
    const deps: BridgeDeps = {
      localStorage,
      sessionStorage,
      permissions: null,
      fetchImpl: vi.fn(async () => {
        return new Response(
          JSON.stringify({ ok: false, error: "Invalid pairing token." }),
          { status: 403, headers: { "Content-Type": "application/json" } },
        );
      }),
    };
    await setCachedPort(47821, deps);

    const res = await sendClip(samplePayload(), { deps });
    expect(res).toEqual({
      ok: false,
      error: "Invalid pairing token.",
      status: 403,
      code: "auth-required",
    });
  });

  it("surfaces 400 / 413 / 429 / 503 error payloads faithfully", async () => {
    const localStorage = createMemoryStorage();
    const sessionStorage = createMemoryStorage();
    const deps: BridgeDeps = {
      localStorage,
      sessionStorage,
      permissions: null,
    };
    await setCachedPort(47821, deps);

    for (const [status, error] of [
      [400, "Not enough job text found."],
      [413, "Payload exceeds 2 MiB."],
      [429, "Rate limit exceeded."],
      [503, "Database unavailable."],
    ] as const) {
      deps.fetchImpl = vi.fn(async () => {
        return new Response(JSON.stringify({ ok: false, error }), { status });
      });
      const res = await sendClip(samplePayload(), { deps });
      expect(res).toEqual({
        ok: false,
        error,
        status,
        code: "server-error",
      });
    }
  });
});

describe("sendProfileClip", () => {
  it("posts profile payload to /v1/clip/profile with required headers", async () => {
    const localStorage = createMemoryStorage();
    const sessionStorage = createMemoryStorage();
    let seenUrl = "";
    let seenHeaders: Record<string, string> = {};
    const deps: BridgeDeps = {
      localStorage,
      sessionStorage,
      permissions: null,
      fetchImpl: vi.fn(async (input, init) => {
        seenUrl = String(input);
        seenHeaders = (init?.headers ?? {}) as Record<string, string>;
        return new Response(
          JSON.stringify({
            ok: true,
            profileId: "prof-1",
            label: "LinkedIn · Jane Doe",
            platform: "linkedin",
            sectionKey: "details/skills",
            pageCount: 2,
            updated: true,
            truncations: [],
          }),
          { status: 200, headers: { "Content-Type": "application/json" } },
        );
      }),
    };
    await setCachedPort(47822, deps);

    const payload: ProfileClipPayload = {
      url: "https://www.linkedin.com/in/jane-doe/details/skills/",
      canonicalUrl: null,
      pageTitle: "Skills | Jane Doe | LinkedIn",
      platform: "linkedin",
      sectionKey: "details/skills",
      profileName: "Jane Doe",
      selectedText: null,
      text: "Rust\nTypeScript\nCompTIA Security+\nPostgreSQL\nDocker",
      truncations: [],
      focusWindow: true,
    };

    const res = await sendProfileClip(payload, { deps });
    expect(seenUrl).toBe("http://127.0.0.1:47822/v1/clip/profile");
    expect(seenHeaders[EXT_HEADER_NAME]).toBe(EXT_HEADER_VALUE);
    expect(res).toEqual({
      ok: true,
      profileId: "prof-1",
      label: "LinkedIn · Jane Doe",
      platform: "linkedin",
      sectionKey: "details/skills",
      pageCount: 2,
      updated: true,
      truncations: [],
    });
  });
});
