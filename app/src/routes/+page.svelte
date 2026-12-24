<!--
  `/` is Home: the Paper & Ink AI workspace agent. Starts on a clean landing canvas (icon, greeting, prominent
  composer, 2×2 starter cards, quiet Up next strip). Once a thread is open (`?thread=<id>` or after sending), shows
  the conversation with reviewable ActionCards and — whenever a master resume is touched — automatically opens the
  split Typst Desk preview with direct PDF export.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import CalendarClock from "@lucide/svelte/icons/calendar-clock";
  import Check from "@lucide/svelte/icons/check";
  import ClipboardPaste from "@lucide/svelte/icons/clipboard-paste";
  import Download from "@lucide/svelte/icons/download";
  import FileUp from "@lucide/svelte/icons/file-up";
  import NotebookPen from "@lucide/svelte/icons/notebook-pen";
  import PanelRight from "@lucide/svelte/icons/panel-right";
  import Pencil from "@lucide/svelte/icons/pencil";
  import Pin from "@lucide/svelte/icons/pin";
  import Rss from "@lucide/svelte/icons/rss";
  import SquarePen from "@lucide/svelte/icons/square-pen";
  import { appError, readInviteFile, type HomeMention } from "$lib/api";
  import { chooseResume, openResumeFile, RESUME_EXTENSIONS, RESUME_FORMATS } from "$lib/import";
  import { bindKeys } from "$lib/keys";
  import { fmtKbd } from "$lib/platform";
  import { paste } from "$lib/paste.svelte";
  import { endedWhen, kindLabel, roundLine } from "$lib/rounds";
  import { app } from "$lib/stores/app.svelte";
  import { feed } from "$lib/stores/feed.svelte";
  import { home } from "$lib/stores/home.svelte";
  import { Badge, Button, Desk, FileDrop, Icon, Input, Toolbar, tip, toast } from "$lib/ui";
  import HomeLanding from "./home/HomeLanding.svelte";
  import HomeThread from "./home/HomeThread.svelte";

  let zoom = $state(100);
  let loadedThreadId: string | null = null;
  let renaming = $state(false);
  let renameDraft = $state("");
  let dragOver = $state(false);

  onMount(() => {
    void Promise.all([
      app.refreshLibrary(),
      app.refreshJobs(),
      app.refreshApplications(),
      feed.refresh(),
      home.refreshThreads(),
      home.refreshProfiles(),
    ]);

    let stopped = false;
    let unlisten: (() => void) | undefined;
    void getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (payload.type === "leave") return void (dragOver = false);
        const { x, y } = payload.position.toLogical(window.devicePixelRatio);
        const on = !!document.elementFromPoint(x, y)?.closest("[data-home-drop]");
        if (payload.type !== "drop") return void (dragOver = on);
        dragOver = false;
        const filePath = payload.paths[0];
        if (!on || !filePath) return;
        void handleDroppedFile(filePath);
      })
      .then((stop) => {
        if (stopped) stop();
        else unlisten = stop;
      })
      .catch(() => {});

    return () => {
      stopped = true;
      unlisten?.();
    };
  });

  async function handleDroppedFile(filePath: string) {
    const ext = filePath.split(".").pop()?.toLowerCase() ?? "";
    if (RESUME_EXTENSIONS.includes(ext)) {
      await openResumeFile(filePath, "/");
      return;
    }
    if (ext === "ics") {
      try {
        const draft = await readInviteFile(filePath);
        const parts: string[] = [];
        if (draft.kind) parts.push(kindLabel(draft.kind));
        if (draft.startsAt) parts.push(`starting ${draft.startsAt}`);
        if (draft.minutes) parts.push(`(${draft.minutes} min)`);
        if (draft.with) parts.push(`with ${draft.with}`);
        if (draft.place) parts.push(`at ${draft.place}`);
        const summary = parts.length ? parts.join(" ") : "this calendar invite";
        const notes = draft.notes ? ` Notes: ${draft.notes}` : "";
        home.queueDraft(`Schedule an interview round from ${summary}.${notes}`);
        toast("Read calendar invite into the message box");
      } catch (e) {
        toast(appError(e).message, { tone: "danger" });
      }
      return;
    }
    toast(
      `gliide can’t read ${ext ? `.${ext} files` : "that file"} here. Drop a ${RESUME_FORMATS} resume or a .ics invite.`,
      { tone: "danger" },
    );
  }

  function startRename() {
    if (!home.active) return;
    renameDraft = home.active.thread.title;
    renaming = true;
  }

  function commitRename() {
    if (!home.active) return void (renaming = false);
    const next = renameDraft.trim();
    renaming = false;
    if (next && next !== home.active.thread.title) {
      void home.rename(home.active.thread.id, next);
    }
  }

  // Sync `?thread=<id>` URL param with `home.active`.
  $effect(() => {
    const param = page.url.searchParams.get("thread");
    if (param === loadedThreadId) return;
    loadedThreadId = param;
    if (param) {
      if (home.active?.thread.id !== param) {
        void home.open(param);
      }
    } else if (!home.sending) {
      home.reset();
    }
  });

  const inThread = $derived(home.active !== null || home.draftAsk !== null);
  const preview = $derived(home.active?.preview ?? null);
  const showDesk = $derived(inThread && preview !== null && home.previewOpen);
  const backdrop = $derived(
    !inThread && app.settings && app.settings.backdrop !== "none" ? app.settings.backdrop : null,
  );
  let scrolled = $state(false);
  const importResume = () => chooseResume(app.settings?.exportDir);
  const noBank = $derived(app.library !== null && app.library.bank === null);

  /** Highest-priority status pill shown quietly in the Home toolbar when on the landing canvas. */
  const upNext = $derived.by(() => {
    if (inThread) return null;
    if (noBank) {
      return {
        icon: FileUp,
        label: "Import your resume",
        detail: "Start your experience bank so gliide can edit and preview resumes.",
        href: null as string | null,
        action: () => void importResume(),
      };
    }
    const now = new Date();
    const upcoming = app.applications
      .filter((a) => a.nextRound?.startsAt)
      .sort((a, b) => new Date(a.nextRound!.startsAt!).getTime() - new Date(b.nextRound!.startsAt!).getTime())[0];
    if (upcoming) {
      const line = roundLine(upcoming.nextRound!, now);
      return {
        icon: CalendarClock,
        label: `${upcoming.company} · ${line}`,
        detail: `Upcoming interview: ${upcoming.company} (${upcoming.role})`,
        href: upcoming.job ? `/jobs/${upcoming.job}` : "/applications",
        action: null,
      };
    }
    const debrief = app.applications.find((a) => a.debriefDue !== null);
    if (debrief) {
      const r = debrief.debriefDue!;
      const kind = r.kind === "other" ? "interview" : kindLabel(r.kind).toLowerCase();
      return {
        icon: NotebookPen,
        label: `Debrief · ${debrief.company}`,
        detail: `${kind} ended ${endedWhen(r, now)}`,
        href: debrief.job ? `/jobs/${debrief.job}` : "/applications",
        action: null,
      };
    }
    if (feed.fits.length) {
      return {
        icon: Rss,
        label: `${feed.fits.length} new fit${feed.fits.length === 1 ? "" : "s"}`,
        detail: "Checked automatically against your master resumes",
        href: "/feed",
        action: null,
      };
    }
    return null;
  });

  function startNew() {
    loadedThreadId = null;
    home.reset();
    void goto("/", { replaceState: true });
  }

  async function handleSend(message: string, mentions: HomeMention[]) {
    const view = await home.send(message, mentions);
    if (view && page.url.searchParams.get("thread") !== view.thread.id) {
      loadedThreadId = view.thread.id;
      void goto(`/?thread=${encodeURIComponent(view.thread.id)}`, { replaceState: true, keepFocus: true });
    }
  }

  function undoLatest() {
    if (!home.active || home.acting || home.sending) return false;
    for (let i = home.active.turns.length - 1; i >= 0; i--) {
      const turn = home.active.turns[i];
      const undoable = [...turn.cards].reverse().find((c) => c.state === "accepted" && c.undoable);
      if (undoable) {
        void home.undo(turn.id, [undoable.id]);
        return;
      }
    }
    return false;
  }

  $effect(() =>
    bindKeys({
      i: () => (inThread ? false : void importResume()),
      v: () => (inThread ? false : paste.run()),
      e: () => (preview ? void home.exportPreviewPdf() : false),
      "mod+z": () => undoLatest(),
    }),
  );
</script>

<Toolbar over={!!backdrop} clear={!!backdrop && !scrolled}>
  {#snippet crumbs()}
    {#if inThread && home.active}
      <button type="button" class="crumb-link" onclick={startNew}>Home</button>
      <span class="crumb-sep" aria-hidden="true">›</span>
      {#if renaming}
        <span class="rename-wrap">
          <Input
            size="sm"
            bind:value={renameDraft}
            aria-label="Chat title"
            {@attach (el: HTMLInputElement) => {
              el.focus();
              el.select();
            }}
            onblur={commitRename}
            onkeydown={(e) => {
              e.stopPropagation();
              if (e.key === "Enter") {
                e.preventDefault();
                commitRename();
              } else if (e.key === "Escape") {
                e.preventDefault();
                renaming = false;
              }
            }}
          />
          <Button variant="ghost" size="sm" square icon={Check} aria-label="Save title" onclick={commitRename} />
        </span>
      {:else}
        <button type="button" class="crumb-title-btn" onclick={startRename} {@attach tip("Rename chat")}>
          <b class="crumb-title">{home.active.thread.title}</b>
          <span class="crumb-edit" aria-hidden="true"><Icon icon={Pencil} size={12} /></span>
        </button>
      {/if}
    {:else}
      {#if !backdrop}<b>Home</b>{/if}
      {#if upNext}
        {#if upNext.href}
          <a class={["status-pill", backdrop && "status-pill--veil"]} href={upNext.href} {@attach tip(upNext.detail)}>
            <span class="status-pill__icon" aria-hidden="true"><Icon icon={upNext.icon} size={14} weight="medium" /></span>
            <span class="status-pill__label">{upNext.label}</span>
            <span class="status-pill__arrow" aria-hidden="true"><Icon icon={ArrowRight} size={12} /></span>
          </a>
        {:else if upNext.action}
          <button
            type="button"
            class={["status-pill", backdrop && "status-pill--veil"]}
            onclick={upNext.action}
            {@attach tip(upNext.detail)}
          >
            <span class="status-pill__icon" aria-hidden="true"><Icon icon={upNext.icon} size={14} weight="medium" /></span>
            <span class="status-pill__label">{upNext.label}</span>
            <span class="status-pill__arrow" aria-hidden="true"><Icon icon={ArrowRight} size={12} /></span>
          </button>
        {/if}
      {/if}
    {/if}
  {/snippet}

  {#if inThread}
    {#if home.active}
      <Button
        variant="ghost"
        square
        icon={Pin}
        aria-label={home.active.thread.pinned ? "Unpin chat" : "Pin chat"}
        aria-pressed={home.active.thread.pinned}
        onclick={() => void home.pin(home.active!.thread.id, !home.active!.thread.pinned)}
        {@attach tip(home.active.thread.pinned ? "Unpin chat" : "Pin chat")}
      />
    {/if}
    <Button variant="ghost" icon={SquarePen} kbd={fmtKbd("mod+n")} onclick={startNew}>New chat</Button>
    {#if preview}
      <Button
        variant="ghost"
        icon={PanelRight}
        aria-pressed={home.previewOpen}
        onclick={() => (home.previewOpen = !home.previewOpen)}
        {@attach tip(home.previewOpen ? "Hide resume preview" : "Show resume preview")}
      >
        Preview
      </Button>
      <Button
        variant="primary"
        icon={Download}
        kbd="E"
        disabled={home.exporting}
        onclick={() => void home.exportPreviewPdf()}
      >
        {home.exporting ? "Exporting…" : "Export"}
      </Button>
    {/if}
  {:else}
    <Button icon={FileUp} kbd="I" onclick={importResume}>Import resume</Button>
    <Button variant="primary" icon={ClipboardPaste} kbd="V" disabled={paste.reading} onclick={paste.run}>
      {paste.reading ? "Reading…" : "Paste from clipboard"}
    </Button>
  {/if}
</Toolbar>

<div class="home-stage" data-home-drop>
  {#if inThread}
    <div class={["split", showDesk && "split--desk"]}>
      <div class="chat-pane">
        <HomeThread turns={home.active?.turns ?? []} onsend={handleSend} />
      </div>

      {#if showDesk && preview}
        <div class="desk-pane">
          <Desk pages={preview.pages} bind:zoom>
            {#snippet status()}
              <span class="desk-title">{preview.title}</span>
              {#if preview.draft}
                <Badge tone="accent">Draft preview</Badge>
              {/if}
              {#if preview.overflows}
                <Badge tone="warn">
                  {preview.pageCount} pages · over by {preview.pageCount - preview.pageLimit}
                </Badge>
              {:else}
                <Badge tone="gain">
                  Fits on {preview.pageLimit} page{preview.pageLimit === 1 ? "" : "s"}
                </Badge>
              {/if}
            {/snippet}
          </Desk>
        </div>
      {/if}
    </div>
  {:else}
    <HomeLanding {backdrop} onsend={handleSend} onscrolled={(s) => (scrolled = s)} />
  {/if}

  {#if dragOver}
    <div class="drop-veil" aria-live="polite">
      <div class="drop-card">
        <FileDrop
          icon={FileUp}
          text="Drop to import a resume or read a calendar invite"
          hint="{RESUME_FORMATS}, or .ics interview invite"
          over
        />
      </div>
    </div>
  {/if}
</div>

<style>
  .crumb-link {
    border: 0;
    padding: 0;
    background: transparent;
    color: var(--ink-2);
    font: inherit;
    cursor: default;
  }
  @media (hover: hover) {
    .crumb-link:hover {
      color: var(--ink);
    }
  }
  .crumb-sep {
    color: var(--ink-4);
  }
  .crumb-title-btn {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    border: 0;
    padding: var(--space-0-5) var(--space-1);
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--ink);
    font: inherit;
    cursor: default;
    transition: background-color var(--dur-instant) var(--ease-out);
  }
  .crumb-title-btn:focus-visible {
    outline: none;
    box-shadow: var(--focus-ring);
  }
  .crumb-edit {
    display: inline-flex;
    color: var(--ink-3);
    opacity: 0;
    transition: opacity var(--dur-instant) var(--ease-out);
  }
  .crumb-title-btn:focus-visible .crumb-edit {
    opacity: 1;
  }
  @media (hover: hover) {
    .crumb-title-btn:hover {
      background: var(--hover);
    }
    .crumb-title-btn:hover .crumb-edit {
      opacity: 1;
    }
  }
  .rename-wrap {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    width: 240px;
  }
  .crumb-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .status-pill {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
    max-width: 320px;
    height: var(--control-md);
    padding: 0 var(--space-2-5) 0 var(--space-2);
    border: 1px solid transparent;
    border-radius: var(--radius-full);
    background: var(--surface);
    box-shadow: var(--shadow-border);
    color: var(--ink);
    font: inherit;
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    text-decoration: none;
    cursor: default;
    -webkit-tap-highlight-color: transparent;
    transition:
      background-color var(--dur-instant) var(--ease-out),
      box-shadow var(--dur-instant) var(--ease-out);
  }
  .status-pill--veil {
    background: color-mix(in oklab, var(--surface) var(--backdrop-card), transparent);
  }
  .status-pill:focus-visible {
    outline: none;
    box-shadow: var(--shadow-border), var(--focus-ring);
  }
  @media (hover: hover) {
    .status-pill:hover {
      background: var(--surface);
      box-shadow: var(--shadow-border-hover);
    }
    .status-pill:hover .status-pill__arrow {
      color: var(--ink-2);
    }
  }
  @media (prefers-reduced-motion: no-preference) {
    .status-pill:not(:disabled):active {
      scale: var(--press-scale);
      transition: scale var(--dur-fast) var(--ease-out);
    }
  }
  .status-pill__icon {
    display: inline-flex;
    flex: none;
    color: var(--accent-text);
  }
  .status-pill__label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .status-pill__arrow {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
    transition: color var(--dur-instant) var(--ease-out);
  }

  .home-stage {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    min-height: 0;
  }
  .drop-veil {
    position: absolute;
    inset: 0;
    z-index: 18;
    display: grid;
    place-items: center;
    padding: var(--space-6);
    background: color-mix(in oklab, var(--paper) 88%, transparent);
    pointer-events: none;
  }
  .drop-card {
    width: 100%;
    max-width: 440px;
  }

  .split {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    flex: 1;
    min-width: 0;
    min-height: 0;
  }
  .split--desk {
    grid-template-columns: minmax(var(--column-min), var(--column-max)) minmax(0, 1fr);
  }
  @media (max-width: 1020px) {
    .split--desk {
      grid-template-columns: minmax(0, 1fr);
    }
    .desk-pane {
      display: none;
    }
  }
  .chat-pane {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .desk-pane {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    border-inline-start: 1px solid var(--line);
  }
  .desk-title {
    font-weight: var(--weight-medium);
    color: var(--ink);
  }
</style>
