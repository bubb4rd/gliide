<script lang="ts">
  import { onMount, tick } from "svelte";
  import { browser } from "wxt/browser";
  import Check from "@lucide/svelte/icons/check";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import ChevronUp from "@lucide/svelte/icons/chevron-up";
  import Copy from "@lucide/svelte/icons/copy";
  import FileText from "@lucide/svelte/icons/file-text";
  import Settings from "@lucide/svelte/icons/settings";
  import TextQuote from "@lucide/svelte/icons/text-quote";
  import UserRound from "@lucide/svelte/icons/user-round";
  import Button from "$lib/ui/Button.svelte";
  import Card from "$lib/ui/Card.svelte";
  import Textarea from "$lib/ui/Textarea.svelte";
  import Icon from "$lib/ui/Icon.svelte";
  import Segmented from "$lib/ui/Segmented.svelte";
  import { requestLoopbackPermission } from "../../lib/bridge";
  import { extractJobFromPage, isRestrictedUrl } from "../../lib/extract";
  import { formatCharCount } from "../../lib/format";
  import { connectionLabels, connectionState, excerpt, plainTextClip } from "../../lib/preview";
  import { readHealth } from "../../lib/screen";
  import {
    MIN_PROFILE_CHARS,
    MIN_USABLE_CHARS,
    type BridgeHealthState,
    type ClipTarget,
    type ExtractedCapture,
    type SendClipResult,
    type SendProfileClipResult,
  } from "../../lib/types";

  let capture = $state.raw<ExtractedCapture>();
  let target = $state<ClipTarget>("job");
  let editor = $state<Textarea>();
  let loading = $state(true);
  let pageUrl = $state("");
  let drafts = $state<Partial<Record<ClipTarget, string>>>({});
  let health = $state<BridgeHealthState | null>(null);
  let rejected = $state(false);
  let sending = $state(false);
  let sent = $state("");
  let copied = $state(false);
  let error = $state("");
  let expanded = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout>;

  const targets: { value: ClipTarget; label: string }[] = [
    { value: "job", label: "Job" },
    { value: "profile", label: "Profile" },
  ];

  const preview = $derived(capture?.preview);
  const profilePreview = $derived(capture?.profilePreview);
  const active = $derived(target === "profile" ? profilePreview : preview);
  const original = $derived(active?.copyText);
  const editing = $derived(drafts[target] !== undefined);
  const activeCopyText = $derived((drafts[target] ?? original ?? "").trim());
  const minimum = $derived(target === "profile" ? MIN_PROFILE_CHARS : MIN_USABLE_CHARS);
  const count = $derived(Array.from(activeCopyText).length);
  const canCancel = $derived(active && active.charCount >= minimum && active.sourceKind !== "raw");
  const primaryKey = $derived(editing ? (/Mac/.test(navigator.platform) ? "⌘↵" : "Ctrl+↵") : "Enter");
  const connection = $derived(connectionState(health, rejected));
  const ready = $derived(connection === "connected");
  const source = { selection: "Selected text", "json-ld": "Job description", page: "Page text", raw: "Raw page text" };

  function sectionLabel(key: string): string {
    if (!key || key === "main") return "Main page";
    const part = key.startsWith("details/") ? key.slice("details/".length) : key;
    return part
      .split(/[-_]+/)
      .filter(Boolean)
      .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
      .join(" ");
  }

  async function readTab() {
    try {
      const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
      if (tab?.id === undefined || isRestrictedUrl(tab.url)) return;
      pageUrl = tab.url ?? "";
      const [injected] = await browser.scripting.executeScript({
        target: { tabId: tab.id },
        func: extractJobFromPage,
      });
      capture = injected?.result;
      if (!capture) return;
      target = capture.suggestedTarget;
      pageUrl = capture.payload.url;
      if (capture.preview.charCount < MIN_USABLE_CHARS) drafts.job = "";
      else if (capture.preview.sourceKind === "raw") drafts.job = capture.preview.copyText;
      if (capture.profilePreview.charCount < MIN_PROFILE_CHARS) drafts.profile = "";
    } catch {
      // Built-in viewers and protected pages can reject script injection.
      capture = undefined;
    } finally {
      if (!capture) drafts.job = "";
      loading = false;
    }
  }

  function clearFeedback() {
    copied = false;
    error = "";
  }

  async function checkConnection() {
    health = null;
    error = "";
    try {
      health = await readHealth({ type: "HEALTH" });
    } catch {
      health = { status: "disconnected", reason: "not-running", checkedPorts: [] };
    }
  }

  async function allow() {
    if (await requestLoopbackPermission()) await checkConnection();
    else error = "Local access is off.";
  }

  async function copy() {
    if (!activeCopyText || sending || sent) return;
    try {
      await navigator.clipboard.writeText(activeCopyText);
      error = "";
      copied = true;
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied = false), 1600);
    } catch {
      copied = false;
      error = "Couldn’t copy. Select the text manually.";
    }
  }

  async function send() {
    if (!ready || sending || sent || count < minimum) return;
    sending = true;
    error = "";
    try {
      let result: SendClipResult | SendProfileClipResult;
      if (target === "profile") {
        if (!capture) return;
        const payload = capture.profilePayload;
        result = await browser.runtime.sendMessage({
          type: "CLIP_PROFILE",
          payload: editing ? { ...payload, selectedText: activeCopyText, text: null, truncations: [] } : payload,
        });
      } else {
        const payload = editing ? plainTextClip(activeCopyText, pageUrl) : capture?.payload;
        if (!payload) return;
        result = await browser.runtime.sendMessage({ type: "CLIP", payload });
      }
      if (result.ok) {
        if ("pageCount" in result) {
          sent = result.pageCount > 1
            ? `Updated in Home chat · ${result.pageCount} pages`
            : result.updated ? "Updated in Home chat" : "Sent to Home chat";
        } else {
          sent = result.duplicate ? "Already in gliide" : "Opened in gliide";
        }
        setTimeout(() => window.close(), 900);
      } else if (result.code === "auth-required" || result.status === 403) {
        rejected = true;
      } else if (result.code === "permission-required") {
        health = { status: "permission-required" };
      } else if (result.code === "disconnected") {
        health = { status: "disconnected", reason: "not-running", checkedPorts: [] };
      } else {
        error = result.error;
      }
    } catch {
      error = "Couldn’t send. Try again or copy the text.";
    } finally {
      sending = false;
    }
  }

  function shortcuts(event: KeyboardEvent) {
    if (event.isComposing) return;
    if (event.key === "Escape") return window.close();
    if (loading || sent || sending || event.altKey || event.repeat) return;
    const modifier = event.metaKey || event.ctrlKey;
    if (event.key === "Enter" && !(event.target instanceof HTMLButtonElement)) {
      if (editing !== modifier || !health) return;
      event.preventDefault();
      void (ready ? send() : copy());
    } else if (!editing && !modifier && event.key.toLowerCase() === "c") {
      event.preventDefault();
      void copy();
    }
  }

  const settings = () => browser.runtime.openOptionsPage();
  onMount(() => {
    void readTab();
    void checkConnection();
    return () => clearTimeout(copiedTimer);
  });
</script>

<svelte:window onkeydown={shortcuts} />

<main>
  <header>
    <div class="brand"><img src="/icon/48.png" alt="" />gliide</div>
    <span class="connection meta" role="status" title={health?.status === "connected" ? "gliide " + health.version : undefined}>
      <span class="dot" class:ready></span>{connectionLabels[connection]}
    </span>
    <Button variant="ghost" icon={Settings} square aria-label="Extension settings" title="Extension settings" onclick={settings} />
  </header>

  {#if !loading}
    <section aria-label={target === "profile" ? "Profile preview" : "Job preview"}>
      {#if capture}
        <div class="target-row">
          <Segmented
            options={targets}
            bind:value={target}
            label="Clip destination"
            disabled={sending || !!sent}
            onchange={() => {
              expanded = false;
              clearFeedback();
            }}
          />
        </div>
      {/if}

      {#if editing}
        {@const hasText = (original?.length ?? 0) >= minimum}
        <div class="draft-head">
          <h1 class="title">{hasText ? "Raw page text" : count ? "Pasted text" : "Can’t read this page"}</h1>
          {#if canCancel}
            <Button size="sm" variant="ghost" disabled={sending || !!sent} onclick={() => {
              delete drafts[target];
              clearFeedback();
            }}>Cancel</Button>
          {:else if hasText && drafts[target] !== original}
            <Button size="sm" variant="ghost" disabled={sending || !!sent} onclick={() => {
              drafts[target] = original;
              clearFeedback();
            }}>Reset</Button>
          {/if}
        </div>
        <Textarea
          class="draft"
          bind:this={editor}
          aria-label={target === "job" ? "Job description" : "Profile text"}
          aria-describedby="draft-count"
          placeholder={target === "job" ? "Paste the job description here" : "Paste profile text here"}
          spellcheck="false"
          disabled={sending || !!sent}
          bind:value={drafts[target]}
          oninput={clearFeedback}
        />
        <div class="draft-meta meta">
          <span>{preview?.hostname ?? ""}</span>
          <span class="num" id="draft-count">
            {count < minimum && ready ? `${minimum} characters minimum` : formatCharCount(count)}
          </span>
        </div>
      {:else if target === "profile" && profilePreview}
        {@const sec = sectionLabel(profilePreview.sectionKey)}
        <h1 class="headline" title={profilePreview.label}>{profilePreview.label}</h1>
        <p class="byline">
          <strong>{sec}</strong>
          <span>·</span>
          <span title={profilePreview.hostname}>{profilePreview.hostname}</span>
        </p>
      {:else if preview}
        {@const title = preview.title || preview.hostname || "Job posting"}
        {@const company = preview.company !== title ? preview.company : null}
        {@const host = preview.hostname !== title && preview.hostname !== company ? preview.hostname : ""}
        <h1 class="headline" {title}>{title}</h1>
        {#if company || host}
          <p class="byline">
            {#if company}<strong title={company}>{company}</strong>{/if}
            {#if company && host}<span>·</span>{/if}
            {#if host}<span title={host}>{host}</span>{/if}
          </p>
        {/if}
      {/if}
      {#if !editing && active}
        {@const selection = active.sourceKind === "selection"}
        <Card>
          <Button
            class="disclosure"
            variant="ghost"
            static
            icon={selection ? TextQuote : target === "profile" ? UserRound : FileText}
            iconEnd={expanded ? ChevronUp : ChevronDown}
            aria-expanded={expanded}
            aria-controls="text"
            onclick={() => (expanded = !expanded)}
          >
            {selection ? "Selected text" : target === "profile" ? "Profile text" : source[active.sourceKind]}
            <span class="meta num">{formatCharCount(active.charCount)}</span>
          </Button>
          {#if expanded}
            <!-- svelte-ignore a11y_no_noninteractive_tabindex (keyboard access to the scrollable text) -->
            <div id="text" class="full" role="region" aria-label="Text to copy" tabindex="0">{active.copyText}</div>
          {:else}
            <p id="text" class="excerpt">{preview && target === "job" ? excerpt(preview) : active.copyText.slice(0, 512).replace(/\s+/g, " ")}</p>
          {/if}
        </Card>
        {#if target === "profile" && profilePreview?.truncations.length}
          <p class="trunc meta">
            Partial capture · {profilePreview.truncations[0].replace(/\s*\(open \/details\/.*\)$/, "")}{#if profilePreview.truncations.length > 1} +{profilePreview.truncations.length - 1} more{/if}
          </p>
        {/if}
      {/if}
      {#if expanded && !editing && !sent}
        <div class="edit">
          <Button size="sm" disabled={sending} onclick={async () => {
            drafts[target] = original;
            clearFeedback();
            await tick();
            editor?.focus();
          }}>Edit text</Button>
        </div>
      {/if}
    </section>

    <footer>
      {#if sent}
        <div class="sent enter" role="status"><Icon icon={Check} weight="medium" />{sent}</div>
      {:else}
        {#if health && !ready}
          <div class="help meta">
            {#if health.status === "permission-required"}
              <p>gliide on 127.0.0.1</p>
              <Button size="sm" onclick={allow}>Allow local connection</Button>
            {:else if health.status === "connected"}
              <p>{rejected ? "Token rejected." : "Add your pairing token."}</p>
              <Button size="sm" onclick={settings}>Open settings</Button>
            {:else if health.reason === "protocol-mismatch"}
              <p>Update gliide and the extension.</p>
            {:else}
              <p>Open gliide and enable browser clips in Settings → Sources.</p>
              <Button size="sm" onclick={checkConnection}>Retry</Button>
            {/if}
          </div>
        {/if}
        {#if error}<p class="error meta" role="alert">{error}</p>{/if}
        <div class="actions" aria-live="polite">
          {#if ready || !health}
            <Button variant="primary" size="lg" kbd={primaryKey} disabled={!ready || sending || count < minimum} onclick={send}>
              {sending ? "Sending…" : target === "profile" ? "Send to chat" : "Send to gliide"}
            </Button>
          {/if}
          <Button
            variant={health && !ready ? "primary" : "default"}
            size="lg"
            icon={Copy}
            kbd={health && !ready ? primaryKey : editing ? undefined : "C"}
            disabled={sending || !activeCopyText}
            onclick={copy}
          >{copied ? "Copied" : "Copy text"}</Button>
        </div>
      {/if}
    </footer>
  {:else}
    <p class="loading meta" role="status">Reading this page…</p>
  {/if}
</main>

<style>
  :global(body) {
    width: var(--clip-width);
  }
  header, .connection, .byline, .help, .sent {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  header {
    height: var(--toolbar-height);
    padding-inline: var(--space-5) var(--space-4);
    border-bottom: 1px solid var(--line);
  }
  .connection {
    margin-inline-start: auto;
    gap: var(--space-1-5);
  }
  .dot {
    width: var(--space-1-5);
    height: var(--space-1-5);
    border-radius: var(--radius-full);
    background: currentColor;
  }
  .dot.ready {
    background: var(--accent);
  }
  section {
    padding: var(--space-4) var(--space-5) var(--space-4);
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-3);
  }
  .draft-head, .draft-meta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .draft-meta {
    margin-top: calc(-1 * var(--space-1));
  }
  .draft-meta span:first-child {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .draft-meta .num {
    flex: none;
  }
  section :global(.textarea.draft) {
    height: calc(8 * var(--leading-base));
    field-sizing: fixed;
    resize: none;
    overscroll-behavior: contain;
  }
  .edit {
    justify-self: end;
  }
  .target-row {
    display: flex;
    justify-content: flex-start;
  }
  .target-row :global(.seg) {
    width: 100%;
  }
  .target-row :global(.seg button) {
    flex: 1;
  }
  .trunc {
    margin: 0;
    color: var(--ink-3);
    text-wrap: pretty;
  }
  .headline, .excerpt {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .byline {
    margin-top: calc(-1 * var(--space-3));
    color: var(--ink-3);
  }
  .byline > * {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .byline strong {
    max-width: 65%;
  }
  section :global(.btn.disclosure) {
    width: 100%;
    height: var(--control-lg);
    padding-inline: var(--space-3);
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
    color: var(--ink);
  }
  :global(.disclosure) .meta {
    margin-inline-start: auto;
    font-weight: var(--weight-regular);
  }
  .excerpt, .full {
    margin: 0 var(--space-3) var(--space-3);
    color: var(--ink-2);
  }
  .full {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: calc(6 * var(--leading-base));
    overflow-y: auto;
    overscroll-behavior: contain;
  }
  footer {
    display: grid;
    gap: var(--space-3);
    padding: 0 var(--space-5) var(--space-5);
  }
  .help {
    justify-content: space-between;
    color: var(--ink-2);
  }
  .actions {
    display: grid;
    grid-auto-flow: column;
    grid-template-columns: 1fr;
    gap: var(--space-2);
  }
  .sent {
    height: var(--control-lg);
    justify-content: center;
    color: var(--gain-text);
    font-weight: var(--weight-medium);
  }
  .loading {
    padding: var(--space-12) var(--space-5);
    text-align: center;
  }
</style>
