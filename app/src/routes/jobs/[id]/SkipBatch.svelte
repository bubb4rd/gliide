<!--
  Multiple skills left out in one chat turn because your resume doesn't show them: pick which ones you have (one by
  one, Shift-click a range, Select all, or blanket every skill at one entry) and send them all back in a single call,
  or leave all of them out with None of these.
-->
<script lang="ts">
  import ArrowUp from "@lucide/svelte/icons/arrow-up";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { Button, Checkbox, Icon, Menu } from "$lib/ui";
  import type { TurnSkip } from "./thread";

  export interface SkipBatchItem {
    skip: TurnSkip;
    index: number;
  }

  export interface AtOption {
    value: string;
    label: string;
    meta?: string;
  }

  export interface BatchChoice {
    index: number;
    yes: boolean;
    entry: string;
  }

  interface Props {
    items: SkipBatchItem[];
    atOptions: AtOption[];
    nowhere: string;
    ready: boolean;
    busy: boolean;
    hasTargets: boolean;
    onsubmit: (choices: BatchChoice[]) => Promise<unknown>;
  }

  let { items, atOptions, nowhere, ready, busy, hasTargets, onsubmit }: Props = $props();

  let choices = $state<Record<number, { checked: boolean; at: string }>>({});
  let submitting = $state(false);
  let lastClicked: number | null = null;

  const choiceOf = (index: number) => choices[index] ?? { checked: false, at: nowhere };
  const selected = $derived(items.filter(({ index }) => choiceOf(index).checked));
  const allChecked = $derived(items.length > 0 && selected.length === items.length);
  const someChecked = $derived(selected.length > 0 && selected.length < items.length);

  const bulkLabel = $derived(
    selected.length === 0
      ? "Yes to all, at…"
      : selected.length === items.length
        ? "Set all at…"
        : `Set ${selected.length} at…`,
  );

  const placeLabel = (entry: string) => atOptions.find((o) => o.value === entry)?.label ?? "Not on my resume";

  function toggle(index: number, checked: boolean) {
    choices[index] = { ...choiceOf(index), checked };
  }

  function onRowClick(pos: number, e: MouseEvent) {
    if (e.shiftKey && lastClicked !== null && lastClicked !== pos) {
      const next = !choiceOf(items[pos].index).checked;
      const [from, to] = pos < lastClicked ? [pos, lastClicked] : [lastClicked, pos];
      for (let k = from; k <= to; k++) {
        const idx = items[k].index;
        choices[idx] = { ...choiceOf(idx), checked: next };
      }
      e.preventDefault();
    }
    lastClicked = pos;
  }

  function toggleAll(checked: boolean) {
    for (const { index } of items) {
      choices[index] = { ...choiceOf(index), checked };
    }
  }

  function pickAt(index: number, entry: string) {
    choices[index] = { checked: true, at: entry };
  }

  function applyBulk(entry: string | null) {
    const place = entry ?? nowhere;
    // When nothing is checked yet, blanketing checks every skill at this place; otherwise it updates the checked ones.
    const targets = selected.length ? selected : items;
    for (const { index } of targets) {
      choices[index] = { checked: true, at: place };
    }
  }

  async function submit() {
    if (!ready || busy || submitting || !selected.length || !hasTargets) return;
    submitting = true;
    try {
      await onsubmit(
        items.map(({ index }) => {
          const c = choiceOf(index);
          return { index, yes: c.checked, entry: c.checked ? c.at : nowhere };
        }),
      );
    } finally {
      submitting = false;
    }
  }

  async function declineAll() {
    if (!ready || submitting) return;
    submitting = true;
    try {
      await onsubmit(items.map(({ index }) => ({ index, yes: false, entry: nowhere })));
    } finally {
      submitting = false;
    }
  }
</script>

<section class="batch" aria-label="{items.length} skills not on your resume">
  <header class="head">
    <Icon icon={TriangleAlert} weight="medium" />
    <div class="head__text">
      <p class="head__title"><span class="num">{items.length}</span> skills not on your resume</p>
      <p class="head__sub">Check the ones you have and where you used them.</p>
    </div>
  </header>

  <div class="bulk">
    <label class="bulk__all">
      <Checkbox
        checked={allChecked}
        mixed={someChecked}
        label="Select all skills"
        disabled={!ready || busy || submitting}
        onchange={toggleAll}
      />
      <span class={["bulk__count", "num", selected.length > 0 && "bulk__count--on"]}>
        {#if selected.length}{selected.length} of {items.length} selected{:else}Select all{/if}
      </span>
    </label>
    <Menu
      value={null as string | null}
      options={atOptions}
      label={selected.length ? `Where you used the ${selected.length} selected skills` : "Where you used all skills"}
      size="sm"
      placement="bottom-end"
      disabled={!ready || busy || submitting || !hasTargets}
      onchange={applyBulk}
    >
      {#snippet trigger()}{bulkLabel}{/snippet}
    </Menu>
  </div>

  <div class="rows">
    {#each items as { skip, index }, pos (index)}
      {@const c = choiceOf(index)}
      <div class="item">
        <label class="item__pick">
          <Checkbox
            checked={c.checked}
            label="I have {skip.term} experience"
            disabled={!ready || busy || submitting}
            onclick={(e) => onRowClick(pos, e)}
            onchange={(on) => toggle(index, on)}
          />
          <span class="item__text">
            <span class="item__what">{skip.what}</span>
            {#if skip.why}<span class="item__why">{skip.why}</span>{/if}
          </span>
        </label>
        <Menu
          value={c.checked ? c.at : null}
          options={atOptions}
          label="Where you have {skip.term} experience"
          size="sm"
          variant={c.checked ? "default" : "ghost"}
          placement="bottom-end"
          disabled={!ready || busy || submitting || !hasTargets}
          onchange={(entry) => pickAt(index, entry ?? nowhere)}
        >
          {#snippet trigger()}
            {#if c.checked}
              <span class="item__place">{placeLabel(c.at)}</span>
            {:else}
              At…
            {/if}
          {/snippet}
        </Menu>
      </div>
    {/each}
  </div>

  <footer class="foot">
    <Button variant="ghost" size="sm" disabled={!ready || submitting} onclick={declineAll}>None of these</Button>
    <Button
      size="sm"
      icon={ArrowUp}
      disabled={!ready || busy || submitting || !selected.length || !hasTargets}
      onclick={submit}
    >
      {#if !selected.length}
        Ask again
      {:else if selected.length === items.length}
        Ask again with all <span class="num">{items.length}</span>
      {:else}
        Ask again with <span class="num">{selected.length}</span>
      {/if}
    </Button>
  </footer>
</section>

<style>
  .batch {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    border-radius: var(--radius-lg);
    border: 1px solid transparent;
    background: var(--warn-soft);
  }

  .head {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr);
    gap: var(--space-2);
    padding: var(--space-2-5) var(--space-3);
  }
  .head > :global(.icon) {
    margin-top: 2px;
    color: var(--warn);
  }
  .head__text p {
    margin: 0;
    text-wrap: pretty;
  }
  .head__title {
    font-weight: var(--weight-medium);
    color: var(--ink);
  }
  .head__sub {
    margin-top: var(--space-0-5);
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-2);
  }

  .bulk {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    box-shadow: inset 0 1px 0 var(--line);
  }
  .bulk__all {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    cursor: default;
    user-select: none;
  }
  .bulk__count {
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-2);
  }
  .bulk__count--on {
    font-weight: var(--weight-medium);
    color: var(--ink);
  }

  .rows {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .item {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    box-shadow: inset 0 1px 0 var(--line);
    transition-property: background-color;
    transition-duration: var(--dur-instant);
    transition-timing-function: var(--ease-out);
  }
  @media (hover: hover) {
    .item:hover {
      background: var(--hover);
    }
  }
  .item__pick {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr);
    align-items: start;
    gap: var(--space-2);
    flex: 1;
    min-width: 0;
    cursor: default;
  }
  .item__pick > :global(.check) {
    margin-top: 2px;
  }
  .item__text {
    display: grid;
    gap: var(--space-0-5);
    min-width: 0;
  }
  .item__what {
    font-weight: var(--weight-medium);
    color: var(--ink);
    overflow-wrap: anywhere;
    text-wrap: pretty;
  }
  .item__why {
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-2);
    text-wrap: pretty;
  }
  .item__place {
    max-width: 16ch;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    box-shadow: inset 0 1px 0 var(--line);
  }
  .foot > :global(.btn--ghost) {
    margin-inline-start: calc(var(--space-2) * -1);
  }
</style>
