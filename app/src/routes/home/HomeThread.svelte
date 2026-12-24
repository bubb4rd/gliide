<!--
  Active Home chat thread: user asks (right-aligned bubbles with @mention chips), assistant turns (20px maker mark,
  served model name, timestamp + latency, reply prose, numbered ActionCards, batch Accept all / Reject all, skipped
  warnings, and clickable clarifying question chips), plus the sticky bottom composer.
-->
<script lang="ts">
  import { goto } from "$app/navigation";
  import { writeText } from "@tauri-apps/plugin-clipboard-manager";
  import CheckCheck from "@lucide/svelte/icons/check-check";
  import MessageCircleQuestion from "@lucide/svelte/icons/message-circle-question";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import X from "@lucide/svelte/icons/x";
  import type { HomeActionPatch, HomeMention, HomeTurnView } from "$lib/api";
  import { AGENTS, makerIcon } from "$lib/agents";
  import { modelName } from "$lib/models";
  import { app } from "$lib/stores/app.svelte";
  import { home } from "$lib/stores/home.svelte";
  import { ActionCard, Button, CompanyMark, Icon, Thinking, toast } from "$lib/ui";
  import HomeComposer from "./HomeComposer.svelte";

  interface Props {
    turns: HomeTurnView[];
    onsend: (message: string, mentions: HomeMention[]) => unknown;
  }

  let { turns, onsend }: Props = $props();

  let scroller = $state<HTMLDivElement>();
  let composer = $state<HomeComposer>();

  $effect(() => {
    void turns.length;
    void home.draftAsk;
    requestAnimationFrame(() => {
      if (scroller) scroller.scrollTop = scroller.scrollHeight;
    });
  });

  function formatTime(iso: string): string {
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "";
    return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  }

  function formatLatency(ms: number): string {
    if (!ms) return "";
    return `${(ms / 1000).toFixed(1)}s`;
  }

  function turnIcon(turn: HomeTurnView): string {
    const maker = makerIcon(turn.model);
    if (maker) return maker;
    const key = turn.agent as keyof typeof AGENTS;
    return AGENTS[key]?.icon ?? app.routes.tailor.info.icon;
  }

  function moveCard(from: HTMLElement, by: 1 | -1) {
    if (!scroller) return;
    const all = [...scroller.querySelectorAll<HTMLElement>("[data-card]")];
    const idx = all.indexOf(from);
    const next = all[idx + by];
    if (next) next.focus();
    else if (by === 1) composer?.focus();
  }

  function focusLastCard() {
    if (!scroller) return;
    const all = [...scroller.querySelectorAll<HTMLElement>("[data-card]")];
    all[all.length - 1]?.focus();
  }

  async function copySuggestion(text: string) {
    try {
      await writeText(text);
      toast("Copied to clipboard");
    } catch {
      try {
        await navigator.clipboard.writeText(text);
        toast("Copied to clipboard");
      } catch {
        toast("Couldn’t copy to clipboard", { tone: "danger" });
      }
    }
  }
</script>

<div class="thread">
  <div class="scroll" bind:this={scroller}>
    <div class="turns">
      {#each turns as turn (turn.id)}
        {@const pendingCards = turn.cards.filter((c) => c.state === "pending")}
        {@const pendingIds = pendingCards.map((c) => c.id)}
        {@const allProfilePending = pendingCards.length > 0 && pendingCards.every((c) => c.domain === "profile")}
        <article class="turn-pair">
          <div class="user-row">
            <div class="user-bubble">
              {#if turn.mentions.length}
                <div class="user-mentions">
                  {#each turn.mentions as m (`${m.kind}-${m.id}`)}
                    <span class="mention-pill">@{m.label}</span>
                  {/each}
                </div>
              {/if}
              <p class="user-text">{turn.ask}</p>
            </div>
          </div>

          <div class="assistant">
            <header class="assistant-head">
              <CompanyMark size={20} src={turnIcon(turn)} />
              <span class="assistant-model">{modelName(turn.model)}</span>
              <span class="meta num">
                {formatTime(turn.createdAt)}{#if turn.latencyMs} · {formatLatency(turn.latencyMs)}{/if}
              </span>
            </header>

            <p class="reply">{turn.reply}</p>

            {#if turn.cards.length}
              <div class="cards">
                {#each turn.cards as card (card.id)}
                  <ActionCard
                    {card}
                    ready={!home.acting && !home.sending}
                    onaccept={() => home.accept(turn.id, [card.id])}
                    onreject={() => home.reject(turn.id, [card.id])}
                    ontweak={(patch: HomeActionPatch) => home.tweak(turn.id, card.id, patch)}
                    onundo={() => home.undo(turn.id, [card.id])}
                    oncopy={copySuggestion}
                    onopen={(route) => void goto(route)}
                    onmove={moveCard}
                    onescape={() => composer?.focus()}
                  />
                {/each}
              </div>

              {#if pendingIds.length >= 2}
                <div class="batch">
                  <Button
                    size="sm"
                    variant="primary"
                    icon={CheckCheck}
                    disabled={home.acting || home.sending}
                    onclick={() => home.accept(turn.id, pendingIds)}
                  >
                    {allProfilePending ? `Mark all done (${pendingIds.length})` : `Accept all (${pendingIds.length})`}
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    icon={X}
                    disabled={home.acting || home.sending}
                    onclick={() => home.reject(turn.id, pendingIds)}
                  >
                    {allProfilePending ? "Dismiss all" : "Reject all"}
                  </Button>
                </div>
              {/if}
            {/if}

            {#if turn.skipped.length}
              <div class="skipped" role="note">
                <Icon icon={TriangleAlert} size={14} weight="medium" />
                <div class="skipped__list">
                  {#each turn.skipped as sk, idx (idx)}
                    <p class="skipped__item"><b>{sk.what}:</b> {sk.why}</p>
                  {/each}
                </div>
              </div>
            {/if}

            {#if turn.questions.length}
              <div class="questions" aria-label="Suggested follow-ups">
                {#each turn.questions as q, idx (idx)}
                  <button type="button" class="question-chip" onclick={() => composer?.prefill(q)}>
                    <Icon icon={MessageCircleQuestion} size={14} />
                    <span>{q}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        </article>
      {/each}

      {#if home.draftAsk}
        <article class="turn-pair">
          <div class="user-row">
            <div class="user-bubble">
              {#if home.draftAsk.mentions.length}
                <div class="user-mentions">
                  {#each home.draftAsk.mentions as m (`${m.kind}-${m.id}`)}
                    <span class="mention-pill">@{m.label}</span>
                  {/each}
                </div>
              {/if}
              <p class="user-text">{home.draftAsk.text}</p>
            </div>
          </div>
          <div class="thinking-wrap">
            <Thinking
              label="Working on your request…"
              startedAt={home.draftAsk.startedAt}
              oncancel={() => home.stop()}
            />
          </div>
        </article>
      {/if}
    </div>
  </div>

  <div class="composer-dock">
    <div class="composer-wrap">
      <HomeComposer
        bind:this={composer}
        busy={home.sending}
        placeholder="Reply or ask for another change…"
        {onsend}
        onstop={() => home.stop()}
        onup={focusLastCard}
      />
    </div>
  </div>
</div>

<style>
  .thread {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    min-height: 0;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
    padding: var(--space-6) var(--space-5) var(--space-8);
  }
  .turns {
    display: grid;
    gap: var(--space-6);
    max-width: var(--column-max);
    margin-inline: auto;
  }
  .turn-pair {
    display: grid;
    gap: var(--space-4);
    min-width: 0;
  }

  .user-row {
    display: flex;
    justify-content: flex-end;
  }
  .user-bubble {
    display: grid;
    gap: var(--space-1-5);
    max-width: 85%;
    padding: var(--space-2-5) var(--space-3);
    border-radius: var(--radius-lg);
    background: var(--sunken);
    color: var(--ink);
  }
  .user-mentions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
  .mention-pill {
    padding: var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-text);
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
  }
  .user-text {
    margin: 0;
    font-size: var(--text-md);
    line-height: var(--leading-md);
    white-space: pre-wrap;
    text-wrap: pretty;
    overflow-wrap: anywhere;
  }

  .assistant {
    display: grid;
    gap: var(--space-3);
    min-width: 0;
  }
  .assistant-head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .assistant-model {
    font-weight: var(--weight-medium);
    color: var(--ink);
  }
  .reply {
    margin: 0;
    font-size: var(--text-md);
    line-height: var(--leading-md);
    letter-spacing: var(--tracking-md);
    color: var(--ink);
    text-wrap: pretty;
  }
  .cards {
    display: grid;
    gap: var(--space-2-5);
  }
  .batch {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .skipped {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-2-5) var(--space-3);
    border-radius: var(--radius-md);
    background: var(--warn-soft);
    color: var(--warn);
  }
  .skipped :global(.icon) {
    flex: none;
    margin-top: 2px;
  }
  .skipped__list {
    display: grid;
    gap: var(--space-1);
    min-width: 0;
  }
  .skipped__item {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    text-wrap: pretty;
  }

  .questions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1-5);
  }
  .question-chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
    padding: var(--space-1-5) var(--space-2-5);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-full);
    background: var(--sunken);
    color: var(--ink-2);
    font: inherit;
    font-size: var(--text-sm);
    text-align: start;
    cursor: default;
    transition: background-color var(--dur-instant) var(--ease-out), color var(--dur-instant) var(--ease-out);
  }
  @media (hover: hover) {
    .question-chip:hover {
      background: var(--hover);
      color: var(--ink);
    }
  }
  .question-chip:focus-visible {
    outline: none;
    box-shadow: var(--focus-ring);
  }

  .thinking-wrap {
    padding-block: var(--space-2);
  }

  .composer-dock {
    flex: none;
    padding: var(--space-3) var(--space-5) var(--space-4);
    border-top: 1px solid var(--line);
    background: var(--paper);
  }
  .composer-wrap {
    max-width: var(--column-max);
    margin-inline: auto;
  }
</style>
