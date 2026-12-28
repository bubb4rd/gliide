<!--
  Settings → Sync: connect a private GitHub repository for backup, selective restore (2C-2 Split Connect), and
  two-way sync across devices. Tokens live only in the OS keychain; public repos are always refused.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import ArrowUpToLine from "@lucide/svelte/icons/arrow-up-to-line";
  import Download from "@lucide/svelte/icons/download";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import FileLock from "@lucide/svelte/icons/file-lock";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import {
    appError,
    syncDisconnect,
    syncNow,
    syncPush,
    syncStatus,
    type SyncActionResult,
    type SyncConflictChoice,
    type SyncConflictView,
    type SyncRestoreResult,
    type SyncStatusView,
  } from "$lib/api";
  import SyncRestore from "$lib/SyncRestore.svelte";
  import { app } from "$lib/stores/app.svelte";
  import { feed } from "$lib/stores/feed.svelte";
  import { Badge, Button, Card, Icon, Segmented, toast } from "$lib/ui";

  let status = $state<SyncStatusView | null>(app.sync);
  let loading = $state(app.sync === null);
  let busy = $state<"sync" | "push" | "disconnect" | null>(null);
  let showSplit = $state(false);
  let error = $state<string | null>(app.sync?.error ?? null);
  let conflicts = $state<SyncConflictView[]>(app.sync?.conflicts ?? []);
  let choices = $state<Record<string, SyncConflictChoice>>(
    Object.fromEntries((app.sync?.conflicts ?? []).map((c) => [c.path, "keep-local" as SyncConflictChoice])),
  );

  const connected = $derived(!!status?.hasToken && !!status?.repoOwner && !!status?.repoName);
  const hasLocalData = $derived(!!app.library?.bank || app.applications.length > 0);

  // Stay in sync with live background sync updates (launch/focus pull, debounced auto-push, conflicts).
  $effect(() => {
    const live = app.sync;
    if (!live) return;
    status = live;
    loading = false;
    if (busy === null) {
      error = live.error;
      if (live.conflicts.length > 0) {
        conflicts = live.conflicts;
        const prevChoices = untrack(() => choices);
        const next: Record<string, SyncConflictChoice> = {};
        for (const c of live.conflicts) next[c.path] = prevChoices[c.path] ?? "keep-local";
        choices = next;
      } else if (untrack(() => conflicts.length) > 0 && live.state !== "attention") {
        conflicts = [];
        choices = {};
      }
    }
  });

  onMount(async () => {
    try {
      const fresh = await syncStatus();
      status = fresh;
      app.putSyncStatus(fresh);
    } catch (e) {
      error = appError(e).message;
    } finally {
      loading = false;
    }
  });

  async function refreshAppAfterPull() {
    await Promise.all([
      app.loadSettings(),
      app.refreshLibrary(),
      app.refreshJobs(),
      app.refreshApplications(),
      app.refreshLogos(),
      feed.refresh(),
    ]);
  }

  async function handleSyncNow(withResolutions = false) {
    if (busy) return;
    busy = "sync";
    error = null;
    try {
      const res = await syncNow(withResolutions ? choices : {});
      status = res.status;
      if (res.outcome === "conflicts") {
        conflicts = res.conflicts;
        choices = Object.fromEntries(res.conflicts.map((c) => [c.path, "keep-local" as SyncConflictChoice]));
      } else {
        conflicts = [];
        choices = {};
        if (res.outcome === "pulled" || res.outcome === "merged") {
          await refreshAppAfterPull();
        }
        toast(res.message, { tone: res.outcome === "up-to-date" ? "neutral" : "gain" });
      }
    } catch (e) {
      error = appError(e).message;
    } finally {
      busy = null;
    }
  }

  async function handlePush() {
    if (busy) return;
    busy = "push";
    error = null;
    try {
      const res = await syncPush(null);
      status = res.status;
      toast(res.message, { tone: "gain" });
    } catch (e) {
      error = appError(e).message;
    } finally {
      busy = null;
    }
  }

  async function handleDisconnect(forgetToken: boolean) {
    if (busy) return;
    busy = "disconnect";
    error = null;
    try {
      status = await syncDisconnect(forgetToken);
      conflicts = [];
      choices = {};
      showSplit = false;
      toast(forgetToken ? "Signed out of GitHub and disconnected." : "Disconnected repository.", { tone: "neutral" });
    } catch (e) {
      error = appError(e).message;
    } finally {
      busy = null;
    }
  }

  async function handleRestored(res: SyncRestoreResult) {
    status = res.status;
    showSplit = false;
    conflicts = [];
    await refreshAppAfterPull();
  }

  function handleConnected(res: SyncActionResult) {
    status = res.status;
    showSplit = false;
  }

  function visit(url: string) {
    openUrl(url).catch((e) => toast(`Couldn’t open ${url}: ${appError(e).message}`, { tone: "danger" }));
  }

  function relativeTime(iso: string | null | undefined): string {
    if (!iso) return "Not synced yet";
    const ms = Date.now() - Date.parse(iso);
    if (!Number.isFinite(ms) || ms < 0) return "Synced recently";
    const mins = Math.floor(ms / 60_000);
    if (mins < 1) return "Synced just now";
    if (mins < 60) return `Synced ${mins}m ago`;
    const hrs = Math.floor(mins / 60);
    if (hrs < 24) return `Synced ${hrs}h ago`;
    const days = Math.floor(hrs / 24);
    if (days < 30) return `Synced ${days}d ago`;
    return `Synced ${new Date(iso).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" })}`;
  }
</script>

{#if loading}
  <p class="meta">Checking GitHub sync status…</p>
{:else if !connected || showSplit}
  <SyncRestore
    mode="settings"
    {hasLocalData}
    initialStatus={status}
    onrestored={handleRestored}
    onconnected={handleConnected}
    onback={connected ? () => (showSplit = false) : undefined}
  />
{:else if status}
  <div class="sync">
    <Card>
      <div class="rows">
        <div class="repo-head">
          <span class="repo-tile" aria-hidden="true"><Icon icon={FileLock} size={16} weight="medium" /></span>
          <div class="repo-info">
            <div class="repo-title">
              <span class="repo-name">{status.repoOwner}/{status.repoName}</span>
              <Badge tone="gain" dot>Private</Badge>
            </div>
            <p class="repo-sub">
              {#if status.login}@{status.login} · {/if}{status.branch ?? "main"} · {relativeTime(status.lastSyncedAt)}
              {#if status.state === "syncing"}
                · Syncing…
              {:else if status.pendingFiles > 0}
                · {status.pendingFiles} {status.pendingFiles === 1 ? "file" : "files"} pending (auto-syncing)
              {:else if status.dirty}
                · Unsynced changes
              {:else if status.state === "offline"}
                · Offline
              {/if}
            </p>
          </div>
          {#if status.htmlUrl}
            <Button size="sm" variant="ghost" iconEnd={ExternalLink} onclick={() => visit(status!.htmlUrl!)}>
              GitHub
            </Button>
          {/if}
        </div>

        <div class="actions">
          <Button
            variant="primary"
            size="sm"
            icon={RefreshCw}
            disabled={busy !== null || status.state === "syncing"}
            onclick={() => void handleSyncNow(false)}
          >
            {busy === "sync" || status.state === "syncing" ? "Syncing…" : "Sync now"}
          </Button>
          <Button
            size="sm"
            icon={ArrowUpToLine}
            disabled={busy !== null || status.state === "syncing"}
            onclick={handlePush}
          >
            {busy === "push" ? "Backing up…" : "Push backup"}
          </Button>
          <Button size="sm" icon={Download} disabled={busy !== null || status.state === "syncing"} onclick={() => (showSplit = true)}>
            Restore or change repo…
          </Button>
        </div>
      </div>
    </Card>

    {#if error}
      <p class="problem" role="alert"><Icon icon={TriangleAlert} size={14} /> <span>{error}</span></p>
    {/if}

    {#if conflicts.length > 0}
      <Card>
        <div class="conflicts">
          <div class="conflicts__head">
            <span class="conflicts__title">Resolve changes before syncing</span>
            <Badge tone="warn" dot>{conflicts.length} {conflicts.length === 1 ? "file" : "files"}</Badge>
          </div>
          <ul class="conflict-list">
            {#each conflicts as c (c.path)}
              <li class="conflict-row">
                <div class="conflict-copy">
                  <span class="conflict-path">{c.path}</span>
                  <span class="conflict-detail">{c.detail}</span>
                </div>
                <Segmented
                  label="Version to keep for {c.path}"
                  value={choices[c.path] ?? "keep-local"}
                  options={[
                    { value: "keep-local" as SyncConflictChoice, label: "This device" },
                    { value: "keep-remote" as SyncConflictChoice, label: "GitHub" },
                    ...(c.canKeepBoth ? [{ value: "keep-both" as SyncConflictChoice, label: "Keep both" }] : []),
                  ]}
                  onchange={(v) => (choices = { ...choices, [c.path]: v })}
                />
              </li>
            {/each}
          </ul>
          <div class="conflicts__actions">
            <Button variant="primary" size="sm" disabled={busy !== null} onclick={() => void handleSyncNow(true)}>
              {busy === "sync" ? "Applying…" : "Apply & finish sync"}
            </Button>
            <Button size="sm" variant="ghost" disabled={busy !== null} onclick={() => (conflicts = [])}>
              Cancel
            </Button>
          </div>
        </div>
      </Card>
    {/if}

    <div class="foot">
      <p class="meta">
        Token stored in {status.keychainLabel}. Disconnecting leaves both your local data and GitHub untouched.
      </p>
      <div class="foot__actions">
        <Button size="sm" variant="ghost" disabled={busy !== null} onclick={() => void handleDisconnect(false)}>
          Disconnect repo
        </Button>
        <Button size="sm" variant="ghost" disabled={busy !== null} onclick={() => void handleDisconnect(true)}>
          Sign out
        </Button>
      </div>
    </div>
  </div>
{/if}

<style>
  .sync {
    display: grid;
    gap: var(--space-4);
  }
  .rows {
    display: grid;
  }
  .rows > :global(* + *) {
    border-top: 1px solid var(--line);
  }
  .repo-head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-5);
  }
  .repo-tile {
    display: flex;
    flex: none;
    width: 32px;
    height: 32px;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-md);
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .repo-info {
    display: grid;
    gap: var(--space-0-5);
    flex: 1;
    min-width: 0;
  }
  .repo-title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .repo-name {
    font-weight: var(--weight-medium);
    color: var(--ink);
  }
  .repo-sub {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-3);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-5);
  }
  .problem {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
  }
  .conflicts {
    display: grid;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-5);
  }
  .conflicts__head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .conflicts__title {
    font-weight: var(--weight-medium);
    color: var(--ink);
  }
  .conflict-list {
    display: grid;
    gap: var(--space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .conflict-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding-top: var(--space-3);
    border-top: 1px solid var(--line);
  }
  .conflict-copy {
    display: grid;
    gap: var(--space-0-5);
    min-width: 0;
  }
  .conflict-path {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    color: var(--ink);
  }
  .conflict-detail {
    font-size: var(--text-sm);
    color: var(--ink-2);
  }
  .conflicts__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    padding-top: var(--space-2);
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .foot p {
    margin: 0;
  }
  .foot__actions {
    display: flex;
    align-items: center;
    gap: var(--space-1);
  }
</style>
