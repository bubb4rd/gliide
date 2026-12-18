<!--
  WindowControls: minimize, maximize/restore, and close for a frameless Windows titlebar (DESIGN.md Layout).
  Quiet ghost buttons matching the toolbar's 28px control rhythm; Close shifts to the danger wash on hover.
  `surface` wraps them in a concentric `--surface` tray when they sit over an unveiled picture (`Startup`).
-->
<script lang="ts">
  import Copy from "@lucide/svelte/icons/copy";
  import Minus from "@lucide/svelte/icons/minus";
  import Square from "@lucide/svelte/icons/square";
  import X from "@lucide/svelte/icons/x";
  import Icon from "./Icon.svelte";
  import { tip } from "./tip.svelte";

  interface Props {
    /** Window is currently maximized: switches the middle control to Restore. */
    maximized?: boolean;
    /** Adds a `--surface` tray behind the buttons when placed over an unveiled picture. */
    surface?: boolean;
    onminimize?: () => void;
    ontogglemaximize?: () => void;
    onclose?: () => void;
  }

  let {
    maximized = false,
    surface = false,
    onminimize,
    ontogglemaximize,
    onclose,
  }: Props = $props();
</script>

<div class={["wc", surface && "wc--surface"]} role="group" aria-label="Window controls" data-tauri-drag-region="false">
  <button
    type="button"
    class="wc__btn"
    aria-label="Minimize"
    onclick={onminimize}
    {@attach tip("Minimize")}
  >
    <Icon icon={Minus} size={14} weight="regular" />
  </button>
  <button
    type="button"
    class="wc__btn"
    aria-label={maximized ? "Restore" : "Maximize"}
    onclick={ontogglemaximize}
    {@attach tip(maximized ? "Restore" : "Maximize")}
  >
    <Icon icon={maximized ? Copy : Square} size={12} weight="regular" />
  </button>
  <button
    type="button"
    class="wc__btn wc__btn--close"
    aria-label="Close"
    onclick={onclose}
    {@attach tip("Close")}
  >
    <Icon icon={X} size={14} weight="regular" />
  </button>
</div>

<style>
  .wc {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: var(--space-0-5);
    user-select: none;
  }
  /* Concentric tray (6px button + 2px padding = 8px --radius-md) over unveiled pictures. */
  .wc--surface {
    padding: var(--space-0-5);
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    background: var(--surface);
    box-shadow: var(--shadow-border);
  }
  .wc__btn {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: var(--control-md);
    height: var(--control-md);
    padding: 0;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--ink-3);
    cursor: default;
    user-select: none;
    transition-property: scale, background-color, color;
    transition-duration: var(--dur-fast);
    transition-timing-function: var(--ease-out);
  }
  .wc__btn:focus-visible {
    outline: none;
    box-shadow: var(--focus-ring);
  }
  .wc__btn:active {
    background: var(--pressed);
    color: var(--ink);
  }
  .wc__btn--close:active {
    background: var(--danger-soft);
    color: var(--danger);
  }
  @media (prefers-reduced-motion: no-preference) {
    .wc__btn:not(:disabled):active {
      scale: var(--press-scale);
    }
  }
  @media (hover: hover) {
    .wc__btn:hover {
      background: var(--hover);
      color: var(--ink);
    }
    .wc__btn--close:hover {
      background: var(--danger-soft);
      color: var(--danger);
    }
  }
</style>
