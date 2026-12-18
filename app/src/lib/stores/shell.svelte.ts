// Window chrome state: under 960px the sidebar collapses into a sheet (DESIGN.md Layout, Compact); Settings opens as
// a modal sheet over whatever screen is showing; on Windows, tracks maximized state for the custom caption controls.

import { getCurrentWindow } from "@tauri-apps/api/window";
import { isWindows } from "$lib/platform";

const COMPACT = "(max-width: 959px)";

function tauriWindow() {
  if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return null;
  return getCurrentWindow();
}

/** Settings' panes, in the rail's order. */
export type SettingsPane =
  | "agents"
  | "benchmark"
  | "usage"
  | "activity"
  | "feed"
  | "sources"
  | "sync"
  | "notifications"
  | "export"
  | "appearance"
  | "about";

class Shell {
  /** The window is narrower than 960px: the sidebar is a sheet. */
  compact = $state(false);
  /** The sidebar sheet is showing (compact only). */
  sidebarOpen = $state(false);
  /** No sidebar at all: the first-run setup, and the import review it opens. The layout sets it per screen. */
  bare = $state(false);
  /** The desktop window is maximized (switches the Windows caption control from Maximize to Restore). */
  maximized = $state(false);
  /** Settings is open on this pane, or closed. */
  settings = $state<SettingsPane | null>(null);
  /** The pane Settings opens on when none is asked for: the last one shown. */
  #lastPane: SettingsPane = "agents";

  constructor() {
    if (typeof window === "undefined") return;
    const query = matchMedia(COMPACT);
    this.compact = query.matches;
    query.addEventListener("change", (e) => {
      this.compact = e.matches;
      this.sidebarOpen = false;
    });
    if (isWindows) {
      const win = tauriWindow();
      if (win) {
        const sync = () => {
          void win
            .isMaximized()
            .then((m) => (this.maximized = m))
            .catch(() => {});
        };
        sync();
        void win.onResized(sync).catch(() => {});
      }
    }
  }

  /** Opens Settings on `pane`, or where it was last left; shows `pane` when it's already open. */
  openSettings(pane?: SettingsPane) {
    this.sidebarOpen = false;
    this.settings = pane ?? this.#lastPane;
    this.#lastPane = this.settings;
  }

  closeSettings() {
    this.settings = null;
  }

  minimizeWindow() {
    void tauriWindow()
      ?.minimize()
      .catch(() => {});
  }

  toggleMaximizeWindow() {
    const win = tauriWindow();
    if (!win) return;
    void win
      .toggleMaximize()
      .then(() => win.isMaximized())
      .then((m) => (this.maximized = m))
      .catch(() => {});
  }

  closeWindow() {
    void tauriWindow()
      ?.close()
      .catch(() => {});
  }
}

export const shell = new Shell();
