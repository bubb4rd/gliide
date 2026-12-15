import { browser } from "wxt/browser";
import {
  isValidPort,
  loadSettings,
  requestLoopbackPermission,
  saveSettings,
} from "../../lib/bridge";
import type { BackgroundRequest, BridgeHealthState } from "../../lib/types";

const formEl = document.getElementById("settings-form") as HTMLFormElement;
const tokenInput = document.getElementById("pairing-token") as HTMLInputElement;
const toggleTokenBtn = document.getElementById(
  "toggle-token-btn",
) as HTMLButtonElement;
const portInput = document.getElementById("custom-port") as HTMLInputElement;
const portErrorEl = document.getElementById("port-error")!;
const testBtn = document.getElementById("test-btn") as HTMLButtonElement;
const saveStatusEl = document.getElementById("save-status")!;

const testResultEl = document.getElementById("test-result")!;
const testResultTextEl = document.getElementById("test-result-text")!;
const allowPermissionBtn = document.getElementById(
  "allow-permission-btn",
) as HTMLButtonElement;

let savedTimer: ReturnType<typeof setTimeout> | null = null;

function parseCustomPort(): { valid: true; port: number | null } | { valid: false; error: string } {
  const raw = portInput.value.trim();
  if (!raw) {
    return { valid: true, port: null };
  }
  if (!/^\d+$/.test(raw)) {
    return { valid: false, error: "Enter a port number between 1024 and 65535." };
  }
  const parsed = Number.parseInt(raw, 10);
  if (!isValidPort(parsed)) {
    return { valid: false, error: "Port must be between 1024 and 65535." };
  }
  return { valid: true, port: parsed };
}

function setPortError(message: string | null): void {
  if (message) {
    portErrorEl.textContent = message;
    portErrorEl.hidden = false;
  } else {
    portErrorEl.textContent = "";
    portErrorEl.hidden = true;
  }
}

function showResult(
  tone: "gain" | "warn" | "danger" | "neutral",
  message: string,
  showPermissionButton = false,
): void {
  testResultEl.hidden = false;
  testResultEl.className = `result result--${tone}`;
  testResultTextEl.textContent = message;
  allowPermissionBtn.hidden = !showPermissionButton;
}

async function runConnectionTest(): Promise<void> {
  const portCheck = parseCustomPort();
  if (!portCheck.valid) {
    setPortError(portCheck.error);
    return;
  }
  setPortError(null);

  testBtn.disabled = true;
  showResult("neutral", "Checking connection to gliide…");

  try {
    const req: BackgroundRequest = {
      type: "TEST_CONNECTION",
      customPort: portCheck.port,
      pairingToken: tokenInput.value.trim(),
    };
    const health = (await browser.runtime.sendMessage(req)) as BridgeHealthState;

    if (health.status === "permission-required") {
      showResult(
        "warn",
        "Local access to 127.0.0.1 is disabled in Firefox. Allow local connection to test the bridge.",
        true,
      );
      return;
    }

    if (health.status === "connected") {
      if (health.pairingRequired && !health.tokenConfigured) {
        showResult(
          "warn",
          `Reached gliide ${health.version} on 127.0.0.1:${health.port}, but a pairing token is required. Paste the token above and save.`,
        );
      } else {
        showResult(
          "gain",
          `Connected to gliide ${health.version} on 127.0.0.1:${health.port}${health.pairingRequired ? " (pairing enabled)" : ""}.`,
        );
      }
      return;
    }

    if (health.reason === "protocol-mismatch") {
      showResult(
        "warn",
        "Found gliide, but its bridge protocol does not match this extension. Update gliide or the extension.",
      );
      return;
    }

    const portsText =
      health.checkedPorts.length === 1
        ? `port ${health.checkedPorts[0]}`
        : `ports ${health.checkedPorts[0]}–${health.checkedPorts[health.checkedPorts.length - 1]}`;
    showResult(
      "danger",
      `Couldn’t reach gliide on 127.0.0.1 (${portsText}). Make sure gliide is open and Settings → Sources → Browser extension is turned on.`,
    );
  } catch (err) {
    showResult(
      "danger",
      err instanceof Error ? err.message : "Connection test failed.",
    );
  } finally {
    testBtn.disabled = false;
  }
}

toggleTokenBtn.addEventListener("click", () => {
  const revealed = tokenInput.type === "text";
  tokenInput.type = revealed ? "password" : "text";
  toggleTokenBtn.textContent = revealed ? "Show" : "Hide";
  toggleTokenBtn.setAttribute("aria-pressed", String(!revealed));
});

portInput.addEventListener("input", () => {
  setPortError(null);
});

formEl.addEventListener("submit", (event) => {
  event.preventDefault();
  const portCheck = parseCustomPort();
  if (!portCheck.valid) {
    setPortError(portCheck.error);
    portInput.focus();
    return;
  }
  setPortError(null);

  void (async () => {
    await saveSettings({
      pairingToken: tokenInput.value,
      customPort: portCheck.port,
    });
    saveStatusEl.textContent = "Saved";
    if (savedTimer) clearTimeout(savedTimer);
    savedTimer = setTimeout(() => {
      saveStatusEl.textContent = "";
    }, 2000);
  })();
});

testBtn.addEventListener("click", () => {
  void runConnectionTest();
});

allowPermissionBtn.addEventListener("click", () => {
  void (async () => {
    const granted = await requestLoopbackPermission();
    if (granted) {
      await runConnectionTest();
    }
  })();
});

async function init(): Promise<void> {
  const settings = await loadSettings();
  tokenInput.value = settings.pairingToken;
  portInput.value = settings.customPort ? String(settings.customPort) : "";
}

void init();
