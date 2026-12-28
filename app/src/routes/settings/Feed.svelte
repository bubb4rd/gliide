<!--
  Settings → Feed (V1 Control Strip + Chip Filters): compact engine strip (Pull switch, Check against, Daily checks,
  Fit threshold), direct 1-click toggleable chip filters (Seniority, Employment, Category, Countries; clicking any chip
  customizes starting from Auto, with Reset to auto), and a 3-column horizontal Eligibility & places switch strip.
-->
<script lang="ts">
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import { openLoginItems, type FeedSettingsDto, type FeedSettingsView } from "$lib/api";
  import { CATEGORY, COUNTRIES, EMPLOYMENT, SENIORITY, countryName } from "$lib/feed";
  import { isMac, isWindows } from "$lib/platform";
  import { Badge, Button, Card, Chip, Input, Menu, Switch, tip, toast } from "$lib/ui";

  interface Props {
    feedView: FeedSettingsView;
    sources: string;
    resets: number;
    saveFeed: (patch: Partial<FeedSettingsDto>) => Promise<boolean>;
    onOpenSources: () => void;
  }

  let { feedView, sources, resets, saveFeed, onOpenSources }: Props = $props();

  type FilterKey = "seniority" | "employment" | "category" | "countries";
  const ALL_MASTERS = "";

  const fs = $derived(feedView.settings);

  let drafts = $state({ dailyChecks: "", threshold: "" });
  /** Expanded chip picker for the longer lists (Category, Countries). */
  let expanded = $state<Partial<Record<FilterKey, boolean>>>({});

  $effect(() => {
    void resets;
    drafts.dailyChecks = String(fs.dailyChecks);
    drafts.threshold = String(fs.threshold);
  });

  const supportsBackground = isMac || isWindows;
  const heldBack = $derived(feedView.background === "requiresApproval" && !!fs.background);
  const backgroundPossible = $derived(!["unbundled", "unsupported", "notFound"].includes(feedView.background));
  const backgroundLine = $derived.by(() => {
    const status = feedView.background;
    if (status === "unbundled") return "Only gliide installed as an app can pull while closed; this build runs outside one.";
    if (status === "unsupported") {
      return isWindows
        ? "Windows Task Scheduler isn’t available on this PC."
        : "Pulling while gliide is closed needs macOS 13 or later.";
    }
    if (status === "notFound") return "This copy of gliide can’t pull while closed. Install the latest release again.";
    if (heldBack) {
      return isWindows
        ? "Windows Task Scheduler has this task disabled. Re-enable gliide-feed-pull in Task Scheduler."
        : "macOS is holding it back. Allow gliide in System Settings → General → Login Items.";
    }
    const every = `${fs.everyHours} ${fs.everyHours === 1 ? "hour" : "hours"}`;
    return isWindows
      ? `Every ${every} Windows Task Scheduler runs gliide in the background to pull and check.`
      : `Every ${every} macOS opens gliide without a window to pull and check.`;
  });

  const years = $derived(
    feedView.auto.years === 1 ? "1 year" : `${Math.round(feedView.auto.years * 10) / 10} years`,
  );

  const filterRows = $derived.by(() => {
    const { settings: chosen, auto } = feedView;
    const countries = [...new Set([...COUNTRIES, ...auto.countries, ...(chosen.countries ?? [])])].map((c) => ({
      value: c,
      label: countryName(c),
    }));
    const defs: {
      key: FilterKey;
      label: string;
      inlineAll: boolean;
      editLabel: string;
      options: { value: string; label: string }[];
    }[] = [
      { key: "seniority", label: "Seniority", inlineAll: true, editLabel: "", options: SENIORITY },
      { key: "employment", label: "Employment", inlineAll: true, editLabel: "", options: EMPLOYMENT },
      { key: "category", label: "Category", inlineAll: false, editLabel: "+ Edit categories", options: CATEGORY },
      { key: "countries", label: "Countries", inlineAll: false, editLabel: "+ Add country", options: countries },
    ];
    return defs.map((row) => {
      const custom = chosen[row.key];
      const active = custom ?? auto[row.key];
      const autoHint =
        row.key === "countries" && !auto.countries.length
          ? "Auto · anywhere"
          : !auto[row.key].length
            ? "Auto · no resume yet"
            : row.key === "seniority"
              ? `Auto · from ${years} of experience`
              : "Auto · from your resume";
      return { ...row, custom, active, autoHint };
    });
  });

  function toggleChip(
    key: FilterKey,
    options: { value: string }[],
    currentActive: string[],
    value: string,
  ) {
    const chosen = new Set(currentActive);
    const isOn = chosen.has(value);
    if (isOn && chosen.size === 1) return;
    if (isOn) chosen.delete(value);
    else chosen.add(value);
    const listed = options.map((o) => o.value);
    const ordered = [...listed.filter((v) => chosen.has(v)), ...[...chosen].filter((v) => !listed.includes(v))];
    void saveFeed({ [key]: ordered });
  }

  function resetToAuto(key: FilterKey) {
    void saveFeed({ [key]: null });
  }

  function commitNumber(key: "dailyChecks" | "threshold", min: number, max: number) {
    const typed = drafts[key].trim();
    const n = Number(typed);
    if (!typed || !Number.isInteger(n) || n < min || n > max) {
      drafts[key] = String(fs[key]);
      if (typed) toast(`Enter a whole number from ${min} to ${max}.`, { tone: "danger" });
      return;
    }
    if (n !== fs[key]) void saveFeed({ [key]: n });
  }

  function onNumKey(e: KeyboardEvent) {
    if (e.key === "Enter") (e.currentTarget as HTMLElement).blur();
  }

  function openLogin() {
    openLoginItems().catch((e) => toast(String(e), { tone: "danger" }));
  }
</script>

{#key resets}
  <div class="feed-v1">
    <!-- 1. Engine Strip Card -->
    <Card>
      <div class="strip-card">
        <div class="master-row">
          <div class="master-row__copy">
            <div class="master-row__head">
              <span class="row-title">Pull new postings</span>
              {#if fs.enabled}
                <Badge tone="accent" dot>Pulling every {fs.everyHours}h</Badge>
              {:else}
                <Badge>Paused</Badge>
              {/if}
            </div>
            <p class="row-sub">
              From {sources} ·
              <Button size="sm" variant="ghost" onclick={onOpenSources}>Edit sources →</Button>
            </p>
          </div>
          <Switch checked={fs.enabled} label="Pull new postings" onchange={(on) => void saveFeed({ enabled: on })} />
        </div>

        {#if supportsBackground}
          <div class="mac-row">
            <div class="mac-row__copy">
              <span class="row-title">Pull while gliide is closed</span>
              <p class="row-sub">{backgroundLine}</p>
            </div>
            <div class="mac-row__end">
              {#if heldBack}
                <Button size="sm" icon={ExternalLink} onclick={openLogin}>
                  {isWindows ? "Open Task Scheduler" : "Open Login Items"}
                </Button>
              {/if}
              <Switch
                checked={fs.background}
                label="Pull while gliide is closed"
                locked={!fs.enabled || !backgroundPossible}
                onchange={(on) => void saveFeed({ background: on })}
              />
            </div>
          </div>
        {/if}

        <div class="engine-grid">
          <div class="engine-col">
            <span class="label">Check against</span>
            <Menu
              value={fs.master ?? ALL_MASTERS}
              options={[
                { value: ALL_MASTERS, label: "All masters" },
                ...feedView.masters.map((m) => ({ value: m.id, label: m.title })),
              ]}
              label="Masters the feed checks against"
              placement="bottom-start"
              onchange={(m) => void saveFeed({ master: m === ALL_MASTERS ? null : m })}
            />
          </div>

          <div class="engine-col">
            <label class="label" for="feed-daily">Daily checks</label>
            <div class="metric-control">
              <span class="num-field">
                <Input
                  id="feed-daily"
                  size="md"
                  inputmode="numeric"
                  autocomplete="off"
                  class="num"
                  bind:value={drafts.dailyChecks}
                  onblur={() => commitNumber("dailyChecks", 0, 500)}
                  onkeydown={onNumKey}
                />
              </span>
              <span class="unit">postings / day</span>
            </div>
          </div>

          <div class="engine-col">
            <label
              class="label"
              for="feed-threshold"
              {@attach tip("A checked posting whose best master scores at least this is a fit")}
            >
              Fit threshold
            </label>
            <div class="metric-control">
              <span class="num-field">
                <Input
                  id="feed-threshold"
                  size="md"
                  inputmode="numeric"
                  autocomplete="off"
                  class="num"
                  bind:value={drafts.threshold}
                  onblur={() => commitNumber("threshold", 0, 100)}
                  onkeydown={onNumKey}
                />
              </span>
              <span class="unit">% minimum fit</span>
            </div>
          </div>
        </div>
      </div>
    </Card>

    <!-- 2. Role & Location Chip Filters -->
    <section class="group" aria-labelledby="feed-filters-label">
      <div class="group__head">
        <h2 class="label" id="feed-filters-label">Role & location filters</h2>
        <span class="group__hint">Click any chip to customize · follows resume by default</span>
      </div>
      <Card>
        <div class="filters-card">
          {#each filterRows as row (row.key)}
            {@const isCustom = row.custom !== null}
            {@const isOpen = row.inlineAll || !!expanded[row.key]}
            <div class="filter-row">
              <div class="filter-row__head">
                <span class="row-title">{row.label}</span>
                <div class="filter-row__meta">
                  {#if isCustom}
                    <span class="meta-tag">Custom</span>
                    <Button size="sm" variant="ghost" onclick={() => resetToAuto(row.key)}>Reset to auto</Button>
                  {:else}
                    <span class="meta-tag">{row.autoHint}</span>
                  {/if}
                </div>
              </div>

              <div class="chips" role="group" aria-label={row.label}>
                {#if isOpen}
                  {#each row.options as opt (opt.value)}
                    {@const on = row.active.includes(opt.value)}
                    {@const lockedLast = on && row.active.length === 1}
                    <Chip state={on ? "on" : "off"}
                      disabled={lockedLast}
                      {@attach tip(lockedLast ? "Keep at least one selected" : null)}
                      onclick={() => toggleChip(row.key, row.options, row.active, opt.value)}
                    >
                      {opt.label}
                    </Chip>
                  {/each}
                  {#if !row.inlineAll}
                    <Button size="sm" variant="ghost"
                      aria-expanded="true"
                      onclick={() => (expanded = { ...expanded, [row.key]: false })}
                    >
                      Done
                    </Button>
                  {/if}
                {:else}
                  {#each row.active as val (val)}
                    {@const label = row.options.find((o) => o.value === val)?.label ?? val}
                    <Button size="sm" aria-expanded="false"
                      onclick={() => (expanded = { ...expanded, [row.key]: true })}
                    >
                      {label}
                    </Button>
                  {/each}
                  {#if !row.active.length}
                    <span class="empty-chip">{row.key === "countries" ? "Anywhere" : "None yet"}</span>
                  {/if}
                  <Button size="sm" variant="ghost"
                    aria-expanded="false"
                    onclick={() => (expanded = { ...expanded, [row.key]: true })}
                  >
                    {row.editLabel}
                  </Button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      </Card>
    </section>

    <!-- 3. Eligibility & Places 3-Column Switch Strip -->
    <section class="group" aria-labelledby="feed-elig-label">
      <h2 class="label" id="feed-elig-label">Eligibility & places</h2>
      <Card>
        <div class="elig-grid">
          <div class="elig-col">
            <div class="elig-copy">
              <span class="row-title">Visa sponsorship</span>
              <span class="row-sub">Only jobs that sponsor</span>
            </div>
            <Switch
              checked={fs.needsVisa}
              label="Only jobs that sponsor a visa"
              onchange={(on) => void saveFeed({ needsVisa: on })}
            />
          </div>

          <div class="elig-col">
            <div class="elig-copy">
              <span class="row-title">Clearance roles</span>
              <span class="row-sub">Include clearance jobs</span>
            </div>
            <Switch
              checked={fs.includeClearance}
              label="Include jobs that need a clearance"
              onchange={(on) => void saveFeed({ includeClearance: on })}
            />
          </div>

          <div class="elig-col">
            <div class="elig-copy">
              <span class="row-title">Unknown place</span>
              <span class="row-sub">Include unlisted places</span>
            </div>
            <Switch
              checked={fs.includeUnknownLocation}
              label="Include jobs without a known place"
              onchange={(on) => void saveFeed({ includeUnknownLocation: on })}
            />
          </div>
        </div>
      </Card>
    </section>
  </div>
{/key}

<style>
  .feed-v1 {
    display: grid;
    gap: var(--space-4);
  }

  .strip-card,
  .filters-card {
    display: grid;
  }
  .strip-card > :global(* + *),
  .filters-card > :global(* + *) {
    border-top: 1px solid var(--line);
  }

  .master-row,
  .mac-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-3) var(--space-4);
  }
  .master-row__copy,
  .mac-row__copy {
    display: grid;
    gap: var(--space-0-5);
    min-width: 0;
  }
  .master-row__head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .mac-row__end {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex: none;
  }

  .row-title {
    font-weight: var(--weight-medium);
    color: var(--ink);
    line-height: 18px;
  }
  .row-sub {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-3);
    text-wrap: pretty;
  }

  /* 3-column horizontal engine bar */
  .engine-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .engine-col {
    display: grid;
    align-content: start;
    gap: var(--space-1-5);
    padding: var(--space-2-5) var(--space-4) var(--space-3);
    min-width: 0;
  }
  .engine-col + .engine-col {
    border-inline-start: 1px solid var(--line);
  }
  .metric-control {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }
  .num-field {
    width: 60px;
    flex: none;
  }
  .unit {
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* Group headers */
  .group {
    display: grid;
    gap: var(--space-1-5);
  }
  .group > h2 {
    margin: 0;
  }
  .group__head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .group__head h2 {
    margin: 0;
  }
  .group__hint {
    font-size: var(--text-xs);
    line-height: var(--leading-xs);
    color: var(--ink-3);
  }

  /* Chip filters */
  .filter-row {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
  }
  .filter-row__head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .filter-row__meta {
    display: flex;
    align-items: center;
    gap: var(--space-2-5);
    font-size: var(--text-xs);
    line-height: var(--leading-xs);
  }
  .meta-tag {
    color: var(--ink-3);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1-5);
  }
  .empty-chip {
    font-size: var(--text-sm);
    color: var(--ink-3);
    padding-inline-end: var(--space-1);
  }

  /* 3-column horizontal eligibility strip */
  .elig-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .elig-col {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2-5);
    padding: var(--space-3) var(--space-4);
    min-width: 0;
  }
  .elig-col + .elig-col {
    border-inline-start: 1px solid var(--line);
  }
  .elig-copy {
    display: grid;
    gap: var(--space-0-5);
    min-width: 0;
  }

  @media (max-width: 640px) {
    .engine-grid,
    .elig-grid {
      grid-template-columns: minmax(0, 1fr);
    }
    .engine-col + .engine-col,
    .elig-col + .elig-col {
      border-inline-start: none;
      border-top: 1px solid var(--line);
    }
  }
</style>
