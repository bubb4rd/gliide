<!--
  One workspace action the Home agent proposed: a reviewable card across the experience bank, master resumes,
  applications/rounds, stories, and navigation. Mirrors DiffCard's Paper & Ink rhythm and keyboard ergonomics:
  A accepts, X rejects, T or ⏎ opens inline Tweak, U undoes an accepted card, ↑↓ moves between cards, Esc returns
  to the composer.
-->
<script lang="ts">
  import { onDestroy } from "svelte";
  import Archive from "@lucide/svelte/icons/archive";
  import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
  import BookOpen from "@lucide/svelte/icons/book-open";
  import Briefcase from "@lucide/svelte/icons/briefcase";
  import Check from "@lucide/svelte/icons/check";
  import Copy from "@lucide/svelte/icons/copy";
  import FileText from "@lucide/svelte/icons/file-text";
  import Info from "@lucide/svelte/icons/info";
  import Pencil from "@lucide/svelte/icons/pencil";
  import Undo2 from "@lucide/svelte/icons/undo-2";
  import UserRound from "@lucide/svelte/icons/user-round";
  import X from "@lucide/svelte/icons/x";
  import type { HomeActionCard, HomeActionDomain, HomeActionPatch } from "$lib/api";
  import Button from "./Button.svelte";
  import Icon from "./Icon.svelte";
  import Input from "./Input.svelte";
  import Textarea from "./Textarea.svelte";

  interface Props {
    card: HomeActionCard;
    /** False while another action or turn is in flight. */
    ready?: boolean;
    onaccept?: () => unknown;
    onreject?: () => unknown;
    ontweak?: (patch: HomeActionPatch) => unknown;
    onundo?: () => unknown;
    oncopy?: (text: string) => unknown;
    onopen?: (route: string) => unknown;
    onmove?: (from: HTMLElement, by: 1 | -1) => void;
    onescape?: () => void;
  }

  let {
    card,
    ready = true,
    onaccept,
    onreject,
    ontweak,
    onundo,
    oncopy,
    onopen,
    onmove,
    onescape,
  }: Props = $props();

  const DOMAIN_ICONS: Record<HomeActionDomain, typeof Archive> = {
    bank: Archive,
    master: FileText,
    jobs: Briefcase,
    stories: BookOpen,
    profile: UserRound,
    navigation: ArrowUpRight,
  };

  const STATES = {
    pending: "waiting on you",
    accepted: "accepted",
    rejected: "rejected",
    undone: "undone",
  } as const;

  let editing = $state(false);
  let expanded = $state(false);
  let copied = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  let focused = $state(false);
  let hovered = $state(false);
  let ringed = $state(false);
  let keyed = false;
  let el = $state<HTMLElement>();

  // Editable draft fields while `editing` is true.
  let draftTitle = $state("");
  let draftSubtitle = $state("");
  let draftPlace = $state("");
  let draftDates = $state("");
  let draftUrl = $state("");
  let draftText = $state("");
  let draftItems = $state("");

  const lit = $derived(focused || hovered);
  const isProfile = $derived(card.domain === "profile");
  const canCopy = $derived(!!card.copyText && !!oncopy);
  const canTweak = $derived(card.state === "pending" && card.tweakable && !!card.editable && !!ontweak);

  function copyText() {
    if (!card.copyText || !oncopy) return;
    void oncopy(card.copyText);
    copied = true;
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => {
      copied = false;
    }, 1600);
  }

  onDestroy(() => clearTimeout(copiedTimer));

  function startTweak() {
    if (!canTweak || !ready || !card.editable) return;
    draftTitle = card.editable.title ?? "";
    draftSubtitle = card.editable.subtitle ?? "";
    draftPlace = card.editable.place ?? "";
    draftDates = card.editable.dates ?? "";
    draftUrl = card.editable.url ?? "";
    draftText = card.editable.text ?? "";
    draftItems = card.editable.items ? card.editable.items.join("\n") : "";
    editing = true;
  }

  function stopTweak() {
    editing = false;
    el?.focus();
  }

  function saveTweak() {
    if (!card.editable || !ontweak) return stopTweak();
    const patch: HomeActionPatch = {
      title: card.editable.title !== null ? draftTitle.trim() : null,
      subtitle: card.editable.subtitle !== null ? draftSubtitle.trim() : null,
      place: card.editable.place !== null ? draftPlace.trim() : null,
      dates: card.editable.dates !== null ? draftDates.trim() : null,
      url: card.editable.url !== null ? draftUrl.trim() : null,
      text: card.editable.text !== null ? draftText.trim() : null,
      items:
        card.editable.items !== null
          ? draftItems
              .split("\n")
              .map((s) => s.trim())
              .filter(Boolean)
          : null,
      removeItems: null,
      tags: null,
    };
    editing = false;
    el?.focus();
    void ontweak(patch);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.isComposing || e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === "Tab") return e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (editing) return stopTweak();
      return onescape?.();
    }
    if (e.target !== e.currentTarget) return;
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const pending = card.state === "pending" && ready;
    const handlers: Record<string, (() => unknown) | false | undefined> = {
      ArrowDown: onmove && (() => onmove(el!, 1)),
      ArrowUp: onmove && (() => onmove(el!, -1)),
      c: canCopy && copyText,
      a: pending && onaccept,
      x: pending && onreject,
      t: pending && canTweak && startTweak,
      Enter: pending && canTweak && startTweak,
      u: card.state === "accepted" && card.undoable && ready && onundo,
    };
    const handle = handlers[key];
    if (!handle) return;
    e.preventDefault();
    e.stopPropagation();
    void handle();
  }
</script>

<svelte:window onkeydowncapture={() => (keyed = true)} onpointerdowncapture={() => (keyed = false)} />

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<section
  bind:this={el}
  class={["ac", `ac--${card.state}`, card.destructive && card.state === "pending" && "ac--destructive", ringed && "ac--ring"]}
  data-card
  tabindex="0"
  aria-label="Action {card.index}, {card.breadcrumb}, {card.title}, {isProfile && card.state === 'accepted' ? 'done' : isProfile && card.state === 'rejected' ? 'dismissed' : STATES[card.state]}"
  {onkeydown}
  onfocusin={(e) => {
    focused = true;
    ringed = e.target === el && keyed;
  }}
  onfocusout={(e) => {
    focused = el?.contains(e.relatedTarget as Node) ?? false;
    ringed = false;
  }}
  onpointerenter={(e) => e.pointerType === "mouse" && (hovered = true)}
  onpointerleave={() => (hovered = false)}
>
  <header class="head">
    <span class="n num" aria-hidden="true">{card.index}</span>
    <span class="domain-icon" aria-hidden="true"><Icon icon={DOMAIN_ICONS[card.domain]} size={14} /></span>
    <span class="crumb">{card.breadcrumb}</span>

    {#if card.state === "accepted"}
      <span class="state state--ok"><Icon icon={Check} size={14} weight="medium" />{isProfile ? "Done" : "Accepted"}</span>
      {#if card.lines.length}
        <Button variant="ghost" size="sm" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
          {expanded ? "Hide" : "Details"}
        </Button>
      {/if}
      {#if canCopy && expanded}
        <Button variant="ghost" size="sm" onclick={copyText}>
          <span class="swap-icon" aria-hidden="true">
            <span class={["swap-icon__layer", !copied && "swap-icon__layer--on"]}><Icon icon={Copy} size={14} weight="medium" /></span>
            <span class={["swap-icon__layer", copied && "swap-icon__layer--on"]}><Icon icon={Check} size={14} weight="medium" /></span>
          </span>
          {copied ? "Copied" : "Copy"}
        </Button>
      {/if}
      {#if card.route && onopen}
        <Button variant="ghost" size="sm" icon={ArrowUpRight} onclick={() => onopen!(card.route!)}>Open</Button>
      {/if}
      {#if card.undoable && onundo}
        <Button
          variant="ghost"
          size="sm"
          icon={Undo2}
          kbd={lit ? "U" : undefined}
          disabled={!ready}
          onclick={() => onundo!()}>Undo</Button
        >
      {/if}
    {:else if card.state === "rejected"}
      <span class="state">{isProfile ? "Dismissed" : "Rejected"}</span>
    {:else if card.state === "undone"}
      <span class="state">Undone</span>
    {/if}
  </header>

  {#if card.state === "pending" || (card.state === "accepted" && (expanded || card.resultNote))}
    <div class="body">
      <p class="ac-title">{card.title}</p>

      {#if card.resultNote && card.state === "accepted"}
        <p class="note meta">{card.resultNote}</p>
      {/if}

      {#if editing && card.editable}
        <div class="tweak-form">
          {#if card.editable.title !== null}
            <label class="field">
              <span class="label">Title</span>
              <Input
                bind:value={draftTitle}
                {@attach (f: HTMLInputElement) => f.focus()}
                onkeydown={(e) => {
                  e.stopPropagation();
                  if (e.key === "Escape") stopTweak();
                  else if (e.key === "Enter" && !e.isComposing) {
                    e.preventDefault();
                    saveTweak();
                  }
                }}
              />
            </label>
          {/if}
          {#if card.editable.subtitle !== null}
            <label class="field">
              <span class="label">Subtitle / Issuer</span>
              <Input bind:value={draftSubtitle} onkeydown={(e) => e.stopPropagation()} />
            </label>
          {/if}
          <div class="field-row">
            {#if card.editable.dates !== null}
              <label class="field">
                <span class="label">Dates</span>
                <Input bind:value={draftDates} onkeydown={(e) => e.stopPropagation()} />
              </label>
            {/if}
            {#if card.editable.place !== null}
              <label class="field">
                <span class="label">Location</span>
                <Input bind:value={draftPlace} onkeydown={(e) => e.stopPropagation()} />
              </label>
            {/if}
          </div>
          {#if card.editable.url !== null}
            <label class="field">
              <span class="label">Link</span>
              <Input type="url" bind:value={draftUrl} onkeydown={(e) => e.stopPropagation()} />
            </label>
          {/if}
          {#if card.editable.text !== null}
            <label class="field">
              <span class="label">Text</span>
              <Textarea
                size="lg"
                bind:value={draftText}
                onkeydown={(e) => {
                  e.stopPropagation();
                  if (e.key === "Escape") stopTweak();
                  else if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
                    e.preventDefault();
                    saveTweak();
                  }
                }}
              />
            </label>
          {/if}
          {#if card.editable.items !== null}
            <label class="field">
              <span class="label">Items (one per line)</span>
              <Textarea bind:value={draftItems} onkeydown={(e) => e.stopPropagation()} />
            </label>
          {/if}
        </div>
      {:else if card.state === "pending" || expanded}
        {#each card.lines as line, idx (idx)}
          <div class={["line", `line--${line.kind}`]}>
            <span class="sign" aria-hidden="true">
              {#if line.kind === "add"}+{:else if line.kind === "remove"}−{:else}·{/if}
            </span>
            <span class="text">
              {#if line.label}<span class="line-label">{line.label}:</span>{/if}
              {line.text}
            </span>
          </div>
        {/each}

        {#if card.why && card.state === "pending"}
          <p class="why meta"><Icon icon={Info} size={14} /><span>{card.why}</span></p>
        {/if}
      {/if}
    </div>
  {/if}

  {#if card.state === "pending"}
    <footer class="foot">
      {#if editing}
        <Button size="sm" variant="primary" icon={Check} kbd="⏎" onclick={saveTweak}>Save</Button>
        <Button variant="ghost" size="sm" kbd="Esc" onclick={stopTweak}>Cancel</Button>
      {:else if isProfile}
        {#if canCopy}
          <Button
            size="sm"
            variant="default"
            kbd={lit ? "C" : undefined}
            onclick={copyText}
          >
            <span class="swap-icon" aria-hidden="true">
              <span class={["swap-icon__layer", !copied && "swap-icon__layer--on"]}><Icon icon={Copy} size={14} weight="medium" /></span>
              <span class={["swap-icon__layer", copied && "swap-icon__layer--on"]}><Icon icon={Check} size={14} weight="medium" /></span>
            </span>
            {copied ? "Copied" : "Copy"}
          </Button>
        {/if}
        <Button
          size="sm"
          variant={canCopy ? "ghost" : "default"}
          icon={Check}
          kbd={lit ? "A" : undefined}
          disabled={!ready || !onaccept}
          onclick={() => onaccept?.()}
        >
          Mark done
        </Button>
        <Button
          variant="ghost"
          size="sm"
          icon={X}
          kbd={lit ? "X" : undefined}
          disabled={!ready || !onreject}
          onclick={() => onreject?.()}
        >
          Dismiss
        </Button>
        {#if canTweak}
          <Button
            variant="ghost"
            size="sm"
            icon={Pencil}
            kbd={lit ? "T" : undefined}
            disabled={!ready}
            onclick={startTweak}
          >
            Tweak
          </Button>
        {/if}
      {:else}
        <Button
          size="sm"
          variant={card.destructive ? "danger" : "default"}
          icon={Check}
          kbd={lit ? "A" : undefined}
          disabled={!ready || !onaccept}
          onclick={() => onaccept?.()}
        >
          Accept
        </Button>
        <Button
          variant="ghost"
          size="sm"
          icon={X}
          kbd={lit ? "X" : undefined}
          disabled={!ready || !onreject}
          onclick={() => onreject?.()}
        >
          Reject
        </Button>
        {#if canTweak}
          <Button
            variant="ghost"
            size="sm"
            icon={Pencil}
            kbd={lit ? "T" : undefined}
            disabled={!ready}
            onclick={startTweak}
          >
            Tweak
          </Button>
        {/if}
      {/if}
      <span class="meta waiting">{isProfile ? (canCopy ? "Copy to profile" : "Update on profile") : "Waiting on you"}</span>
    </footer>
  {/if}
</section>

<style>
  .ac {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    min-width: 0;
    border-radius: var(--radius-lg);
    border: 1px solid transparent;
    background: var(--surface);
    box-shadow: var(--shadow-border);
    outline: none;
  }
  .ac--ring {
    box-shadow: var(--shadow-border), var(--focus-ring);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    min-height: 36px;
    padding: var(--space-1) var(--space-2) var(--space-1) var(--space-3);
  }
  .n {
    display: inline-grid;
    flex: none;
    place-items: center;
    min-width: 18px;
    height: 18px;
    padding-inline: var(--space-1);
    border-radius: var(--radius-xs);
    border: 1px solid transparent;
    font: var(--weight-semibold) var(--text-xs) / 1 var(--font-ui);
    color: var(--on-accent);
    background: var(--accent);
  }
  .ac--destructive .n {
    background: var(--danger);
  }
  .ac--accepted .n {
    border-color: var(--line-strong);
    color: var(--ink-2);
    background: var(--sunken);
  }
  .ac--rejected .n,
  .ac--undone .n {
    border-color: var(--line-strong);
    color: var(--ink-3);
    background: transparent;
  }
  .domain-icon {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
  }
  .crumb {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: var(--weight-medium);
    color: var(--ink-2);
  }
  .ac--rejected .crumb,
  .ac--undone .crumb {
    color: var(--ink-3);
  }
  .state {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: var(--space-1);
    padding-inline-end: var(--space-1);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    color: var(--ink-3);
  }
  .state--ok {
    color: var(--gain-text);
  }

  .body {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-1-5);
    padding: 0 var(--space-3) var(--space-3);
  }
  .ac-title {
    margin: 0;
    font-weight: var(--weight-medium);
    color: var(--ink);
    text-wrap: pretty;
  }
  .note {
    margin: 0;
  }
  .line {
    display: grid;
    grid-template-columns: 14px minmax(0, 1fr);
    gap: var(--space-1-5);
    margin: 0;
    font-size: var(--text-md);
    line-height: var(--leading-md);
    letter-spacing: var(--tracking-md);
    text-wrap: pretty;
    overflow-wrap: anywhere;
    color: var(--ink);
  }
  .sign {
    font-weight: var(--weight-medium);
    text-align: center;
    color: var(--ink-4);
  }
  .ac--accepted .line--add .sign {
    color: var(--gain-text);
  }
  .line--remove .sign {
    color: var(--danger);
  }
  .line--remove .text {
    color: var(--ink-3);
    text-decoration-line: line-through;
    text-decoration-color: var(--ink-4);
  }
  .line--context {
    color: var(--ink-2);
  }
  .line-label {
    margin-inline-end: var(--space-1);
    font-weight: var(--weight-medium);
    color: var(--ink-3);
  }
  .why {
    display: flex;
    align-items: flex-start;
    gap: var(--space-1-5);
    margin: 0;
    padding-top: var(--space-0-5);
    text-wrap: pretty;
  }
  .why :global(.icon) {
    flex: none;
    margin-top: 1px;
    color: var(--ink-4);
  }

  .tweak-form {
    display: grid;
    gap: var(--space-2);
    padding-top: var(--space-1);
  }
  .field-row {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: var(--space-2);
  }
  .field {
    display: grid;
    gap: var(--space-1);
    min-width: 0;
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
    border-top: 1px solid var(--line);
  }
  .waiting {
    margin-inline-start: auto;
    padding-inline-end: var(--space-1);
  }

  .swap-icon {
    position: relative;
    display: inline-grid;
    place-items: center;
    width: 14px;
    height: 14px;
    margin-inline-start: -2px;
  }
  .swap-icon__layer {
    grid-area: 1 / 1;
    display: inline-flex;
    opacity: 0;
    transition: opacity var(--dur-base) var(--ease-emphasized);
  }
  .swap-icon__layer--on {
    opacity: 1;
  }
  @media (prefers-reduced-motion: no-preference) {
    .swap-icon__layer {
      scale: 0.25;
      filter: blur(4px);
      transition:
        opacity var(--dur-base) var(--ease-emphasized),
        scale var(--dur-base) var(--ease-emphasized),
        filter var(--dur-base) var(--ease-emphasized);
    }
    .swap-icon__layer--on {
      scale: 1;
      filter: blur(0px);
    }
  }
</style>
