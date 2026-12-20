<!--
  ReleaseNotes: a release's notes as a changelog. The version (16/24 500) and the day it was published (meta, ink 3)
  over its changes. Supports both GitHub release Markdown (section headings, bulleted/numbered lists, bold/italic,
  inline & fenced code, links, bare URLs, blockquotes, dropping a redundant leading "What's new" title) and plain-text
  notes (each line when there are several, else each sentence). A list item that opens with a bold lead (`**Lead:** …`)
  or a short lead before a colon ("See what your model calls cost: Settings → Usage shows…") renders as a title (500,
  ink) over the rest (ink 2). All blocks and inline tokens wrap within their container (`minmax(0, 1fr)` +
  `overflow-wrap: anywhere`) so long filenames or URLs never clip or trigger horizontal scroll. Without a version, the
  notes alone (Settings → About, under where updates stand). `limit` folds to the first `limit` entries (the rest
  hidden, for a toggle elsewhere that names the container by `id`: `WhatsNew`).
-->
<script module lang="ts">
  export { parseReleaseNotes, releaseChangeCount } from "./releaseNotes";
</script>

<script lang="ts">
  import { parseReleaseNotes, type InlineNode } from "./releaseNotes";
  import { tip } from "./tip.svelte";

  interface Props {
    notes: string;
    /** The release's version; without it, the notes alone. */
    version?: string | null;
    /** When it was published (RFC 3339). */
    date?: string | null;
    /** Show only the first this many entries; the rest stay in the DOM, hidden. */
    limit?: number | null;
    /** Container id, for the toggle that unfolds it (`aria-controls`). */
    id?: string;
    /** Opens an inline link (e.g. via Tauri opener); without it, opens in a new tab. */
    onlink?: (url: string) => void;
  }

  let { notes, version = null, date = null, limit = null, id, onlink }: Props = $props();

  const parsed = $derived(parseReleaseNotes(notes));
  const day = $derived(
    date ? new Date(date).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" }) : null,
  );

  function clickLink(e: MouseEvent, href: string) {
    if (!onlink) return;
    e.preventDefault();
    onlink(href);
  }
</script>

{#snippet inline(nodes: InlineNode[])}
  {#each nodes as node, idx (idx)}
    {#if node.kind === "text"}
      {node.text}
    {:else if node.kind === "code"}
      <code class="md-code">{node.text}</code>
    {:else if node.kind === "strong"}
      <strong class="md-strong">{@render inline(node.children)}</strong>
    {:else if node.kind === "em"}
      <em>{@render inline(node.children)}</em>
    {:else if node.kind === "del"}
      <del class="md-del">{@render inline(node.children)}</del>
    {:else if node.kind === "link"}
      <a
        class="md-link"
        href={node.href}
        target="_blank"
        rel="noopener noreferrer"
        {@attach tip(node.href)}
        onclick={(e) => clickLink(e, node.href)}>{@render inline(node.children)}</a
      >
    {/if}
  {/each}
{/snippet}

<div class="release">
  {#if version}
    <header class="head">
      <h3 class="version num">gliide {version}</h3>
      {#if day && date}<time class="meta num" datetime={date}>{day}</time>{/if}
    </header>
  {/if}
  <div class="blocks" {id}>
    {#each parsed.blocks as block, bi (bi)}
      {#if block.kind === "heading"}
        <p class="label heading" hidden={limit !== null && block.firstIndex >= limit}>
          {@render inline(block.text)}
        </p>
      {:else if block.kind === "list"}
        {@const anyVisible = limit === null || block.items.some((item) => item.index < limit)}
        <ul class="changes" hidden={!anyVisible}>
          {#each block.items as change (change.index)}
            <li hidden={limit !== null && change.index >= limit}>
              {#if change.lead}<span class="lead">{@render inline(change.lead)}</span>{/if}
              <span class="text">{@render inline(change.body)}</span>
            </li>
          {/each}
        </ul>
      {:else if block.kind === "paragraph"}
        <p class="para" hidden={limit !== null && block.index >= limit}>
          {@render inline(block.content)}
        </p>
      {:else if block.kind === "quote"}
        <blockquote class="md-quote" hidden={limit !== null && block.index >= limit}>
          {@render inline(block.content)}
        </blockquote>
      {:else if block.kind === "code"}
        <pre class="md-pre" hidden={limit !== null && block.index >= limit}><code>{block.text}</code></pre>
      {/if}
    {/each}
  </div>
</div>

<style>
  .release {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-3);
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-3);
    min-width: 0;
  }
  .version {
    margin: 0;
    font-size: var(--text-lg);
    line-height: var(--leading-lg);
    letter-spacing: var(--tracking-lg);
    font-weight: var(--weight-medium);
  }
  time {
    flex: none;
    color: var(--ink-3);
  }
  .blocks {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-2-5);
    min-width: 0;
  }
  .heading {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .heading:not(:first-child) {
    margin-block-start: var(--space-1-5);
  }
  .changes {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-2-5);
    min-width: 0;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .blocks > [hidden],
  li[hidden] {
    display: none;
  }
  /* A 4px dot in ink 4, centered on the first line. */
  li {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-0-5);
    min-width: 0;
    padding-inline-start: var(--space-4);
    font-size: var(--text-base);
    line-height: var(--leading-base);
    text-wrap: pretty;
    overflow-wrap: anywhere;
  }
  li::before {
    content: "";
    position: absolute;
    inset-block-start: calc((var(--leading-base) - var(--space-1)) / 2);
    inset-inline-start: var(--space-1);
    width: var(--space-1);
    height: var(--space-1);
    border-radius: var(--radius-full);
    background: var(--ink-4);
  }
  .lead {
    min-width: 0;
    color: var(--ink);
    font-weight: var(--weight-medium);
    overflow-wrap: anywhere;
  }
  .text {
    min-width: 0;
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  .para {
    margin: 0;
    min-width: 0;
    font-size: var(--text-base);
    line-height: var(--leading-base);
    color: var(--ink-2);
    text-wrap: pretty;
    overflow-wrap: anywhere;
  }
  .md-quote {
    margin: 0;
    min-width: 0;
    padding-inline-start: var(--space-3);
    border-inline-start: 2px solid var(--line-strong);
    font-size: var(--text-base);
    line-height: var(--leading-base);
    color: var(--ink-2);
    text-wrap: pretty;
    overflow-wrap: anywhere;
  }
  .md-pre {
    margin: 0;
    min-width: 0;
    padding: var(--space-2) var(--space-2-5);
    border-radius: var(--radius-sm);
    background: var(--sunken);
    box-shadow: inset 0 0 0 1px var(--line);
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .md-strong {
    font-weight: var(--weight-semibold);
    color: var(--ink);
  }
  .md-code {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    padding: 1px var(--space-1);
    border-radius: var(--radius-xs);
    background: var(--sunken);
    box-shadow: inset 0 0 0 1px var(--line);
    color: var(--ink);
    overflow-wrap: anywhere;
    box-decoration-break: clone;
    -webkit-box-decoration-break: clone;
  }
  .md-del {
    color: var(--ink-3);
    text-decoration: line-through;
  }
  .md-link {
    color: var(--accent-text);
    text-decoration: none;
    overflow-wrap: anywhere;
  }
  @media (hover: hover) {
    .md-link:hover {
      text-decoration: underline;
      text-underline-offset: 2px;
    }
  }
  @media (forced-colors: active) {
    li::before {
      background: CanvasText;
    }
    .md-code,
    .md-pre {
      border: 1px solid CanvasText;
    }
  }
</style>
