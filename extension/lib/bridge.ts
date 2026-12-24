import {
  BRIDGE_PROTOCOL,
  DEFAULT_PORTS,
  EXT_HEADER_NAME,
  EXT_HEADER_VALUE,
  LOOPBACK_HOST,
  LOOPBACK_ORIGIN_PATTERN,
  TOKEN_HEADER_NAME,
  type BridgeHealthState,
  type ClipPayload,
  type ClipResponse,
  type ExtensionSettings,
  type HealthResponse,
  type ProfileClipPayload,
  type ProfileClipResponse,
  type SendClipResult,
  type SendProfileClipResult,
} from "./types";

export const SETTINGS_STORAGE_KEY = "gliide.settings";
export const CACHED_PORT_STORAGE_KEY = "gliide.lastWorkingPort";
export const DEFAULT_HEALTH_TIMEOUT_MS = 300;
export const DEFAULT_CLIP_TIMEOUT_MS = 5000;

export interface StorageAreaLike {
  get(keys: string | string[]): Promise<Record<string, unknown>>;
  set(items: Record<string, unknown>): Promise<void>;
  remove(keys: string | string[]): Promise<void>;
}

export interface PermissionsApiLike {
  contains(permissions: { origins: string[] }): Promise<boolean>;
  request(permissions: { origins: string[] }): Promise<boolean>;
}

export interface BridgeDeps {
  fetchImpl?: typeof fetch;
  localStorage?: StorageAreaLike | null;
  sessionStorage?: StorageAreaLike | null;
  permissions?: PermissionsApiLike | null;
}

interface GlobalExtensionApi {
  storage?: {
    local?: StorageAreaLike;
    session?: StorageAreaLike;
  };
  permissions?: PermissionsApiLike;
}

function getGlobalExtensionApi(): GlobalExtensionApi | undefined {
  const g = globalThis as unknown as {
    browser?: GlobalExtensionApi;
    chrome?: GlobalExtensionApi;
  };
  return g.browser ?? g.chrome;
}

function resolveDeps(deps?: BridgeDeps): {
  fetchImpl: typeof fetch;
  localStorage: StorageAreaLike | null;
  sessionStorage: StorageAreaLike | null;
  permissions: PermissionsApiLike | null;
} {
  const api = getGlobalExtensionApi();
  return {
    fetchImpl: deps?.fetchImpl ?? globalThis.fetch.bind(globalThis),
    localStorage:
      deps?.localStorage !== undefined
        ? deps.localStorage
        : (api?.storage?.local ?? null),
    sessionStorage:
      deps?.sessionStorage !== undefined
        ? deps.sessionStorage
        : (api?.storage?.session ?? null),
    permissions:
      deps?.permissions !== undefined
        ? deps.permissions
        : (api?.permissions ?? null),
  };
}

export function isValidPort(value: unknown): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= 1024 &&
    value <= 65535
  );
}

export function buildPortOrder(
  customPort: number | null,
  cachedPort: number | null,
): number[] {
  if (isValidPort(customPort)) {
    return [customPort];
  }
  const ports: number[] = [];
  if (
    isValidPort(cachedPort) &&
    (DEFAULT_PORTS as readonly number[]).includes(cachedPort)
  ) {
    ports.push(cachedPort);
  }
  for (const port of DEFAULT_PORTS) {
    if (!ports.includes(port)) {
      ports.push(port);
    }
  }
  return ports;
}

export function buildClipHeaders(pairingToken: string): Record<string, string> {
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
    [EXT_HEADER_NAME]: EXT_HEADER_VALUE,
  };
  const trimmed = pairingToken.trim();
  if (trimmed.length > 0) {
    headers[TOKEN_HEADER_NAME] = trimmed;
  }
  return headers;
}

export async function loadSettings(
  deps?: BridgeDeps,
): Promise<ExtensionSettings> {
  const { localStorage } = resolveDeps(deps);
  if (!localStorage) {
    return { pairingToken: "", customPort: null };
  }
  try {
    const raw = await localStorage.get(SETTINGS_STORAGE_KEY);
    const stored = raw[SETTINGS_STORAGE_KEY] as
      | Partial<ExtensionSettings>
      | undefined;
    return {
      pairingToken:
        typeof stored?.pairingToken === "string" ? stored.pairingToken : "",
      customPort: isValidPort(stored?.customPort) ? stored.customPort : null,
    };
  } catch {
    return { pairingToken: "", customPort: null };
  }
}

export async function saveSettings(
  settings: ExtensionSettings,
  deps?: BridgeDeps,
): Promise<ExtensionSettings> {
  const { localStorage } = resolveDeps(deps);
  const sanitized: ExtensionSettings = {
    pairingToken: settings.pairingToken.trim(),
    customPort: isValidPort(settings.customPort) ? settings.customPort : null,
  };
  if (localStorage) {
    await localStorage.set({ [SETTINGS_STORAGE_KEY]: sanitized });
  }
  await clearCachedPort(deps);
  return sanitized;
}

export async function getCachedPort(deps?: BridgeDeps): Promise<number | null> {
  const { sessionStorage, localStorage } = resolveDeps(deps);
  const primary = sessionStorage ?? localStorage;
  if (!primary) return null;

  try {
    const res = await primary.get(CACHED_PORT_STORAGE_KEY);
    const val = res[CACHED_PORT_STORAGE_KEY];
    if (isValidPort(val)) return val;
  } catch {
    if (sessionStorage && localStorage) {
      try {
        const fallback = await localStorage.get(CACHED_PORT_STORAGE_KEY);
        const val = fallback[CACHED_PORT_STORAGE_KEY];
        if (isValidPort(val)) return val;
      } catch {
        return null;
      }
    }
  }
  return null;
}

export async function setCachedPort(
  port: number,
  deps?: BridgeDeps,
): Promise<void> {
  if (!isValidPort(port)) return;
  const { sessionStorage, localStorage } = resolveDeps(deps);
  if (sessionStorage) {
    try {
      await sessionStorage.set({ [CACHED_PORT_STORAGE_KEY]: port });
      return;
    } catch {
      // Fall back to storage.local if storage.session is restricted or unavailable.
    }
  }
  if (localStorage) {
    try {
      await localStorage.set({ [CACHED_PORT_STORAGE_KEY]: port });
    } catch {
      // Best-effort cache write.
    }
  }
}

export async function clearCachedPort(deps?: BridgeDeps): Promise<void> {
  const { sessionStorage, localStorage } = resolveDeps(deps);
  if (sessionStorage) {
    try {
      await sessionStorage.remove(CACHED_PORT_STORAGE_KEY);
    } catch {
      // Ignore.
    }
  }
  if (localStorage) {
    try {
      await localStorage.remove(CACHED_PORT_STORAGE_KEY);
    } catch {
      // Ignore.
    }
  }
}

export async function hasLoopbackPermission(
  deps?: BridgeDeps,
): Promise<boolean> {
  const { permissions } = resolveDeps(deps);
  if (!permissions) return true;
  try {
    return await permissions.contains({ origins: [LOOPBACK_ORIGIN_PATTERN] });
  } catch {
    return true;
  }
}

export async function requestLoopbackPermission(
  deps?: BridgeDeps,
): Promise<boolean> {
  const { permissions } = resolveDeps(deps);
  if (!permissions) return true;
  try {
    return await permissions.request({ origins: [LOOPBACK_ORIGIN_PATTERN] });
  } catch {
    return false;
  }
}

type ProbeResult =
  | { kind: "ok"; health: HealthResponse }
  | { kind: "protocol-mismatch"; protocol: number }
  | { kind: "unreachable" };

function isHealthResponse(value: unknown): value is HealthResponse {
  if (!value || typeof value !== "object") return false;
  const obj = value as Record<string, unknown>;
  return (
    obj.app === "gliide" &&
    typeof obj.version === "string" &&
    typeof obj.protocol === "number" &&
    typeof obj.pairingRequired === "boolean"
  );
}

async function fetchWithTimeout(
  fetchImpl: typeof fetch,
  url: string,
  init: RequestInit,
  timeoutMs: number,
): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    return await fetchImpl(url, { ...init, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
}

export async function probePort(
  port: number,
  options?: { timeoutMs?: number; deps?: BridgeDeps },
): Promise<ProbeResult> {
  const { fetchImpl } = resolveDeps(options?.deps);
  const timeoutMs = options?.timeoutMs ?? DEFAULT_HEALTH_TIMEOUT_MS;
  try {
    const res = await fetchWithTimeout(
      fetchImpl,
      `${LOOPBACK_HOST}:${port}/v1/health`,
      {
        method: "GET",
        headers: {
          [EXT_HEADER_NAME]: EXT_HEADER_VALUE,
        },
      },
      timeoutMs,
    );
    if (!res.ok) return { kind: "unreachable" };
    const data: unknown = await res.json();
    if (!isHealthResponse(data)) return { kind: "unreachable" };
    if (data.protocol !== BRIDGE_PROTOCOL) {
      return { kind: "protocol-mismatch", protocol: data.protocol };
    }
    return { kind: "ok", health: data };
  } catch {
    return { kind: "unreachable" };
  }
}

export async function checkHealth(options?: {
  timeoutMs?: number;
  overrideSettings?: Partial<ExtensionSettings>;
  deps?: BridgeDeps;
}): Promise<BridgeHealthState> {
  const deps = options?.deps;
  const allowed = await hasLoopbackPermission(deps);
  if (!allowed) {
    return { status: "permission-required" };
  }

  const stored = await loadSettings(deps);
  const customPort =
    options?.overrideSettings && "customPort" in options.overrideSettings
      ? (options.overrideSettings.customPort ?? null)
      : stored.customPort;
  const pairingToken =
    options?.overrideSettings && "pairingToken" in options.overrideSettings
      ? (options.overrideSettings.pairingToken ?? "")
      : stored.pairingToken;

  const isOverride = Boolean(options?.overrideSettings);
  const cachedPort = isOverride ? null : await getCachedPort(deps);
  const ports = buildPortOrder(customPort, cachedPort);

  let sawProtocolMismatch = false;
  for (const port of ports) {
    const probe = await probePort(port, {
      timeoutMs: options?.timeoutMs,
      deps,
    });
    if (probe.kind === "ok") {
      if (!isOverride && !isValidPort(customPort)) {
        await setCachedPort(port, deps);
      }
      return {
        status: "connected",
        port,
        version: probe.health.version,
        protocol: probe.health.protocol,
        pairingRequired: probe.health.pairingRequired,
        tokenConfigured: pairingToken.trim().length > 0,
      };
    }
    if (probe.kind === "protocol-mismatch") {
      sawProtocolMismatch = true;
    }
  }

  if (!isOverride && cachedPort !== null) {
    await clearCachedPort(deps);
  }

  return {
    status: "disconnected",
    reason: sawProtocolMismatch ? "protocol-mismatch" : "not-running",
    checkedPorts: ports,
  };
}

function defaultErrorForStatus(status: number): string {
  switch (status) {
    case 400:
      return "Not enough job text was found on this page.";
    case 403:
      return "Pairing token required or rejected by gliide.";
    case 413:
      return "This page is too large to send. Highlight the job description and try again.";
    case 429:
      return "Too many clips sent in a row. Wait a moment and try again.";
    case 503:
      return "gliide is not ready to accept clips right now.";
    default:
      return `gliide returned an error (HTTP ${status}).`;
  }
}

async function postClipToPort(
  port: number,
  payload: ClipPayload,
  pairingToken: string,
  timeoutMs: number,
  fetchImpl: typeof fetch,
): Promise<{ networkError: true } | { networkError: false; result: SendClipResult }> {
  try {
    const res = await fetchWithTimeout(
      fetchImpl,
      `${LOOPBACK_HOST}:${port}/v1/clip`,
      {
        method: "POST",
        headers: buildClipHeaders(pairingToken),
        body: JSON.stringify(payload),
      },
      timeoutMs,
    );

    let parsed: ClipResponse | null = null;
    try {
      parsed = (await res.json()) as ClipResponse;
    } catch {
      parsed = null;
    }

    if (res.ok && parsed && parsed.ok === true) {
      return { networkError: false, result: parsed };
    }

    const message =
      parsed && parsed.ok === false && typeof parsed.error === "string" && parsed.error.trim()
        ? parsed.error.trim()
        : defaultErrorForStatus(res.status);

    return {
      networkError: false,
      result: {
        ok: false,
        error: message,
        status: res.status,
        code: res.status === 403 ? "auth-required" : "server-error",
      },
    };
  } catch {
    return { networkError: true };
  }
}

export async function sendClip(
  payload: ClipPayload,
  options?: { timeoutMs?: number; healthTimeoutMs?: number; deps?: BridgeDeps },
): Promise<SendClipResult> {
  const deps = options?.deps;
  const allowed = await hasLoopbackPermission(deps);
  if (!allowed) {
    return {
      ok: false,
      error: "Allow local connection to 127.0.0.1 to send directly to gliide.",
      code: "permission-required",
    };
  }

  const { fetchImpl } = resolveDeps(deps);
  const timeoutMs = options?.timeoutMs ?? DEFAULT_CLIP_TIMEOUT_MS;
  const settings = await loadSettings(deps);
  const cachedPort = isValidPort(settings.customPort)
    ? settings.customPort
    : await getCachedPort(deps);

  let targetPort: number | null = cachedPort;
  let usedCachedPort = !isValidPort(settings.customPort) && cachedPort !== null;

  if (targetPort === null) {
    const health = await checkHealth({
      timeoutMs: options?.healthTimeoutMs,
      deps,
    });
    if (health.status === "permission-required") {
      return {
        ok: false,
        error: "Allow local connection to 127.0.0.1 to send directly to gliide.",
        code: "permission-required",
      };
    }
    if (health.status !== "connected") {
      return {
        ok: false,
        error:
          "Could not reach gliide. Open gliide and turn on Settings → Sources → Browser extension.",
        code: "disconnected",
      };
    }
    targetPort = health.port;
  }

  const firstAttempt = await postClipToPort(
    targetPort,
    payload,
    settings.pairingToken,
    timeoutMs,
    fetchImpl,
  );
  if (!firstAttempt.networkError) {
    return firstAttempt.result;
  }

  // If a cached port stopped answering (e.g. gliide restarted on another port), rediscover once.
  if (usedCachedPort) {
    await clearCachedPort(deps);
    const rediscovered = await checkHealth({
      timeoutMs: options?.healthTimeoutMs,
      deps,
    });
    if (rediscovered.status === "connected" && rediscovered.port !== targetPort) {
      const retry = await postClipToPort(
        rediscovered.port,
        payload,
        settings.pairingToken,
        timeoutMs,
        fetchImpl,
      );
      if (!retry.networkError) {
        return retry.result;
      }
    }
  }

  return {
    ok: false,
    error:
      "Could not reach gliide. Open gliide and turn on Settings → Sources → Browser extension.",
    code: "disconnected",
  };
}

async function postProfileClipToPort(
  port: number,
  payload: ProfileClipPayload,
  pairingToken: string,
  timeoutMs: number,
  fetchImpl: typeof fetch,
): Promise<{ networkError: true } | { networkError: false; result: SendProfileClipResult }> {
  try {
    const res = await fetchWithTimeout(
      fetchImpl,
      `${LOOPBACK_HOST}:${port}/v1/clip/profile`,
      {
        method: "POST",
        headers: buildClipHeaders(pairingToken),
        body: JSON.stringify(payload),
      },
      timeoutMs,
    );

    let parsed: ProfileClipResponse | null = null;
    try {
      parsed = (await res.json()) as ProfileClipResponse;
    } catch {
      parsed = null;
    }

    if (res.ok && parsed && parsed.ok === true) {
      return { networkError: false, result: parsed };
    }

    const message =
      parsed && parsed.ok === false && typeof parsed.error === "string" && parsed.error.trim()
        ? parsed.error.trim()
        : defaultErrorForStatus(res.status);

    return {
      networkError: false,
      result: {
        ok: false,
        error: message,
        status: res.status,
        code: res.status === 403 ? "auth-required" : "server-error",
      },
    };
  } catch {
    return { networkError: true };
  }
}

export async function sendProfileClip(
  payload: ProfileClipPayload,
  options?: { timeoutMs?: number; healthTimeoutMs?: number; deps?: BridgeDeps },
): Promise<SendProfileClipResult> {
  const deps = options?.deps;
  const allowed = await hasLoopbackPermission(deps);
  if (!allowed) {
    return {
      ok: false,
      error: "Allow local connection to 127.0.0.1 to send directly to gliide.",
      code: "permission-required",
    };
  }

  const { fetchImpl } = resolveDeps(deps);
  const timeoutMs = options?.timeoutMs ?? DEFAULT_CLIP_TIMEOUT_MS;
  const settings = await loadSettings(deps);
  const cachedPort = isValidPort(settings.customPort)
    ? settings.customPort
    : await getCachedPort(deps);

  let targetPort: number | null = cachedPort;
  let usedCachedPort = !isValidPort(settings.customPort) && cachedPort !== null;

  if (targetPort === null) {
    const health = await checkHealth({
      timeoutMs: options?.healthTimeoutMs,
      deps,
    });
    if (health.status === "permission-required") {
      return {
        ok: false,
        error: "Allow local connection to 127.0.0.1 to send directly to gliide.",
        code: "permission-required",
      };
    }
    if (health.status !== "connected") {
      return {
        ok: false,
        error:
          "Could not reach gliide. Open gliide and turn on Settings → Sources → Browser extension.",
        code: "disconnected",
      };
    }
    targetPort = health.port;
  }

  const firstAttempt = await postProfileClipToPort(
    targetPort,
    payload,
    settings.pairingToken,
    timeoutMs,
    fetchImpl,
  );
  if (!firstAttempt.networkError) {
    return firstAttempt.result;
  }

  if (usedCachedPort) {
    await clearCachedPort(deps);
    const rediscovered = await checkHealth({
      timeoutMs: options?.healthTimeoutMs,
      deps,
    });
    if (rediscovered.status === "connected" && rediscovered.port !== targetPort) {
      const retry = await postProfileClipToPort(
        rediscovered.port,
        payload,
        settings.pairingToken,
        timeoutMs,
        fetchImpl,
      );
      if (!retry.networkError) {
        return retry.result;
      }
    }
  }

  return {
    ok: false,
    error:
      "Could not reach gliide. Open gliide and turn on Settings → Sources → Browser extension.",
    code: "disconnected",
  };
}
