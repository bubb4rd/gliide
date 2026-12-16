import { browser } from "wxt/browser";
import { requestLoopbackPermission } from "../../lib/bridge";
import { extractJobFromPage, isRestrictedUrl } from "../../lib/extract";
import { formatCharCount } from "../../lib/format";
import {
  MIN_USABLE_CHARS,
  type BackgroundRequest,
  type BridgeHealthState,
  type CaptureSourceKind,
  type ExtractedCapture,
  type SendClipResult,
} from "../../lib/types";

const AUTO_CLOSE_MS = 900;

interface PopupState {
  health: BridgeHealthState | null;
  capture: ExtractedCapture | null;
  unreadableReason: "restricted" | "too-short" | "error" | null;
  busy: boolean;
  sent: { duplicate: boolean } | null;
  copied: boolean;
  errorMessage: string | null;
  authError: boolean;
}

const state: PopupState = {
  health: null,
  capture: null,
  unreadableReason: null,
  busy: false,
  sent: null,
  copied: false,
  errorMessage: null,
  authError: false,
};

const rootEl = document.querySelector<HTMLElement>(".popup")!;
const statusPillEl = document.getElementById("status-pill")!;
const statusTextEl = document.getElementById("status-text")!;
const optionsBtn = document.getElementById("options-btn") as HTMLButtonElement;

const previewLoadingEl = document.getElementById("preview-loading")!;
const previewContentEl = document.getElementById("preview-content")!;
const previewTitleEl = document.getElementById("preview-title")!;
const previewCompanyEl = document.getElementById("preview-company")!;
const sourceBadgeEl = document.getElementById("source-badge")!;
const charCountEl = document.getElementById("char-count")!;

const previewEmptyEl = document.getElementById("preview-empty")!;
const emptyTitleEl = document.getElementById("empty-title")!;
const emptyBodyEl = document.getElementById("empty-body")!;

const noticeEl = document.getElementById("notice")!;
const noticeTextEl = document.getElementById("notice-text")!;
const noticeActionBtn = document.getElementById("notice-action") as HTMLButtonElement;

const sentBannerEl = document.getElementById("sent-banner")!;
const sentTextEl = document.getElementById("sent-text")!;

const actionsFooterEl = document.getElementById("actions-footer")!;
const primaryBtn = document.getElementById("primary-btn") as HTMLButtonElement;
const primaryLabelEl = document.getElementById("primary-label")!;
const secondaryBtn = document.getElementById("secondary-btn") as HTMLButtonElement;
const secondaryLabelEl = document.getElementById("secondary-label")!;
const offlineHintEl = document.getElementById("offline-hint")!;

let noticeActionHandler: (() => void | Promise<void>) | null = null;
let copiedTimer: ReturnType<typeof setTimeout> | null = null;

function sendBgMessage<T>(req: BackgroundRequest): Promise<T> {
  return browser.runtime.sendMessage(req) as Promise<T>;
}

function sourceLabel(kind: CaptureSourceKind): string {
  switch (kind) {
    case "selection":
      return "Selection";
    case "json-ld":
      return "JobPosting";
    case "page":
      return "Page text";
  }
}

function canSendDirectly(): boolean {
  if (!state.capture || !state.health) return false;
  if (state.health.status !== "connected") return false;
  if (state.health.pairingRequired && !state.health.tokenConfigured) {
    return false;
  }
  return !state.authError;
}

function renderStatusPill(): void {
  statusPillEl.className = "badge";
  const h = state.health;
  if (!h) {
    statusPillEl.classList.add("badge--neutral");
    statusTextEl.textContent = "Checking…";
    return;
  }

  if (h.status === "permission-required") {
    statusPillEl.classList.add("badge--warn");
    statusTextEl.textContent = "Permission needed";
    return;
  }

  if (h.status === "disconnected") {
    statusPillEl.classList.add("badge--neutral");
    statusTextEl.textContent =
      h.reason === "protocol-mismatch" ? "Update needed" : "Bridge off";
    return;
  }

  if ((h.pairingRequired && !h.tokenConfigured) || state.authError) {
    statusPillEl.classList.add("badge--warn");
    statusTextEl.textContent = "Pairing required";
    return;
  }

  statusPillEl.classList.add("badge--gain");
  statusTextEl.textContent = `gliide ${h.version}`;
}

function renderPreview(): void {
  const stillLoading = !state.capture && !state.unreadableReason;
  previewLoadingEl.hidden = !stillLoading;

  if (stillLoading) {
    previewContentEl.hidden = true;
    previewEmptyEl.hidden = true;
    return;
  }

  if (state.capture) {
    previewContentEl.hidden = false;
    previewEmptyEl.hidden = true;

    const { preview } = state.capture;
    previewTitleEl.textContent =
      preview.title || preview.hostname || "Job posting";

    const subText =
      preview.company && preview.company !== preview.title
        ? preview.company
        : preview.hostname;
    previewCompanyEl.textContent = subText;
    previewCompanyEl.hidden = !subText || subText === previewTitleEl.textContent;

    sourceBadgeEl.textContent = sourceLabel(preview.sourceKind);
    sourceBadgeEl.className =
      preview.sourceKind === "selection" || preview.sourceKind === "json-ld"
        ? "source-pill source-pill--accent"
        : "source-pill";
    charCountEl.textContent = formatCharCount(preview.charCount);
    return;
  }

  previewContentEl.hidden = true;
  previewEmptyEl.hidden = false;

  if (state.unreadableReason === "too-short") {
    emptyTitleEl.textContent = "Not enough job text found";
    emptyBodyEl.textContent =
      "Highlight the job description on the page and click gliide again.";
  } else {
    emptyTitleEl.textContent = "Can’t read this page";
    emptyBodyEl.textContent =
      "Browser pages and built-in viewers can’t be read. Open a job posting or highlight the description.";
  }
}

function setNotice(
  tone: "warn" | "danger",
  text: string,
  action?: { label: string; onClick: () => void | Promise<void> },
): void {
  noticeEl.hidden = false;
  noticeEl.className = `notice notice--${tone}`;
  noticeTextEl.textContent = text;
  if (action) {
    noticeActionBtn.hidden = false;
    noticeActionBtn.textContent = action.label;
    noticeActionHandler = action.onClick;
  } else {
    noticeActionBtn.hidden = true;
    noticeActionHandler = null;
  }
}

function clearNotice(): void {
  noticeEl.hidden = true;
  noticeActionBtn.hidden = true;
  noticeActionHandler = null;
}

function renderNoticeAndBanner(): void {
  if (state.sent) {
    clearNotice();
    sentBannerEl.hidden = false;
    sentTextEl.textContent = state.sent.duplicate
      ? "Already in gliide"
      : "Opened in gliide";
    return;
  }

  sentBannerEl.hidden = true;

  if (state.health?.status === "permission-required") {
    setNotice(
      "warn",
      "Allow local access to 127.0.0.1 so the extension can talk to gliide on this computer.",
      {
        label: "Allow local connection",
        onClick: async () => {
          const granted = await requestLoopbackPermission();
          if (granted) {
            state.health = await sendBgMessage<BridgeHealthState>({
              type: "HEALTH",
            });
            render();
          }
        },
      },
    );
    return;
  }

  if (state.authError) {
    setNotice(
      "warn",
      state.errorMessage ||
        "gliide rejected the pairing token. Update it in extension settings.",
      {
        label: "Open settings",
        onClick: () => {
          void browser.runtime.openOptionsPage();
        },
      },
    );
    return;
  }

  if (
    state.health?.status === "connected" &&
    state.health.pairingRequired &&
    !state.health.tokenConfigured
  ) {
    setNotice(
      "warn",
      "gliide requires a pairing token. Paste it from Settings → Sources into extension settings.",
      {
        label: "Open settings",
        onClick: () => {
          void browser.runtime.openOptionsPage();
        },
      },
    );
    return;
  }

  if (state.errorMessage) {
    setNotice("danger", state.errorMessage);
    return;
  }

  clearNotice();
}

function renderActions(): void {
  if (!state.capture || state.sent) {
    actionsFooterEl.hidden = true;
    return;
  }

  actionsFooterEl.hidden = false;
  const directReady = canSendDirectly();

  if (directReady) {
    primaryLabelEl.textContent = state.busy ? "Sending…" : "Send to gliide";
    primaryBtn.disabled = state.busy;
    secondaryBtn.hidden = false;
    secondaryLabelEl.textContent = state.copied ? "Copied" : "Copy text";
    secondaryBtn.disabled = state.busy;
    offlineHintEl.hidden = true;
  } else {
    primaryLabelEl.textContent = state.copied ? "Copied" : "Copy text";
    primaryBtn.disabled = state.busy;
    secondaryBtn.hidden = true;
    offlineHintEl.hidden =
      state.health?.status === "permission-required" ||
      (state.health?.status === "connected" && state.health.pairingRequired);
  }
}

function render(): void {
  rootEl.setAttribute(
    "aria-busy",
    String(!state.capture && !state.unreadableReason),
  );
  renderStatusPill();
  renderPreview();
  renderNoticeAndBanner();
  renderActions();
}

async function copyCaptureText(): Promise<void> {
  if (!state.capture?.preview.copyText) return;
  try {
    await navigator.clipboard.writeText(state.capture.preview.copyText);
    state.copied = true;
    state.errorMessage = null;
    render();
    if (copiedTimer) clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => {
      state.copied = false;
      render();
    }, 1600);
  } catch {
    state.errorMessage = "Could not copy to clipboard.";
    render();
  }
}

async function sendCaptureToGliide(): Promise<void> {
  if (!state.capture || state.busy) return;
  state.busy = true;
  state.errorMessage = null;
  state.authError = false;
  render();

  try {
    const result = await sendBgMessage<SendClipResult>({
      type: "CLIP",
      payload: state.capture.payload,
    });

    if (result.ok) {
      state.sent = { duplicate: result.duplicate };
      state.busy = false;
      render();
      setTimeout(() => window.close(), AUTO_CLOSE_MS);
      return;
    }

    if (result.code === "auth-required" || result.status === 403) {
      state.authError = true;
    }
    if (result.code === "permission-required") {
      state.health = { status: "permission-required" };
    } else if (result.code === "disconnected") {
      state.health = {
        status: "disconnected",
        reason: "not-running",
        checkedPorts: [],
      };
    }
    state.errorMessage = result.error;
  } catch (err) {
    state.errorMessage =
      err instanceof Error ? err.message : "Failed to send job to gliide.";
  } finally {
    state.busy = false;
    render();
  }
}

async function extractCurrentTab(): Promise<void> {
  try {
    const [tab] = await browser.tabs.query({
      active: true,
      currentWindow: true,
    });
    if (!tab?.id || isRestrictedUrl(tab.url)) {
      state.unreadableReason = "restricted";
      return;
    }

    const injected = await browser.scripting.executeScript({
      target: { tabId: tab.id },
      func: extractJobFromPage,
    });
    const capture = injected[0]?.result as ExtractedCapture | undefined;
    if (!capture || capture.preview.charCount < MIN_USABLE_CHARS) {
      state.unreadableReason = "too-short";
      return;
    }
    state.capture = capture;
  } catch {
    state.unreadableReason = "restricted";
  }
}

async function checkBridgeHealth(): Promise<void> {
  try {
    state.health = await sendBgMessage<BridgeHealthState>({ type: "HEALTH" });
  } catch {
    state.health = {
      status: "disconnected",
      reason: "not-running",
      checkedPorts: [],
    };
  }
}

optionsBtn.addEventListener("click", () => {
  void browser.runtime.openOptionsPage();
});

noticeActionBtn.addEventListener("click", () => {
  if (noticeActionHandler) {
    void noticeActionHandler();
  }
});

primaryBtn.addEventListener("click", () => {
  if (canSendDirectly()) {
    void sendCaptureToGliide();
  } else {
    void copyCaptureText();
  }
});

secondaryBtn.addEventListener("click", () => {
  void copyCaptureText();
});

document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    window.close();
    return;
  }
  if (state.sent || !state.capture) return;
  if (event.metaKey || event.ctrlKey || event.altKey) return;

  if (event.key === "Enter") {
    const active = document.activeElement;
    if (active && active.tagName === "BUTTON" && active !== primaryBtn) {
      return;
    }
    event.preventDefault();
    if (canSendDirectly()) {
      void sendCaptureToGliide();
    } else {
      void copyCaptureText();
    }
    return;
  }

  if (event.key.toLowerCase() === "c") {
    event.preventDefault();
    void copyCaptureText();
  }
});

async function init(): Promise<void> {
  render();
  await Promise.all([
    extractCurrentTab().then(() => render()),
    checkBridgeHealth().then(() => render()),
  ]);
}

void init();
