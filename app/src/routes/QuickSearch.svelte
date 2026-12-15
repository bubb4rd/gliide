<!--
  Unified Quick Search modal (`⌘K` or Sidebar "Search…"): searches Home chat threads, recent jobs, master resumes,
  and experience bank entries in one keyboard-driven Sheet.
-->
<script lang="ts">
  import { goto } from "$app/navigation";
  import Archive from "@lucide/svelte/icons/archive";
  import Briefcase from "@lucide/svelte/icons/briefcase";
  import FileText from "@lucide/svelte/icons/file-text";
  import MessageSquare from "@lucide/svelte/icons/message-square";
  import Search from "@lucide/svelte/icons/search";
  import SquarePen from "@lucide/svelte/icons/square-pen";
  import { homeSearchThreads, type HomeThreadRow } from "$lib/api";
  import { app } from "$lib/stores/app.svelte";
  import { home } from "$lib/stores/home.svelte";
  import { Icon, Input, Sheet } from "$lib/ui";

  interface Result {
    key: string;
    group: "Actions" | "Chats" | "Jobs" | "Resumes" | "Experience";
    title: string;
    sub: string;
    icon: typeof MessageSquare;
    run: () => void;
  }

  let query = $state("");
  let matchedThreads = $state<HomeThreadRow[] | null>(null);
  let active = $state(0);

  $effect(() => {
    const q = query.trim();
    if (!q) {
      matchedThreads = null;
      return;
    }
    let cancelled = false;
    void homeSearchThreads(q)
      .then((rows) => {
        if (!cancelled) matchedThreads = rows;
      })
      .catch(() => {
        if (!cancelled) matchedThreads = null;
      });
    return () => {
      cancelled = true;
    };
  });

  function close() {
    home.searchOpen = false;
  }

  const results = $derived.by<Result[]>(() => {
    const q = query.trim().toLowerCase();
    const out: Result[] = [];

    if (!q || "new chat".includes(q)) {
      out.push({
        key: "new-chat",
        group: "Actions",
        title: "New chat",
        sub: "Start a fresh conversation on Home",
        icon: SquarePen,
        run: () => {
          close();
          home.reset();
          void goto("/");
        },
      });
    }

    const threads = matchedThreads ?? home.threads;
    for (const t of threads.slice(0, 6)) {
      out.push({
        key: `chat-${t.id}`,
        group: "Chats",
        title: t.title,
        sub: `${t.turnCount} turn${t.turnCount === 1 ? "" : "s"}`,
        icon: MessageSquare,
        run: () => {
          close();
          void goto(`/?thread=${encodeURIComponent(t.id)}`);
        },
      });
    }

    for (const j of app.jobs) {
      if (q && !`${j.company} ${j.role}`.toLowerCase().includes(q)) continue;
      out.push({
        key: `job-${j.id}`,
        group: "Jobs",
        title: j.company || j.role,
        sub: j.company ? j.role : "",
        icon: Briefcase,
        run: () => {
          close();
          void goto(`/jobs/${j.id}`);
        },
      });
      if (out.filter((r) => r.group === "Jobs").length >= 6) break;
    }

    for (const m of app.library?.masters ?? []) {
      if (q && !m.title.toLowerCase().includes(q)) continue;
      out.push({
        key: `master-${m.id}`,
        group: "Resumes",
        title: m.title,
        sub: `${m.pages} of ${m.pageLimit} page${m.pageLimit === 1 ? "" : "s"}`,
        icon: FileText,
        run: () => {
          close();
          void goto("/masters");
        },
      });
    }

    for (const sec of app.library?.sections ?? []) {
      for (const e of sec.entries) {
        if (q && !`${e.name} ${e.subtitle} ${sec.title}`.toLowerCase().includes(q)) continue;
        out.push({
          key: `entry-${e.id}`,
          group: "Experience",
          title: e.name,
          sub: [sec.title, e.subtitle].filter(Boolean).join(" · "),
          icon: Archive,
          run: () => {
            close();
            void goto(`/bank/${e.id}`);
          },
        });
        if (out.filter((r) => r.group === "Experience").length >= 6) break;
      }
    }

    return out;
  });

  $effect(() => {
    void results.length;
    if (active >= results.length) active = Math.max(0, results.length - 1);
  });

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (results.length) active = (active + 1) % results.length;
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (results.length) active = (active - 1 + results.length) % results.length;
    } else if (e.key === "Enter" && results[active]) {
      e.preventDefault();
      results[active].run();
    }
  }
</script>

<Sheet label="Quick search" title="Search" onclose={close}>
  <div class="search" role="search">
    <div class="field">
      <Icon icon={Search} size={14} />
      <Input
        size="lg"
        bind:value={query}
        placeholder="Search chats, jobs, resumes, and experience…"
        aria-label="Search chats, jobs, resumes, and experience"
        {onkeydown}
        {@attach (el: HTMLInputElement) => el.focus()}
      />
    </div>

    <div class="results" role="listbox" aria-label="Search results">
      {#each results as item, i (item.key)}
        {#if i === 0 || results[i - 1].group !== item.group}
          <p class="label group">{item.group}</p>
        {/if}
        <button
          type="button"
          class={["item", i === active && "item--active"]}
          role="option"
          aria-selected={i === active}
          onpointerenter={(e) => e.pointerType === "mouse" && (active = i)}
          onclick={item.run}
        >
          <span class="item__icon"><Icon icon={item.icon} size={14} weight="medium" /></span>
          <span class="item__title">{item.title}</span>
          {#if item.sub}<span class="item__sub meta">{item.sub}</span>{/if}
        </button>
      {:else}
        <p class="empty meta">Nothing matched “{query}”.</p>
      {/each}
    </div>
  </div>
</Sheet>

<style>
  .search {
    display: grid;
    gap: var(--space-3);
  }
  .field {
    position: relative;
    display: flex;
    align-items: center;
  }
  .field :global(.icon) {
    position: absolute;
    inset-inline-start: var(--space-3);
    color: var(--ink-3);
    pointer-events: none;
  }
  .field :global(.input) {
    padding-inline-start: var(--space-8);
  }
  .results {
    display: grid;
    gap: var(--space-0-5);
    max-height: 420px;
    overflow: auto;
    overscroll-behavior: contain;
  }
  .group {
    margin: var(--space-2) 0 var(--space-1);
    padding-inline: var(--space-2);
  }
  .group:first-child {
    margin-top: 0;
  }
  .item {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-2) var(--space-2-5);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--ink);
    font: inherit;
    text-align: start;
    cursor: default;
    transition: background-color var(--dur-instant) var(--ease-out);
  }
  .item--active {
    background: var(--selected);
  }
  @media (hover: hover) {
    .item:not(.item--active):hover {
      background: var(--hover);
    }
  }
  .item__icon {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
  }
  .item__title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: var(--weight-medium);
  }
  .item__sub {
    flex: none;
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty {
    margin: var(--space-4) var(--space-2);
  }
</style>
