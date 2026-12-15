<!--
  Home empty-state landing canvas (Paper & Ink): serif greeting, airy composer, and 3 compact starter chips.
  When a backdrop is chosen in Settings → Appearance, it paints behind the toolbar and top of the canvas with
  translucent surfaces over it.
-->
<script lang="ts">
  import Award from "@lucide/svelte/icons/award";
  import FileText from "@lucide/svelte/icons/file-text";
  import Layers from "@lucide/svelte/icons/layers";
  import type { HomeMention } from "$lib/api";
  import { app } from "$lib/stores/app.svelte";
  import { Backdrop, Icon, type BackdropName } from "$lib/ui";
  import HomeComposer from "./HomeComposer.svelte";

  interface Props {
    backdrop?: BackdropName | null;
    onsend: (message: string, mentions: HomeMention[]) => unknown;
    onscrolled?: (scrolled: boolean) => void;
  }

  let { backdrop = null, onsend, onscrolled }: Props = $props();

  let composer = $state<HomeComposer>();

  interface Starter {
    icon: typeof Award;
    title: string;
    prompt: string;
  }

  const STARTERS: Starter[] = [
    {
      icon: Award,
      title: "Add a certification",
      prompt:
        "Add my AWS Certified Solutions Architect – Associate (Mar 2026) to my experience bank and show it on my resume below Education.",
    },
    {
      icon: Layers,
      title: "Update skills & experience",
      prompt: "Add Docker, Kubernetes, and Terraform to my experience bank skills.",
    },
    {
      icon: FileText,
      title: "Edit a master resume",
      prompt: "Create a clean 1-page master resume focused on backend and distributed systems.",
    },
  ];

  function firstName(full: string): string {
    const nick = full.match(/\(([^)]+)\)/)?.[1]?.trim();
    return nick || full.trim().split(/\s+/)[0] || "";
  }
  const name = $derived(app.library?.bank ? firstName(app.library.bank.name) : "");
</script>

<div class={["landing", backdrop && "landing--under"]}>
  {#if backdrop}<Backdrop name={backdrop} />{/if}

  <div class="body" onscroll={(e) => onscrolled?.(e.currentTarget.scrollTop > 0)}>
    <div class="center enter">
      <h1 class="headline hero-title">What can I help with{name ? `, ${name}` : ""}?</h1>

      <HomeComposer bind:this={composer} prominent {onsend} />

      <div class="starters" role="list" aria-label="Suggested tasks">
        {#each STARTERS as s (s.title)}
          <button type="button" class="starter" onclick={() => composer?.prefill(s.prompt)}>
            <span class="starter__icon" aria-hidden="true"><Icon icon={s.icon} size={14} weight="medium" /></span>
            <span class="starter__title">{s.title}</span>
          </button>
        {/each}
      </div>
    </div>
  </div>
</div>

<style>
  .landing {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  /* Starts under the toolbar so the Backdrop paints uninterrupted behind the toolbar and canvas. */
  .landing--under {
    padding-block-start: var(--toolbar-height);
  }
  .landing--under :global(.composer),
  .landing--under .starter {
    background: color-mix(in oklab, var(--surface) var(--backdrop-card), transparent);
  }

  .body {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
    display: grid;
    place-items: center;
    padding: var(--space-8) var(--space-6) var(--space-12);
  }
  .center {
    position: relative;
    display: grid;
    gap: var(--space-5);
    width: 100%;
    max-width: 680px;
  }
  .hero-title {
    margin: 0;
    text-align: center;
  }

  .starters {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--space-2);
  }
  .starter {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
    height: var(--control-md);
    padding: 0 var(--space-3) 0 var(--space-2-5);
    border: 1px solid transparent;
    border-radius: var(--radius-full);
    background: var(--surface);
    box-shadow: var(--shadow-border);
    color: var(--ink-2);
    font: inherit;
    font-weight: var(--weight-medium);
    cursor: default;
    -webkit-tap-highlight-color: transparent;
    transition:
      background-color var(--dur-instant) var(--ease-out),
      color var(--dur-instant) var(--ease-out),
      box-shadow var(--dur-instant) var(--ease-out);
  }
  .starter:focus-visible {
    outline: none;
    box-shadow: var(--shadow-border), var(--focus-ring);
  }
  @media (hover: hover) {
    .starter:hover {
      background: var(--hover);
      color: var(--ink);
      box-shadow: var(--shadow-border-hover);
    }
    .starter:hover .starter__icon {
      color: var(--ink-2);
    }
  }
  @media (prefers-reduced-motion: no-preference) {
    .starter:not(:disabled):active {
      scale: var(--press-scale);
      transition: scale var(--dur-fast) var(--ease-out);
    }
  }
  .starter__icon {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
    transition: color var(--dur-instant) var(--ease-out);
  }
  .starter__title {
    white-space: nowrap;
  }
</style>
