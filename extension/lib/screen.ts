import "../../app/src/app.css";
import "./screen.css";
import { browser } from "wxt/browser";
import type { BackgroundRequest, BridgeHealthState } from "./types";

const scheme = matchMedia("(prefers-color-scheme: dark)");
function applyTheme() {
  const root = document.documentElement;
  root.classList.add("theme-switching");
  root.dataset.theme = scheme.matches ? "dark" : "light";
  void root.offsetHeight;
  requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove("theme-switching")));
}
applyTheme();
scheme.addEventListener("change", applyTheme);

export async function readHealth(
  message: Extract<BackgroundRequest, { type: "HEALTH" | "TEST_CONNECTION" }>,
): Promise<BridgeHealthState> {
  const result = await browser.runtime.sendMessage(message);
  if (!result?.status) throw new Error("Connection check failed.");
  return result;
}
