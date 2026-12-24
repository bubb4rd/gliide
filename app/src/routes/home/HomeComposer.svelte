<!--
  Home agent composer: multiline input with `@` workspace mentions (masters, bank sections/entries/skills,
  applications), `/` quick commands, `+` import/paste menu, active Tailoring model mark, and Send / Stop.
-->
<script lang="ts">
  import Archive from "@lucide/svelte/icons/archive";
  import ArrowUp from "@lucide/svelte/icons/arrow-up";
  import AtSign from "@lucide/svelte/icons/at-sign";
  import Briefcase from "@lucide/svelte/icons/briefcase";
  import ClipboardPaste from "@lucide/svelte/icons/clipboard-paste";
  import FileText from "@lucide/svelte/icons/file-text";
  import FileUp from "@lucide/svelte/icons/file-up";
  import Plus from "@lucide/svelte/icons/plus";
  import Quote from "@lucide/svelte/icons/quote";
  import Slash from "@lucide/svelte/icons/slash";
  import Square from "@lucide/svelte/icons/square";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import UserRound from "@lucide/svelte/icons/user-round";
  import X from "@lucide/svelte/icons/x";
  import type { HomeMention, HomeMentionKind } from "$lib/api";
  import { makerIcon } from "$lib/agents";
  import { chooseResume } from "$lib/import";
  import { modelName } from "$lib/models";
  import { paste } from "$lib/paste.svelte";
  import { app } from "$lib/stores/app.svelte";
  import { home } from "$lib/stores/home.svelte";
  import { Button, CompanyMark, Icon, Popover, tip } from "$lib/ui";

  interface Props {
    value?: string;
    mentions?: HomeMention[];
    busy?: boolean;
    placeholder?: string;
    prominent?: boolean;
    onsend: (message: string, mentions: HomeMention[]) => unknown;
    onstop?: () => unknown;
    onup?: () => unknown;
  }

  let {
    value = $bindable(""),
    mentions = $bindable<HomeMention[]>([]),
    busy = false,
    placeholder = "Ask gliide to update your experience bank, edit a resume, log an interview…",
    prominent = false,
    onsend,
    onstop,
    onup,
  }: Props = $props();

  interface SlashItem {
    cmd: string;
    label: string;
    template: string;
  }

  const SLASH_ITEMS: SlashItem[] = [
    { cmd: "/profile", label: "Review LinkedIn or social bio", template: "Review my LinkedIn or social profile against my experience bank, master resumes, and saved jobs, and suggest high-impact edits." },
    { cmd: "/cert", label: "Add a certification to resumes", template: "Add my certification to my bank and master resumes: " },
    { cmd: "/skill", label: "Add or remove skills", template: "Add these skills to my experience bank and resume: " },
    { cmd: "/resume", label: "Update or clone a master resume", template: "Update my master resume to " },
    { cmd: "/template", label: "Create a custom resume template", template: "Create a custom Typst resume template based on classic-serif with " },
    { cmd: "/gaps", label: "Review top gaps across saved jobs", template: "What skills or certifications are missing most across my saved jobs, and how should I update my master resumes?" },
    { cmd: "/round", label: "Log an interview round", template: "Schedule an interview round for " },
    { cmd: "/story", label: "Capture a STAR story", template: "Save a STAR interview story about " },
  ];

  let field = $state<HTMLTextAreaElement>();
  let menuKind = $state<"mention" | "quote" | "slash" | "attach" | null>(null);
  let menuQuery = $state("");
  let menuIndex = $state(0);
  let attachBtn = $state<HTMLButtonElement>();

  $effect(() => {
    if (!home.pendingDraft) return;
    const text = home.takeDraft();
    if (text) prefill(text);
  });

  $effect(() => {
    if (!home.pendingMentions.length) return;
    const incoming = home.takeMentions();
    if (incoming.length) attachMentions(incoming);
  });

  const route = $derived(app.routes.tailor);
  const servedId = $derived(app.models[route.model] || route.model);
  const modelIcon = $derived(makerIcon(servedId) ?? route.info.icon);
  const modelLabel = $derived(servedId ? modelName(servedId) : route.info.name);
  const canSend = $derived(!busy && value.trim().length > 0);

  interface MentionOption {
    mention: HomeMention;
    meta: string;
  }

  function shortDate(iso: string): string {
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "";
    return d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
  }

  function profileMeta(pageCount: number, capturedAt: string): string {
    const parts: string[] = [];
    if (pageCount > 1) parts.push(`${pageCount} pages`);
    const when = shortDate(capturedAt);
    if (when) parts.push(when);
    return parts.join(" · ") || "profile";
  }

  /** Workspace items available for `@` mention chips. */
  const mentionCandidates = $derived.by<MentionOption[]>(() => {
    const list: MentionOption[] = [];
    for (const p of home.profiles) {
      list.push({
        mention: { kind: "profile", id: p.id, label: p.label },
        meta: profileMeta(p.pages.length, p.capturedAt),
      });
    }
    for (const m of app.library?.masters ?? []) {
      list.push({ mention: { kind: "master", id: m.id, label: m.title }, meta: "master" });
    }
    for (const sec of app.library?.sections ?? []) {
      list.push({ mention: { kind: "section", id: sec.id, label: sec.title }, meta: "section" });
      for (const e of sec.entries) {
        const kind = sec.kind === "skills" ? "skill" : "entry";
        list.push({ mention: { kind, id: e.id, label: e.name }, meta: kind });
      }
    }
    for (const a of app.applications.slice(0, 12)) {
      list.push({
        mention: { kind: "application", id: a.id, label: `${a.company} · ${a.role}` },
        meta: "application",
      });
    }
    return list;
  });

  const filteredMentions = $derived.by(() => {
    const q = menuQuery.trim().toLowerCase();
    return mentionCandidates
      .filter((c) => !mentions.some((x) => x.kind === c.mention.kind && x.id === c.mention.id))
      .filter((c) => !q || c.mention.label.toLowerCase().includes(q) || c.meta.toLowerCase().includes(q))
      .slice(0, 8);
  });

  interface QuoteCandidate {
    entryId: string;
    entryName: string;
    line: string;
  }

  const quoteCandidates = $derived.by<QuoteCandidate[]>(() => {
    const out: QuoteCandidate[] = [];
    for (const sec of app.library?.sections ?? []) {
      for (const e of sec.entries) {
        if (e.lead) {
          out.push({ entryId: e.id, entryName: e.name, line: e.lead });
        }
      }
    }
    return out;
  });

  const filteredQuotes = $derived.by(() => {
    const q = menuQuery.trim().toLowerCase();
    return quoteCandidates
      .filter((c) => !q || c.line.toLowerCase().includes(q) || c.entryName.toLowerCase().includes(q))
      .slice(0, 8);
  });

  const filteredSlash = $derived.by(() => {
    const q = menuQuery.trim().toLowerCase();
    return SLASH_ITEMS.filter((s) => !q || s.cmd.includes(q) || s.label.toLowerCase().includes(q));
  });

  export function focus() {
    field?.focus();
  }

  export function attachMentions(extra: HomeMention[]) {
    const next = [...mentions];
    let changed = false;
    for (const m of extra) {
      if (!next.some((x) => x.kind === m.kind && x.id === m.id)) {
        next.push(m);
        changed = true;
      }
    }
    if (changed) mentions = next;
    requestAnimationFrame(() => field?.focus());
  }

  export function prefill(text: string, extraMentions?: HomeMention[]) {
    if (extraMentions?.length) attachMentions(extraMentions);
    value = text;
    requestAnimationFrame(() => {
      if (!field) return;
      field.focus();
      field.setSelectionRange(text.length, text.length);
      autosize();
    });
  }

  function autosize() {
    if (!field) return;
    field.style.height = "auto";
    field.style.height = `${Math.min(field.scrollHeight, 180)}px`;
  }

  $effect(() => {
    void value;
    autosize();
  });

  function detectTrigger() {
    if (!field) return;
    const pos = field.selectionStart ?? value.length;
    const before = value.slice(0, pos);
    const atMatch = before.match(/(?:^|\s)@([^\s@]*)$/);
    if (atMatch) {
      menuKind = "mention";
      menuQuery = atMatch[1];
      menuIndex = 0;
      return;
    }
    const quoteMatch = before.match(/(?:^|\s)"([^"\n]*)$/);
    if (quoteMatch) {
      menuKind = "quote";
      menuQuery = quoteMatch[1];
      menuIndex = 0;
      return;
    }
    const slashMatch = before.match(/^\/([^\s]*)$/);
    if (slashMatch) {
      menuKind = "slash";
      menuQuery = slashMatch[1];
      menuIndex = 0;
      return;
    }
    if (menuKind === "mention" || menuKind === "quote" || menuKind === "slash") {
      menuKind = null;
      menuQuery = "";
    }
  }

  function pickQuote(c: QuoteCandidate) {
    if (!mentions.some((x) => x.kind === "entry" && x.id === c.entryId)) {
      mentions = [...mentions, { kind: "entry", id: c.entryId, label: c.entryName }];
    }
    const quoted = `“${c.line}” `;
    if (field) {
      const pos = field.selectionStart ?? value.length;
      const before = value
        .slice(0, pos)
        .replace(/(?:^|\s)"[^"\n]*$/, (match) => (match.startsWith(" ") ? " " : ""));
      const after = value.slice(pos);
      value = `${before}${quoted}${after}`;
    } else {
      value = `${value}${quoted}`;
    }
    menuKind = null;
    menuQuery = "";
    requestAnimationFrame(() => {
      field?.focus();
      autosize();
    });
  }

  function pickMention(m: HomeMention) {
    if (!mentions.some((x) => x.kind === m.kind && x.id === m.id)) {
      mentions = [...mentions, m];
    }
    // Strip the trailing `@query` token from the input cleanly.
    if (field) {
      const pos = field.selectionStart ?? value.length;
      const before = value.slice(0, pos).replace(/(?:^|\s)@[^\s@]*$/, (match) => (match.startsWith(" ") ? " " : ""));
      const after = value.slice(pos);
      value = `${before}${after}`;
    }
    menuKind = null;
    menuQuery = "";
    field?.focus();
  }

  function pickSlash(item: SlashItem) {
    value = item.template;
    menuKind = null;
    menuQuery = "";
    requestAnimationFrame(() => {
      if (!field) return;
      field.focus();
      field.setSelectionRange(value.length, value.length);
      autosize();
    });
  }

  function removeMention(m: HomeMention) {
    mentions = mentions.filter((x) => !(x.kind === m.kind && x.id === m.id));
    field?.focus();
  }

  function submit() {
    if (!canSend) return;
    const msg = value.trim();
    const attached = [...mentions];
    value = "";
    mentions = [];
    menuKind = null;
    menuQuery = "";
    if (field) field.style.height = "auto";
    void onsend(msg, attached);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (menuKind === "mention" || menuKind === "quote" || menuKind === "slash") {
      const len =
        menuKind === "mention"
          ? filteredMentions.length
          : menuKind === "quote"
            ? filteredQuotes.length
            : filteredSlash.length;
      if (e.key === "ArrowDown" && len) {
        e.preventDefault();
        menuIndex = (menuIndex + 1) % len;
        return;
      }
      if (e.key === "ArrowUp" && len) {
        e.preventDefault();
        menuIndex = (menuIndex - 1 + len) % len;
        return;
      }
      if ((e.key === "Enter" || e.key === "Tab") && len) {
        e.preventDefault();
        if (menuKind === "mention") pickMention(filteredMentions[menuIndex].mention);
        else if (menuKind === "quote") pickQuote(filteredQuotes[menuIndex]);
        else pickSlash(filteredSlash[menuIndex]);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        menuKind = null;
        return;
      }
    }

    if (e.key === "Backspace" && !value && mentions.length) {
      e.preventDefault();
      mentions = mentions.slice(0, -1);
      return;
    }
    if (e.key === "ArrowUp" && !value && onup) {
      e.preventDefault();
      onup();
      return;
    }
    if (e.key === "Escape" && busy && onstop) {
      e.preventDefault();
      onstop();
      return;
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      submit();
    }
  }

  function mentionIcon(kind: HomeMentionKind) {
    if (kind === "profile") return UserRound;
    if (kind === "master") return FileText;
    if (kind === "application") return Briefcase;
    return Archive;
  }
</script>

<div class={["composer", prominent && "composer--prominent"]}>
  {#if menuKind === "mention" || menuKind === "quote" || menuKind === "slash"}
    <div
      class="popup"
      role="listbox"
      aria-label={menuKind === "mention" ? "Mention workspace item" : menuKind === "quote" ? "Quote a bullet" : "Quick commands"}
    >
      {#if menuKind === "mention"}
        {#each filteredMentions as opt, i (`${opt.mention.kind}-${opt.mention.id}`)}
          <button
            type="button"
            class={["popup-item", i === menuIndex && "popup-item--active"]}
            role="option"
            aria-selected={i === menuIndex}
            onpointerenter={(e) => e.pointerType === "mouse" && (menuIndex = i)}
            onclick={() => pickMention(opt.mention)}
          >
            <Icon icon={mentionIcon(opt.mention.kind)} size={14} />
            <span class="popup-item__label">{opt.mention.label}</span>
            <span class="meta">{opt.meta}</span>
          </button>
        {:else}
          <p class="popup-empty meta">No matching profiles, masters, entries, or applications.</p>
        {/each}
      {:else if menuKind === "quote"}
        {#each filteredQuotes as q, i (q.entryId)}
          <button
            type="button"
            class={["popup-item", i === menuIndex && "popup-item--active"]}
            role="option"
            aria-selected={i === menuIndex}
            onpointerenter={(e) => e.pointerType === "mouse" && (menuIndex = i)}
            onclick={() => pickQuote(q)}
          >
            <Icon icon={Quote} size={14} />
            <span class="popup-item__label">{q.line}</span>
            <span class="meta">{q.entryName}</span>
          </button>
        {:else}
          <p class="popup-empty meta">No bullets in your experience bank yet.</p>
        {/each}
      {:else}
        {#each filteredSlash as item, i (item.cmd)}
          <button
            type="button"
            class={["popup-item", i === menuIndex && "popup-item--active"]}
            role="option"
            aria-selected={i === menuIndex}
            onpointerenter={(e) => e.pointerType === "mouse" && (menuIndex = i)}
            onclick={() => pickSlash(item)}
          >
            <span class="popup-item__cmd">{item.cmd}</span>
            <span class="popup-item__label">{item.label}</span>
          </button>
        {:else}
          <p class="popup-empty meta">No matching command.</p>
        {/each}
      {/if}
    </div>
  {/if}

  {#if mentions.length}
    <div class="chips" aria-label="Mentioned items">
      {#each mentions as m (`${m.kind}-${m.id}`)}
        <span class="chip">
          <Icon icon={mentionIcon(m.kind)} size={12} />
          <span class="chip__label">{m.label}</span>
          <button
            type="button"
            class="chip__remove"
            aria-label="Remove {m.label}"
            onclick={() => removeMention(m)}
          >
            <Icon icon={X} size={12} />
          </button>
        </span>
      {/each}
    </div>
  {/if}

  <textarea
    bind:this={field}
    bind:value
    rows={prominent ? 2 : 1}
    class="field"
    {placeholder}
    aria-label="Message gliide"
    oninput={detectTrigger}
    {onkeydown}
  ></textarea>

  <footer class="bar">
    <div class="tools">
      <Button
        variant="ghost"
        size="sm"
        square
        icon={AtSign}
        aria-label="Mention a profile, resume, entry, or application"
        onclick={() => {
          menuKind = menuKind === "mention" ? null : "mention";
          menuQuery = "";
          menuIndex = 0;
          field?.focus();
        }}
        {@attach tip("Mention a profile, resume, entry, or job (@)")}
      />
      <Button
        variant="ghost"
        size="sm"
        square
        icon={Quote}
        aria-label="Quote a bullet from your bank"
        onclick={() => {
          menuKind = menuKind === "quote" ? null : "quote";
          menuQuery = "";
          menuIndex = 0;
          field?.focus();
        }}
        {@attach tip('Quote a line (")')}
      />
      <Button
        variant="ghost"
        size="sm"
        square
        icon={Slash}
        aria-label="Quick commands"
        onclick={() => {
          menuKind = menuKind === "slash" ? null : "slash";
          menuQuery = "";
          menuIndex = 0;
          field?.focus();
        }}
        {@attach tip("Quick commands (/)")}
      />
      <Button
        bind:element={attachBtn}
        variant="ghost"
        size="sm"
        square
        icon={Plus}
        aria-label="Import resume or paste posting"
        aria-expanded={menuKind === "attach"}
        onclick={() => (menuKind = menuKind === "attach" ? null : "attach")}
        {@attach tip("Import resume or paste posting")}
      />
      <Popover open={menuKind === "attach"} anchor={attachBtn} placement="top-start" onclose={() => (menuKind = null)}>
        <div class="attach-menu">
          <button
            type="button"
            class="popup-item"
            onclick={() => {
              menuKind = null;
              void chooseResume(app.settings?.exportDir);
            }}
          >
            <Icon icon={FileUp} size={14} />
            <span class="popup-item__label">Import resume file…</span>
          </button>
          <button
            type="button"
            class="popup-item"
            onclick={() => {
              menuKind = null;
              void paste.run();
            }}
          >
            <Icon icon={ClipboardPaste} size={14} />
            <span class="popup-item__label">Paste job posting from clipboard</span>
          </button>
          <hr class="attach-rule" />
          {#if home.profiles.length}
            <p class="attach-head label">Saved profiles</p>
            {#each home.profiles as p (p.id)}
              <div class="attach-profile">
                <button
                  type="button"
                  class="popup-item"
                  onclick={() => {
                    menuKind = null;
                    attachMentions([{ kind: "profile", id: p.id, label: p.label }]);
                  }}
                >
                  <Icon icon={UserRound} size={14} />
                  <span class="popup-item__label">{p.label}</span>
                  <span class="meta">{profileMeta(p.pages.length, p.capturedAt)}</span>
                </button>
                <Button
                  variant="ghost"
                  size="sm"
                  square
                  icon={Trash2}
                  aria-label="Remove {p.label}"
                  onclick={() => {
                    mentions = mentions.filter((m) => !(m.kind === "profile" && m.id === p.id));
                    void home.deleteProfile(p.id);
                  }}
                  {@attach tip("Forget clipped profile")}
                />
              </div>
            {/each}
          {:else}
            <button
              type="button"
              class="popup-item"
              onclick={() => {
                menuKind = null;
                prefill("Help me improve my LinkedIn and social bios based on my experience bank, master resumes, and saved jobs.");
              }}
            >
              <Icon icon={UserRound} size={14} />
              <span class="popup-item__label">Review LinkedIn or social bio</span>
            </button>
          {/if}
        </div>
      </Popover>
    </div>

    <span class="model meta" {@attach tip(`Tailoring route: ${route.info.name} · ${modelLabel}`)}>
      <CompanyMark size={16} src={modelIcon} />
      <span class="model__name">{modelLabel}</span>
    </span>

    {#if busy && onstop}
      <Button variant="default" size="sm" square icon={Square} aria-label="Stop" onclick={onstop} {@attach tip("Stop (Esc)")} />
    {:else}
      <Button
        variant="primary"
        size="sm"
        square
        icon={ArrowUp}
        aria-label="Send"
        disabled={!canSend}
        onclick={submit}
        {@attach tip("Send (⏎)")}
      />
    {/if}
  </footer>
</div>

<style>
  .composer {
    position: relative;
    display: grid;
    gap: var(--space-1-5);
    padding: var(--space-3) var(--space-3) var(--space-2);
    border: 1px solid transparent;
    border-radius: var(--radius-lg);
    background: var(--surface);
    box-shadow: var(--shadow-border);
    transition:
      border-color var(--dur-fast) var(--ease-out),
      box-shadow var(--dur-fast) var(--ease-out);
  }
  .composer--prominent {
    padding: var(--space-3) var(--space-3) var(--space-2);
  }
  @media (hover: hover) {
    .composer:not(:focus-within):hover {
      box-shadow: var(--shadow-border-hover);
    }
  }
  .composer:focus-within {
    border-color: var(--accent);
    box-shadow: var(--shadow-border), var(--focus-ring);
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    max-width: 240px;
    padding: var(--space-0-5) var(--space-1) var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-full);
    background: var(--accent-soft);
    color: var(--accent-text);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
  }
  .chip__label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip__remove {
    display: inline-grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border: 0;
    border-radius: var(--radius-full);
    background: transparent;
    color: var(--accent-text);
    cursor: default;
  }
  @media (hover: hover) {
    .chip__remove:hover {
      background: var(--hover);
    }
  }

  .field {
    width: 100%;
    min-height: 24px;
    max-height: 180px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--ink);
    font: inherit;
    font-size: var(--text-md);
    line-height: var(--leading-md);
    letter-spacing: var(--tracking-md);
    resize: none;
    outline: none;
  }
  .field::placeholder {
    color: var(--ink-3);
  }

  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding-top: var(--space-1);
  }
  .tools {
    display: flex;
    align-items: center;
    gap: var(--space-0-5);
  }
  .model {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
    margin-inline-start: auto;
    min-width: 0;
  }
  .model__name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .popup {
    position: absolute;
    inset-inline: 0;
    inset-block-end: calc(100% + var(--space-2));
    z-index: 15;
    display: grid;
    gap: var(--space-0-5);
    max-height: 240px;
    padding: var(--space-1-5);
    overflow: auto;
    overscroll-behavior: contain;
    border: 1px solid transparent;
    border-radius: var(--radius-lg);
    background: var(--surface);
    box-shadow: var(--shadow-popover);
  }
  .attach-menu {
    display: grid;
    gap: var(--space-0-5);
    min-width: 248px;
    padding: var(--space-1-5);
  }
  .attach-rule {
    width: 100%;
    height: 1px;
    margin: var(--space-1) 0;
    border: 0;
    background: var(--line);
  }
  .attach-head {
    margin: 0;
    padding: var(--space-0-5) var(--space-2);
  }
  .attach-profile {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
  }
  .attach-profile .popup-item {
    flex: 1;
    min-width: 0;
  }
  .popup-item {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-1-5) var(--space-2);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--ink);
    font: inherit;
    text-align: start;
    cursor: default;
    transition: background-color var(--dur-instant) var(--ease-out);
  }
  .popup-item--active {
    background: var(--selected);
  }
  @media (hover: hover) {
    .popup-item:not(.popup-item--active):hover {
      background: var(--hover);
    }
  }
  .popup-item__cmd {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    color: var(--accent-text);
  }
  .popup-item__label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .popup-empty {
    margin: 0;
    padding: var(--space-2);
  }
</style>
