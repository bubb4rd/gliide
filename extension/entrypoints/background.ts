import { browser } from "wxt/browser";
import { checkHealth, sendClip, sendProfileClip } from "../lib/bridge";
import { extractJobFromPage, isRestrictedUrl } from "../lib/extract";
import {
  MIN_PROFILE_CHARS,
  MIN_USABLE_CHARS,
  type BackgroundRequest,
  type ExtractedCapture,
} from "../lib/types";

const BADGE_GAIN = "#2a7a46";
const BADGE_ACCENT = "#1344c5";
const BADGE_WARN = "#9a6314";
const BADGE_CLEAR_MS = 2200;

/**
 * Self-contained clipboard writer injected into the active tab when the direct
 * keyboard shortcut falls back to Mode A (Copy text).
 */
async function writeTextInPage(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall back to execCommand below when document focus blocks async clipboard.
  }

  try {
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "true");
    area.style.position = "fixed";
    area.style.top = "-9999px";
    area.style.left = "-9999px";
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    area.remove();
    return ok;
  } catch {
    return false;
  }
}

async function flashBadge(
  tabId: number | undefined,
  text: string,
  color: string,
): Promise<void> {
  const target = tabId !== undefined ? { tabId } : {};
  try {
    await browser.action.setBadgeBackgroundColor({ ...target, color });
    if (typeof browser.action.setBadgeTextColor === "function") {
      await browser.action.setBadgeTextColor({ ...target, color: "#ffffff" });
    }
    await browser.action.setBadgeText({ ...target, text });
    setTimeout(() => {
      void browser.action.setBadgeText({ ...target, text: "" }).catch(() => {});
    }, BADGE_CLEAR_MS);
  } catch {
    // Badge updates are best-effort if the tab closes mid-flight.
  }
}

async function handleQuickClipCommand(): Promise<void> {
  let tabId: number | undefined;
  try {
    const [tab] = await browser.tabs.query({
      active: true,
      currentWindow: true,
    });
    tabId = tab?.id;
    if (tabId === undefined || isRestrictedUrl(tab?.url)) {
      await flashBadge(tabId, "!", BADGE_WARN);
      return;
    }

    const injected = await browser.scripting.executeScript({
      target: { tabId },
      func: extractJobFromPage,
    });
    const capture = injected[0]?.result as ExtractedCapture | undefined;
    const isProfile = capture?.suggestedTarget === "profile";
    const usableChars = isProfile
      ? (capture?.profilePreview.charCount ?? 0)
      : (capture?.preview.charCount ?? 0);
    const minChars = isProfile ? MIN_PROFILE_CHARS : MIN_USABLE_CHARS;
    if (!capture || usableChars < minChars) {
      await flashBadge(tabId, "!", BADGE_WARN);
      return;
    }

    const result = isProfile
      ? await sendProfileClip(capture.profilePayload)
      : await sendClip(capture.payload);
    if (result.ok) {
      await flashBadge(tabId, "✓", BADGE_GAIN);
      return;
    }

    const copyText = isProfile ? capture.profilePreview.copyText : capture.preview.copyText;
    if (
      (result.code === "disconnected" || result.code === "permission-required") &&
      copyText
    ) {
      const copied = await browser.scripting.executeScript({
        target: { tabId },
        func: writeTextInPage,
        args: [copyText],
      });
      if (copied[0]?.result === true) {
        await flashBadge(tabId, "CP", BADGE_ACCENT);
        return;
      }
    }

    await flashBadge(tabId, "!", BADGE_WARN);
  } catch {
    await flashBadge(tabId, "!", BADGE_WARN);
  }
}

function isBackgroundRequest(value: unknown): value is BackgroundRequest {
  if (!value || typeof value !== "object") return false;
  const type = (value as { type?: unknown }).type;
  return (
    type === "HEALTH" ||
    type === "CLIP" ||
    type === "CLIP_PROFILE" ||
    type === "TEST_CONNECTION"
  );
}

export default defineBackground(() => {
  browser.runtime.onMessage.addListener((message, _sender, sendResponse) => {
    if (!isBackgroundRequest(message)) {
      return false;
    }

    void (async () => {
      try {
        switch (message.type) {
          case "HEALTH": {
            const state = await checkHealth();
            sendResponse(state);
            break;
          }
          case "CLIP": {
            const result = await sendClip(message.payload);
            sendResponse(result);
            break;
          }
          case "CLIP_PROFILE": {
            const result = await sendProfileClip(message.payload);
            sendResponse(result);
            break;
          }
          case "TEST_CONNECTION": {
            const state = await checkHealth({
              overrideSettings: {
                customPort:
                  message.customPort !== undefined ? message.customPort : null,
                pairingToken: message.pairingToken ?? "",
              },
            });
            sendResponse(state);
            break;
          }
        }
      } catch (err) {
        sendResponse({
          ok: false,
          error: err instanceof Error ? err.message : "Unexpected extension error.",
        });
      }
    })();

    return true;
  });

  if (browser.commands?.onCommand) {
    browser.commands.onCommand.addListener((command) => {
      if (command === "clip-to-gliide") {
        void handleQuickClipCommand();
      }
    });
  }
});
