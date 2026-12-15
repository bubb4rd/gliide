<!--
  GitHub private-repo Split Connect (2C-2): unified two-pane card for connecting a private GitHub repository,
  previewing the validated backup manifest (bank, masters, stories, applications, latest commit), and selectively
  restoring categories onto this device—or creating a new private backup repo in Settings.
  Shared between `/welcome` (Step 2: Experience) and `Settings → Sync`.
-->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import Check from "@lucide/svelte/icons/check";
  import Copy from "@lucide/svelte/icons/copy";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import FileLock from "@lucide/svelte/icons/file-lock";
  import Plus from "@lucide/svelte/icons/plus";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import {
    appError,
    syncAuthPat,
    syncConnectAndPush,
    syncCreateRepo,
    syncDevicePoll,
    syncDeviceStart,
    syncDisconnect,
    syncListRepos,
    syncPreviewRepo,
    syncRestoreRepo,
    syncStatus,
    type SyncAccountView,
    type SyncActionResult,
    type SyncDeviceStart,
    type SyncImportSelection,
    type SyncRepoOption,
    type SyncRepoPreview,
    type SyncRestoreMode,
    type SyncRestoreResult,
    type SyncStatusView,
  } from "$lib/api";
  import { fmtKbd } from "$lib/platform";
  import { Badge, Button, Card, Checkbox, Icon, Input, Segmented, toast } from "$lib/ui";

  interface Props {
    /** Onboarding shows the Step 2 footer (`Back` + `Restore to this device ⏎`); Settings adds repo creation & merge/replace. */
    mode?: "onboarding" | "settings";
    /** True when the device already holds local career data (surfaces Replace vs Merge in Settings). */
    hasLocalData?: boolean;
    /** Optional pre-loaded status so Settings doesn't re-fetch twice. */
    initialStatus?: SyncStatusView | null;
    onrestored?: (result: SyncRestoreResult) => void;
    onconnected?: (result: SyncActionResult) => void;
    onback?: () => void;
  }

  let {
    mode = "onboarding",
    hasLocalData = false,
    initialStatus = null,
    onrestored,
    onconnected,
    onback,
  }: Props = $props();

  const NEW_PAT_URL =
    "https://github.com/settings/personal-access-tokens/new?name=gliide-sync&description=Private+gliide+career+data+sync&contents=write";

  const AUTH_TABS: { value: "device" | "pat"; label: string }[] = [
    { value: "device", label: "GitHub sign-in" },
    { value: "pat", label: "Personal access token" },
  ];

  const RESTORE_MODES: { value: SyncRestoreMode; label: string }[] = [
    { value: "replace", label: "Replace local" },
    { value: "upsert", label: "Merge with local" },
  ];

  let status = $state<SyncStatusView | null>(null);
  let account = $state<SyncAccountView | null>(null);
  let authTab = $state<"device" | "pat">("pat");
  let patDraft = $state("");
  let authBusy = $state(false);
  let authError = $state<string | null>(null);
  let switchAccount = $state(false);

  // Device flow state
  let device = $state<SyncDeviceStart | null>(null);
  let devicePolling = $state(false);
  let pollTimer: ReturnType<typeof setTimeout> | null = null;
  let copiedCode = $state(false);

  // Repository selection & live preview
  let selectedRepo = $state<{ owner: string; name: string; branch: string | null } | null>(null);
  let pickingRepo = $state(false);
  let customRepoDraft = $state("");
  let newRepoName = $state("gliide-data");
  let creatingRepo = $state(false);
  let preview = $state<SyncRepoPreview | null>(null);
  let previewBusy = $state(false);
  let previewError = $state<string | null>(null);
  let previewSeq = 0;

  // 2C-2 selective restore checkboxes
  let selection = $state<SyncImportSelection>({
    experience: true,
    applications: true,
    preferences: true,
  });
  let restoreMode = $state<SyncRestoreMode>("replace");
  let restoring = $state(false);
  let backingUp = $state(false);

  const plural = (n: number, one: string, many: string) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

  const selectedCount = $derived(
    Number(selection.experience) + Number(selection.applications) + Number(selection.preferences),
  );

  const manifest = $derived(preview?.manifest ?? null);
  const canRestore = $derived(
    !!selectedRepo &&
      !!preview &&
      preview.kind === "gliide-repo" &&
      !preview.validationError &&
      selectedCount > 0 &&
      !restoring &&
      !previewBusy,
  );

  const showAuth = $derived(!status?.hasToken || switchAccount);

  function stopPolling() {
    if (pollTimer) {
      clearTimeout(pollTimer);
      pollTimer = null;
    }
    devicePolling = false;
  }

  onDestroy(() => {
    previewSeq++;
    stopPolling();
  });

  onMount(async () => {
    try {
      status = initialStatus ?? (await syncStatus());
      if (status.deviceFlowAvailable) authTab = "device";
      if (status.hasToken) {
        await loadAccountAndDefaultRepo();
      }
    } catch (e) {
      authError = appError(e).message;
    }
  });

  async function loadAccountAndDefaultRepo(preloadedAccount?: SyncAccountView) {
    const seq = ++previewSeq;
    previewBusy = true;
    previewError = null;
    try {
      const acc = preloadedAccount ?? (await syncListRepos());
      if (seq !== previewSeq) return;
      account = acc;
      switchAccount = false;

      // Auto-pick in priority order: already linked repo -> <login>/gliide-data -> any repo containing "gliide" -> first private repo.
      let pick: { owner: string; name: string; branch: string | null } | null = null;
      if (status?.repoOwner && status?.repoName) {
        pick = { owner: status.repoOwner, name: status.repoName, branch: status.branch ?? null };
      } else {
        const preferred =
          acc.repos.find((r) => r.name.toLowerCase() === "gliide-data") ??
          acc.repos.find((r) => r.name.toLowerCase().includes("gliide")) ??
          acc.repos[0];
        if (preferred) {
          pick = { owner: preferred.owner, name: preferred.name, branch: preferred.defaultBranch };
        }
      }
      if (pick) {
        await selectRepo(pick.owner, pick.name, pick.branch, seq);
      } else {
        selectedRepo = null;
        preview = null;
        pickingRepo = true;
      }
    } catch (e) {
      if (seq !== previewSeq) return;
      const err = appError(e).message;
      previewError = err;
      // If token expired or revoked, let the user re-authenticate cleanly.
      if (err.toLowerCase().includes("rejected the token") || err.toLowerCase().includes("sign in")) {
        switchAccount = true;
        authError = err;
      }
    } finally {
      if (seq === previewSeq) {
        previewBusy = false;
      }
    }
  }

  async function selectRepo(owner: string, name: string, branch: string | null = null, inheritedSeq?: number) {
    const seq = inheritedSeq ?? ++previewSeq;
    const sameRepo =
      selectedRepo?.owner === owner && selectedRepo?.name === name && selectedRepo?.branch === branch;
    selectedRepo = { owner, name, branch };
    pickingRepo = false;
    if (!sameRepo) preview = null;
    previewBusy = true;
    previewError = null;
    try {
      const next = await syncPreviewRepo(owner, name, branch);
      if (seq !== previewSeq) return;
      preview = next;
      if (next.manifest) {
        selection = {
          experience: next.manifest.hasBank || next.manifest.masterTitles.length > 0 || next.manifest.stories > 0,
          applications: next.manifest.applications > 0,
          preferences: next.manifest.hasPreferences,
        };
        // If every bucket is false (e.g. minimal repo), default all on so Restore stays intuitive.
        if (!selection.experience && !selection.applications && !selection.preferences) {
          selection = { experience: true, applications: true, preferences: true };
        }
      }
    } catch (e) {
      if (seq !== previewSeq) return;
      preview = null;
      previewError = appError(e).message;
    } finally {
      if (seq === previewSeq) {
        previewBusy = false;
      }
    }
  }

  async function submitPat() {
    const token = patDraft.trim();
    if (!token || authBusy) return;
    authBusy = true;
    authError = null;
    try {
      const acc = await syncAuthPat(token);
      patDraft = "";
      account = acc;
      status = await syncStatus();
      switchAccount = false;
      await loadAccountAndDefaultRepo(acc);
    } catch (e) {
      authError = appError(e).message;
    } finally {
      authBusy = false;
    }
  }

  async function beginDeviceFlow() {
    if (authBusy) return;
    stopPolling();
    authBusy = true;
    authError = null;
    try {
      device = await syncDeviceStart();
      devicePolling = true;
      schedulePoll(device.deviceCode, device.interval);
    } catch (e) {
      authError = appError(e).message;
    } finally {
      authBusy = false;
    }
  }

  function schedulePoll(deviceCode: string, intervalSecs: number) {
    pollTimer = setTimeout(async () => {
      try {
        const res = await syncDevicePoll(deviceCode, intervalSecs);
        if (res.state === "authorized" && res.account) {
          stopPolling();
          device = null;
          account = res.account;
          status = await syncStatus();
          switchAccount = false;
          await loadAccountAndDefaultRepo(res.account);
        } else {
          schedulePoll(deviceCode, res.nextInterval);
        }
      } catch (e) {
        stopPolling();
        authError = appError(e).message;
      }
    }, Math.max(5, intervalSecs) * 1000);
  }

  async function copyDeviceCode() {
    if (!device) return;
    try {
      await navigator.clipboard.writeText(device.userCode);
      copiedCode = true;
      setTimeout(() => (copiedCode = false), 1800);
    } catch {
      toast("Couldn’t copy the code to the clipboard.", { tone: "danger" });
    }
  }

  async function submitCustomRepo() {
    const raw = customRepoDraft.trim().replace(/^https?:\/\/github\.com\//i, "").replace(/\.git$/i, "");
    const parts = raw.split("/").filter(Boolean);
    const owner = parts.length >= 2 ? parts[0] : account?.login ?? "";
    const name = parts.length >= 2 ? parts[1] : parts[0] ?? "";
    if (!owner || !name) {
      previewError = "Enter a private repository as owner/name (for example, jane/gliide-data).";
      return;
    }
    customRepoDraft = "";
    await selectRepo(owner, name, null);
  }

  async function handleCreateRepo() {
    const name = newRepoName.trim() || "gliide-data";
    if (creatingRepo) return;
    creatingRepo = true;
    previewError = null;
    try {
      const res = await syncCreateRepo(name, null);
      status = res.status;
      toast(res.message, { tone: "gain" });
      onconnected?.(res);
    } catch (e) {
      previewError = appError(e).message;
    } finally {
      creatingRepo = false;
    }
  }

  async function handlePushToEmpty() {
    if (!selectedRepo || backingUp) return;
    backingUp = true;
    previewError = null;
    try {
      const res = await syncConnectAndPush(selectedRepo.owner, selectedRepo.name, selectedRepo.branch);
      status = res.status;
      toast(res.message, { tone: "gain" });
      onconnected?.(res);
    } catch (e) {
      previewError = appError(e).message;
    } finally {
      backingUp = false;
    }
  }

  async function handleRestore() {
    if (!selectedRepo || !canRestore) return;
    restoring = true;
    previewError = null;
    try {
      const effectiveMode: SyncRestoreMode = mode === "onboarding" && !hasLocalData ? "replace" : restoreMode;
      const res = await syncRestoreRepo(
        selectedRepo.owner,
        selectedRepo.name,
        selectedRepo.branch,
        effectiveMode,
        selection,
      );
      status = res.status;
      toast(res.message, { tone: "gain" });
      onrestored?.(res);
    } catch (e) {
      previewError = appError(e).message;
    } finally {
      restoring = false;
    }
  }

  async function handleSwitchAccount() {
    stopPolling();
    switchAccount = true;
    authError = null;
    device = null;
  }

  async function handleForgetAccount() {
    previewSeq++;
    previewBusy = false;
    previewError = null;
    stopPolling();
    try {
      status = await syncDisconnect(true);
      account = null;
      selectedRepo = null;
      preview = null;
      switchAccount = false;
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    }
  }

  function visit(url: string) {
    openUrl(url).catch((e) => toast(`Couldn’t open ${url}: ${appError(e).message}`, { tone: "danger" }));
  }

  function relativeTime(iso: string | null | undefined): string {
    if (!iso) return "";
    const ms = Date.now() - Date.parse(iso);
    if (!Number.isFinite(ms) || ms < 0) return "";
    const mins = Math.floor(ms / 60_000);
    if (mins < 1) return "just now";
    if (mins < 60) return `${mins}m ago`;
    const hrs = Math.floor(mins / 60);
    if (hrs < 24) return `${hrs}h ago`;
    const days = Math.floor(hrs / 24);
    if (days < 30) return `${days}d ago`;
    return new Date(iso).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
  }

  function repoLabel(r: SyncRepoOption) {
    return `${r.owner}/${r.name}`;
  }

  function onPatKey(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      void submitPat();
    }
  }

  function onCustomRepoKey(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      void submitCustomRepo();
    }
  }

  const keychainName = $derived(status?.keychainLabel ?? "your OS keychain");
</script>

{#if showAuth}
  <Card>
    <div class="auth">
      {#if status?.deviceFlowAvailable}
        <Segmented
          options={AUTH_TABS}
          value={authTab}
          label="GitHub authentication method"
          onchange={(v) => {
            authTab = v as "device" | "pat";
            authError = null;
            if (authTab === "device" && !device) void beginDeviceFlow();
            else if (authTab === "pat") stopPolling();
          }}
        />
      {/if}

      {#if authTab === "device" && status?.deviceFlowAvailable}
        <div class="device">
          {#if device}
            <p class="auth__copy">
              Enter this one-time code on GitHub to grant gliide access to your private backup repository.
            </p>
            <div class="code-well">
              <span class="code-well__value num">{device.userCode}</span>
              <Button size="sm" icon={copiedCode ? Check : Copy} onclick={copyDeviceCode}>
                {copiedCode ? "Copied" : "Copy"}
              </Button>
            </div>
            <div class="auth__actions">
              <Button variant="primary" iconEnd={ExternalLink} onclick={() => visit(device!.verificationUri)}>
                Open github.com/login/device
              </Button>
              {#if devicePolling}
                <span class="wait"><span class="wait__dot" aria-hidden="true"></span>Waiting for authorization…</span>
              {/if}
            </div>
          {:else}
            <p class="auth__copy">
              Sign in with GitHub to pick your private backup repository. No agent CLI is required.
            </p>
            <div class="auth__actions">
              <Button variant="primary" disabled={authBusy} onclick={beginDeviceFlow}>
                {authBusy ? "Starting sign-in…" : "Sign in with GitHub"}
              </Button>
            </div>
          {/if}
        </div>
      {:else}
        <div class="pat">
          <div class="pat__head">
            <span class="pat__title">Connect with a Fine-Grained Personal Access Token</span>
            <a
              class="link"
              href={NEW_PAT_URL}
              onclick={(e) => {
                e.preventDefault();
                visit(NEW_PAT_URL);
              }}
            >
              Create token on GitHub <Icon icon={ExternalLink} size={12} />
            </a>
          </div>
          <p class="auth__copy">
            Scope it only to your private backup repo with <strong>Contents (Read and write)</strong> and
            <strong>Metadata (Read-only)</strong>.
          </p>
          <div class="pat__row">
            <Input
              type="password"
              size="lg"
              placeholder="github_pat_…"
              aria-label="GitHub Fine-Grained Personal Access Token"
              spellcheck="false"
              autocomplete="off"
              bind:value={patDraft}
              onkeydown={onPatKey}
            />
            <Button variant="primary" size="lg" disabled={!patDraft.trim() || authBusy} onclick={submitPat}>
              {authBusy ? "Connecting…" : "Connect"}
            </Button>
          </div>
        </div>
      {/if}

      {#if authError}
        <p class="error" role="alert"><Icon icon={TriangleAlert} size={14} /> <span>{authError}</span></p>
      {/if}

      <div class="auth__foot">
        <p class="meta">Stored only in {keychainName}. Public repositories are always refused.</p>
        {#if status?.hasToken && switchAccount}
          <Button size="sm" variant="ghost" onclick={() => (switchAccount = false)}>Cancel</Button>
        {/if}
      </div>
    </div>
  </Card>

  {#if onback}
    <div class="split-foot">
      <Button variant="ghost" kbd={mode === "onboarding" ? fmtKbd("mod+[") : undefined} onclick={onback}>Back</Button>
    </div>
  {/if}
{:else}
  <!-- 2C-2 · Split Connect — Unified Two-Pane -->
  <div class="split-card">
    <div class="pane pane--controls">
      <section class="block" aria-labelledby="sync-repo-label">
        <div class="block__head">
          <h2 class="label" id="sync-repo-label">Repository</h2>
          <Button size="sm" variant="ghost" onclick={() => (pickingRepo = !pickingRepo)}>
            {pickingRepo ? "Done" : "Change"}
          </Button>
        </div>

        {#if selectedRepo && !pickingRepo}
          <div class="repo-row">
            <span class="repo-tile" aria-hidden="true"><Icon icon={FileLock} size={16} weight="medium" /></span>
            <div class="repo-text">
              <span class="repo-name">{selectedRepo.owner}/{selectedRepo.name}</span>
              <span class="repo-meta">
                Private{#if account?.login} · Signed in as @{account.login}{/if}
              </span>
            </div>
          </div>
        {:else}
          <div class="picker">
            {#if account && account.repos.length > 0}
              <ul class="repo-list" role="listbox" aria-label="Your private repositories">
                {#each account.repos.slice(0, 6) as repo (repoLabel(repo))}
                  {@const active =
                    selectedRepo?.owner === repo.owner && selectedRepo?.name === repo.name}
                  <li>
                    <button
                      type="button"
                      class={["repo-opt", active && "repo-opt--on"]}
                      onclick={() => void selectRepo(repo.owner, repo.name, repo.defaultBranch)}
                    >
                      <span class="repo-opt__name">{repoLabel(repo)}</span>
                      <span class="repo-opt__meta">{repo.empty ? "Empty" : "Private"}</span>
                      {#if active}<span class="repo-opt__check"><Icon icon={Check} size={14} weight="medium" /></span>{/if}
                    </button>
                  </li>
                {/each}
              </ul>
            {:else if !previewBusy}
              <p class="meta">No private repositories found for this token yet.</p>
            {/if}

            <div class="custom-repo">
              <Input
                size="md"
                placeholder="owner/gliide-data"
                aria-label="Private repository owner and name"
                spellcheck="false"
                bind:value={customRepoDraft}
                onkeydown={onCustomRepoKey}
              />
              <Button size="md" disabled={!customRepoDraft.trim() || previewBusy} onclick={submitCustomRepo}>
                Check
              </Button>
            </div>

            {#if mode === "settings"}
              <div class="create-repo">
                <Input
                  size="md"
                  placeholder="gliide-data"
                  aria-label="New private repository name"
                  spellcheck="false"
                  bind:value={newRepoName}
                />
                <Button size="md" icon={Plus} disabled={creatingRepo} onclick={handleCreateRepo}>
                  {creatingRepo ? "Creating…" : "Create private"}
                </Button>
              </div>
            {/if}
          </div>
        {/if}
      </section>

      <div class="hairline" aria-hidden="true"></div>

      <section class="block" aria-labelledby="sync-bring-label">
        <div class="block__head">
          <h2 class="label" id="sync-bring-label">Bring onto this device</h2>
          <span class="label num">{selectedCount} of 3</span>
        </div>

        <div class="checks">
          <label class="check-row">
            <Checkbox
              checked={selection.experience}
              label="Experience and stories"
              onchange={(on) => (selection = { ...selection, experience: on })}
            />
            <span class="check-copy">
              <span class="check-title">Experience & stories</span>
              <span class="check-sub num">
                {#if manifest}
                  {manifest.hasBank ? "Bank" : "No bank"}, {plural(manifest.masterTitles.length, "master", "masters")}
                  and {plural(manifest.stories, "interview story", "interview stories")}
                {:else}
                  Experience bank, master resumes and interview stories
                {/if}
              </span>
            </span>
          </label>

          <label class="check-row">
            <Checkbox
              checked={selection.applications}
              label="Applications and notes"
              onchange={(on) => (selection = { ...selection, applications: on })}
            />
            <span class="check-copy">
              <span class="check-title">Applications & notes</span>
              <span class="check-sub num">
                {#if manifest}
                  {plural(manifest.applications, "application", "applications")}, {plural(manifest.rounds, "round", "rounds")}
                  and {plural(manifest.debriefs, "debrief", "debriefs")}
                {:else}
                  Applications, interview rounds, debriefs and saved postings
                {/if}
              </span>
            </span>
          </label>

          <label class="check-row">
            <Checkbox
              checked={selection.preferences}
              label="Preferences and feed"
              onchange={(on) => (selection = { ...selection, preferences: on })}
            />
            <span class="check-copy">
              <span class="check-title">Preferences & feed</span>
              <span class="check-sub">Theme, feed filters and watchlist boards</span>
            </span>
          </label>
        </div>

        {#if mode === "settings" && hasLocalData}
          <div class="mode-row">
            <span class="meta">Local data</span>
            <Segmented
              options={RESTORE_MODES}
              value={restoreMode}
              label="How to handle existing local data"
              onchange={(v) => (restoreMode = v as SyncRestoreMode)}
            />
          </div>
        {/if}
      </section>

      <div class="controls-foot">
        <p class="cred-note">Token stored in {keychainName}. Public repos are refused.</p>
        <div class="cred-links">
          <button type="button" class="text-btn" onclick={handleSwitchAccount}>Switch account</button>
          <span aria-hidden="true">·</span>
          <button type="button" class="text-btn" onclick={handleForgetAccount}>Sign out</button>
        </div>
      </div>
    </div>

    <div class="pane pane--preview">
      <div class="block__head">
        <span class="label">Backup preview</span>
        {#if previewBusy}
          <Badge>Checking…</Badge>
        {:else if preview?.validationError}
          <Badge tone="danger" dot>Needs attention</Badge>
        {:else if preview?.kind === "gliide-repo"}
          <Badge tone="gain" dot>Verified</Badge>
        {:else if preview?.kind === "empty"}
          <Badge>Empty repo</Badge>
        {:else if preview?.kind === "other-files"}
          <Badge tone="warn">Other files</Badge>
        {/if}
      </div>

      {#if previewError}
        <div class="preview-empty">
          <p class="error" role="alert"><Icon icon={TriangleAlert} size={14} /> <span>{previewError}</span></p>
          <Button
            size="sm"
            icon={RefreshCw}
            onclick={() =>
              selectedRepo
                ? void selectRepo(selectedRepo.owner, selectedRepo.name, selectedRepo.branch)
                : void loadAccountAndDefaultRepo()}
          >
            Try again
          </Button>
        </div>
      {:else if previewBusy && !preview}
        <div class="preview-empty">
          <p class="meta">Checking private repository and validating backup…</p>
        </div>
      {:else if preview?.validationError}
        <div class="preview-empty">
          <p class="error" role="alert">
            <Icon icon={TriangleAlert} size={14} /> <span>{preview.validationError}</span>
          </p>
          <p class="meta">
            No local data was changed. Fix the file on GitHub, then check again.
          </p>
          <div class="preview-actions">
            <Button size="sm" iconEnd={ExternalLink} onclick={() => visit(preview!.htmlUrl)}>
              Open on GitHub
            </Button>
            <Button
              size="sm"
              icon={RefreshCw}
              onclick={() => void selectRepo(preview!.owner, preview!.name, preview!.branch)}
            >
              Check again
            </Button>
          </div>
        </div>
      {:else if manifest}
        <div class="owner">
          <h3 class="owner__name">{manifest.ownerName || "Your experience bank"}</h3>
          <p class="meta">
            {#if preview?.commitAt}
              Synced {relativeTime(preview.commitAt)}
            {:else}
              Private backup on {preview?.branch ?? "main"}
            {/if}
          </p>
        </div>

        <dl class="manifest">
          <div class="manifest__row">
            <dt>Experience bank</dt>
            <dd class="num">
              {manifest.hasBank
                ? `${plural(manifest.entries, "entry", "entries")} · ${plural(manifest.bullets, "bullet", "bullets")}`
                : "None"}
            </dd>
          </div>
          <div class="manifest__row">
            <dt>Master resumes</dt>
            <dd>{manifest.masterTitles.length ? manifest.masterTitles.join(", ") : "None"}</dd>
          </div>
          <div class="manifest__row">
            <dt>Interview stories</dt>
            <dd class="num">{manifest.stories}</dd>
          </div>
          <div class="manifest__row">
            <dt>Applications</dt>
            <dd class="num">{manifest.applications}</dd>
          </div>
        </dl>

        {#if preview?.commitMessage}
          <div class="commit">
            <span class="label">Latest commit</span>
            <span class="commit__msg">{preview.commitMessage}</span>
          </div>
        {/if}
      {:else if preview?.kind === "empty"}
        <div class="preview-empty">
          <h3 class="owner__name">No backup yet</h3>
          <p class="meta">
            {preview.owner}/{preview.name} is a private repository with no gliide backup yet.
          </p>
          {#if mode === "settings"}
            <Button variant="primary" size="sm" disabled={backingUp} onclick={handlePushToEmpty}>
              {backingUp ? "Backing up…" : `Back up this device to ${preview.name}`}
            </Button>
          {:else}
            <p class="meta">
              Pick another repo with an existing backup, or import your resume first and connect this repo later in
              Settings → Sync.
            </p>
          {/if}
        </div>
      {:else if preview?.kind === "other-files"}
        <div class="preview-empty">
          <h3 class="owner__name">Not a gliide backup</h3>
          <p class="meta">
            {preview.owner}/{preview.name} holds other files and no <code>gliide.json</code> manifest. Pick your
            gliide backup repo or create a dedicated private <code>gliide-data</code> repo.
          </p>
        </div>
      {:else}
        <div class="preview-empty">
          <p class="meta">Choose a private repository on the left to preview its backup.</p>
        </div>
      {/if}
    </div>
  </div>

  <div class="split-foot">
    {#if onback}
      <Button variant="ghost" kbd={mode === "onboarding" ? fmtKbd("mod+[") : undefined} onclick={onback}>Back</Button>
    {:else}
      <span></span>
    {/if}
    <div class="split-foot__end">
      <span class="meta">Writes locally only</span>
      <Button
        variant="primary"
        kbd={mode === "onboarding" ? "⏎" : undefined}
        disabled={!canRestore}
        onclick={handleRestore}
      >
        {restoring ? "Restoring…" : "Restore to this device"}
      </Button>
    </div>
  </div>
{/if}

<style>
  .auth {
    display: grid;
    gap: var(--space-4);
    padding: var(--space-5);
  }
  .device,
  .pat {
    display: grid;
    gap: var(--space-3);
  }
  .pat__head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .pat__title {
    font-weight: var(--weight-medium);
    color: var(--ink);
  }
  .auth__copy {
    margin: 0;
    color: var(--ink-2);
    text-wrap: pretty;
  }
  .pat__row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: var(--space-2);
    align-items: center;
  }
  .code-well {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-4);
    padding: var(--space-4) var(--space-5);
    border-radius: var(--radius-md);
    background: var(--sunken);
    border: 1px solid var(--line);
  }
  .code-well__value {
    font-family: var(--font-mono);
    font-size: var(--text-title);
    line-height: var(--leading-title);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.14em;
    color: var(--ink);
  }
  .auth__actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
  }
  .wait {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-sm);
    color: var(--accent-text);
    font-weight: var(--weight-medium);
  }
  .wait__dot {
    width: 6px;
    height: 6px;
    border-radius: var(--radius-full);
    background: var(--accent);
  }
  .auth__foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .auth__foot p {
    margin: 0;
  }
  .link {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    color: var(--accent-text);
    text-decoration: none;
  }
  @media (hover: hover) {
    .link:hover {
      text-decoration: underline;
    }
  }

  /* ── 2C-2 · Unified Two-Pane Split Card ── */
  .split-card {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    overflow: hidden;
    border-radius: var(--radius-lg);
    background: var(--surface);
    border: 1px solid transparent;
    box-shadow: var(--shadow-border);
  }
  @media (max-width: 720px) {
    .split-card {
      grid-template-columns: minmax(0, 1fr);
    }
    .pane--preview {
      border-inline-start: none;
      border-top: 1px solid var(--line);
    }
  }

  .pane {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
    padding: var(--space-6);
    min-width: 0;
  }
  .pane--preview {
    background: var(--sunken);
    border-inline-start: 1px solid var(--line);
  }

  .block {
    display: grid;
    gap: var(--space-3);
  }
  .block__head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-height: var(--control-sm);
  }
  .block__head h2 {
    margin: 0;
  }

  .repo-row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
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
  .repo-text {
    display: grid;
    gap: var(--space-0-5);
    min-width: 0;
  }
  .repo-name {
    font-size: var(--text-md);
    line-height: var(--leading-base);
    font-weight: var(--weight-medium);
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .repo-meta {
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-3);
  }

  .picker {
    display: grid;
    gap: var(--space-2-5);
  }
  .repo-list {
    display: grid;
    margin: 0;
    padding: 0;
    list-style: none;
    border-radius: var(--radius-md);
    border: 1px solid var(--line);
    overflow: hidden;
  }
  .repo-list > li + li {
    border-top: 1px solid var(--line);
  }
  .repo-opt {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-2) var(--space-3);
    border: 0;
    background: var(--surface);
    font: inherit;
    text-align: start;
    color: var(--ink);
    cursor: default;
    transition: background-color var(--dur-instant) var(--ease-out);
  }
  .repo-opt--on {
    background: var(--selected);
  }
  @media (hover: hover) {
    .repo-opt:not(.repo-opt--on):hover {
      background: var(--hover);
    }
  }
  .repo-opt__name {
    flex: 1;
    min-width: 0;
    font-weight: var(--weight-medium);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .repo-opt__meta {
    font-size: var(--text-xs);
    color: var(--ink-3);
  }
  .repo-opt__check {
    display: flex;
    color: var(--accent-text);
  }

  .custom-repo,
  .create-repo {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: var(--space-2);
  }

  .hairline {
    height: 1px;
    background: var(--line);
  }

  .checks {
    display: grid;
    gap: var(--space-3);
  }
  .check-row {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2-5);
    cursor: default;
  }
  .check-row :global(.check) {
    margin-top: 1px;
  }
  .check-copy {
    display: grid;
    gap: var(--space-0-5);
    min-width: 0;
  }
  .check-title {
    font-weight: var(--weight-medium);
    color: var(--ink);
    line-height: 18px;
  }
  .check-sub {
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-3);
    text-wrap: pretty;
  }

  .mode-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding-top: var(--space-2);
  }

  .controls-foot {
    margin-top: auto;
    display: grid;
    gap: var(--space-1);
  }
  .cred-note {
    margin: 0;
    font-size: var(--text-xs);
    line-height: var(--leading-xs);
    color: var(--ink-3);
    text-wrap: pretty;
  }
  .cred-links {
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    font-size: var(--text-xs);
    color: var(--ink-3);
  }
  .text-btn {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    font-weight: var(--weight-medium);
    color: var(--ink-2);
    cursor: default;
  }
  @media (hover: hover) {
    .text-btn:hover {
      color: var(--ink);
      text-decoration: underline;
    }
  }

  /* ── Right Pane: Editorial Manifest ── */
  .owner {
    display: grid;
    gap: var(--space-0-5);
  }
  .owner__name {
    margin: 0;
    font-family: var(--font-display);
    font-size: var(--text-title);
    line-height: var(--leading-title);
    letter-spacing: var(--tracking-title);
    font-weight: var(--weight-regular);
    color: var(--ink);
  }
  .owner p {
    margin: 0;
  }

  .manifest {
    margin: 0;
    display: grid;
    border-top: 1px solid var(--line);
  }
  .manifest__row {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-2-5) 0;
    border-bottom: 1px solid var(--line);
  }
  .manifest__row dt {
    color: var(--ink-2);
    flex: none;
  }
  .manifest__row dd {
    margin: 0;
    text-align: end;
    font-weight: var(--weight-medium);
    color: var(--ink);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .commit {
    margin-top: auto;
    display: grid;
    gap: var(--space-0-5);
  }
  .commit__msg {
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }

  .preview-empty {
    display: grid;
    align-content: start;
    justify-items: start;
    gap: var(--space-3);
  }
  .preview-empty p {
    margin: 0;
    text-wrap: pretty;
  }
  .preview-empty code {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .preview-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .error {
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

  .split-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    margin-top: var(--space-4);
  }
  .split-foot__end {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
</style>
