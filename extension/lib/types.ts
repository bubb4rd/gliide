export const DEFAULT_PORTS = [47821, 47822, 47823, 47824, 47825] as const;
export const LOOPBACK_HOST = "http://127.0.0.1";
export const LOOPBACK_ORIGIN_PATTERN = "http://127.0.0.1/*";
export const BRIDGE_PROTOCOL = 1 as const;
export const EXT_HEADER_NAME = "X-Gliide-Ext";
export const EXT_HEADER_VALUE = "1";
export const TOKEN_HEADER_NAME = "X-Gliide-Token";

export const MIN_SELECTION_CHARS = 80;
export const MIN_USABLE_CHARS = 80;
export const MIN_PROFILE_CHARS = 40;
export const MAX_HTML_BYTES = 512 * 1024;
export const MAX_TEXT_BYTES = 128 * 1024;

export type ClipTarget = "job" | "profile";

export interface HealthResponse {
  app: "gliide";
  version: string;
  protocol: number;
  pairingRequired: boolean;
}

export interface ClipMeta {
  ogTitle: string | null;
  ogSiteName: string | null;
  ogUrl: string | null;
}

export interface ClipPayload {
  url: string;
  canonicalUrl: string | null;
  pageTitle: string | null;
  selectedText: string | null;
  jsonLd: string[];
  mainHtml: string | null;
  mainText: string | null;
  meta: ClipMeta | null;
  logoUrl: string | null;
  focusWindow: boolean;
}

export interface ClipSuccessResponse {
  ok: true;
  jobId: string;
  title: string | null;
  company: string | null;
  method: string;
  duplicate: boolean;
}

export interface ClipErrorResponse {
  ok: false;
  error: string;
}

export type ClipResponse = ClipSuccessResponse | ClipErrorResponse;

export interface ProfileClipPayload {
  url: string;
  canonicalUrl: string | null;
  pageTitle: string | null;
  platform: string | null;
  sectionKey: string;
  profileName: string | null;
  selectedText: string | null;
  text: string | null;
  truncations: string[];
  focusWindow: boolean;
}

export interface ProfileClipSuccessResponse {
  ok: true;
  profileId: string;
  label: string;
  platform: string;
  sectionKey: string;
  pageCount: number;
  updated: boolean;
  truncations: string[];
}

export type ProfileClipResponse = ProfileClipSuccessResponse | ClipErrorResponse;

export type CaptureSourceKind = "selection" | "json-ld" | "page" | "raw";

export interface CapturePreview {
  title: string | null;
  company: string | null;
  hostname: string;
  charCount: number;
  sourceKind: CaptureSourceKind;
  copyText: string;
}

export interface ProfileCapturePreview {
  label: string;
  platform: string;
  sectionKey: string;
  hostname: string;
  charCount: number;
  sourceKind: "selection" | "page";
  truncations: string[];
  copyText: string;
}

export interface ExtractedCapture {
  suggestedTarget: ClipTarget;
  payload: ClipPayload;
  preview: CapturePreview;
  profilePayload: ProfileClipPayload;
  profilePreview: ProfileCapturePreview;
}

export interface ExtensionSettings {
  pairingToken: string;
  customPort: number | null;
}

export type BridgeHealthState =
  | {
      status: "connected";
      port: number;
      version: string;
      protocol: number;
      pairingRequired: boolean;
      tokenConfigured: boolean;
    }
  | {
      status: "disconnected";
      reason: "not-running" | "protocol-mismatch";
      checkedPorts: number[];
    }
  | {
      status: "permission-required";
    };

export type SendClipResult =
  | ClipSuccessResponse
  | {
      ok: false;
      error: string;
      status?: number;
      code?: "permission-required" | "disconnected" | "auth-required" | "server-error";
    };

export type SendProfileClipResult =
  | ProfileClipSuccessResponse
  | {
      ok: false;
      error: string;
      status?: number;
      code?: "permission-required" | "disconnected" | "auth-required" | "server-error";
    };

export type BackgroundRequest =
  | { type: "HEALTH" }
  | { type: "CLIP"; payload: ClipPayload }
  | { type: "CLIP_PROFILE"; payload: ProfileClipPayload }
  | {
      type: "TEST_CONNECTION";
      customPort?: number | null;
      pairingToken?: string;
    };
