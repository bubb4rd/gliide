<!--
  Settings → Activity: job-search activity over All / 30 days / 7 days (postings added, applications sent, interviews,
  active days, average fit, and average points from tailoring) plus the 26-week daily activity heatmap.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { app } from "$lib/stores/app.svelte";
  import { Card, Heatmap, Segmented, dayKey, tip, type TipData } from "$lib/ui";

  type Range = "all" | 30 | 7;
  const RANGES: { value: Range; label: string }[] = [
    { value: "all", label: "All" },
    { value: 30, label: "30 days" },
    { value: 7, label: "7 days" },
  ];
  const WEEKS = 26;
  const WEEKDAYS = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"];

  let range = $state<Range>("all");

  onMount(() => {
    void Promise.all([app.refreshJobs(), app.refreshApplications()]);
  });

  const today = new Date();
  const jobDay = (addedAt: string) => dayKey(new Date(addedAt));
  const tally = (days: string[]) => {
    const counts = new Map<string, number>();
    for (const day of days) counts.set(day, (counts.get(day) ?? 0) + 1);
    return counts;
  };
  const added = $derived(tally(app.jobs.map((j) => jobDay(j.addedAt))));
  const sent = $derived(tally(app.applications.map((a) => a.date)));
  const activity = $derived.by(() => {
    const counts = new Map(added);
    for (const [day, n] of sent) counts.set(day, (counts.get(day) ?? 0) + n);
    return counts;
  });

  const since = $derived(
    range === "all" ? "" : dayKey(new Date(today.getFullYear(), today.getMonth(), today.getDate() - range + 1)),
  );
  const mean = (ns: number[]) => (ns.length ? ns.reduce((a, b) => a + b, 0) / ns.length : null);

  const stats = $derived.by(() => {
    const jobs = app.jobs.filter((j) => jobDay(j.addedAt) >= since);
    const apps = app.applications.filter((a) => a.date >= since);
    const days = [...activity.keys()].filter((d) => d >= since);
    const fits = apps.flatMap((a) => {
      const fit = a.onFile ?? a.projected;
      return fit === null ? [] : [fit];
    });
    const lifts = apps.flatMap((a) => (a.now === null || a.projected === null ? [] : [a.projected - a.now]));
    return {
      postings: jobs.length,
      applications: apps.length,
      interviews: apps.filter((a) => a.status === "interviewing" || a.status === "offer").length,
      days,
      fit: mean(fits),
      lift: mean(lifts),
    };
  });

  const note = $derived.by(() => {
    if (!activity.size) return "Paste a job link or a posting’s text to start.";
    if (!stats.days.length) return `Nothing in the last ${range} days.`;
    if (stats.days.length < 3) return null;
    const byWeekday = Array<number>(7).fill(0);
    for (const day of stats.days) {
      const [y, m, d] = day.split("-").map(Number);
      byWeekday[new Date(y, m - 1, d).getDay()] += activity.get(day) ?? 0;
    }
    return `Most of your activity lands on ${WEEKDAYS[byWeekday.indexOf(Math.max(...byWeekday))]}.`;
  });

  const longDay = new Intl.DateTimeFormat(undefined, { weekday: "short", month: "short", day: "numeric" });
  function describe(date: Date): TipData {
    const key = dayKey(date);
    return {
      title: longDay.format(date),
      rows: [
        { label: "Postings added", value: added.get(key) ?? 0 },
        { label: "Applications sent", value: sent.get(key) ?? 0 },
      ],
    };
  }

  const percent = (n: number | null) => (n === null ? "—" : `${Math.round(n)}%`);
</script>

<div class="activity-pane">
  <div class="controls">
    <Segmented options={RANGES} bind:value={range} label="Activity over" />
  </div>

  <Card pad>
    <div class="activity">
      <dl class="stats">
        <div class="stat">
          <dt class="meta">Postings</dt>
          <dd class="title num">{stats.postings}</dd>
        </div>
        <div class="stat">
          <dt class="meta">Applications</dt>
          <dd class="title num">{stats.applications}</dd>
        </div>
        <div class="stat">
          <dt class="meta">Interviews</dt>
          <dd class="title num">{stats.interviews}</dd>
        </div>
        <div class="stat">
          <dt class="meta">Active days</dt>
          <dd class="title num">{stats.days.length}</dd>
        </div>
        <div class="stat" {@attach tip("On file, else projected, averaged over the applications")}>
          <dt class="meta">Average fit</dt>
          <dd class="title num">{percent(stats.fit)}</dd>
        </div>
        <div class="stat" {@attach tip("Projected minus now, averaged over the applications")}>
          <dt class="meta">Points from tailoring</dt>
          <dd class={["title", "num", stats.lift !== null && stats.lift > 0 && "gain"]}>
            {#if stats.lift === null}—{:else}{stats.lift > 0 ? "+" : ""}{Math.round(stats.lift)}{/if}
          </dd>
        </div>
      </dl>

      <Heatmap
        counts={activity}
        weeks={WEEKS}
        end={today}
        label="Postings added and applications sent, last {WEEKS} weeks"
        {describe}
      >
        {#snippet caption()}{#if note}<p class="note">{note}</p>{/if}{/snippet}
      </Heatmap>
    </div>
  </Card>
</div>

<style>
  .activity-pane {
    display: grid;
    gap: var(--space-3);
  }
  .controls {
    display: flex;
    justify-content: flex-end;
  }
  .activity {
    display: grid;
    gap: var(--space-5);
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-4);
    margin: 0;
  }
  .stat {
    display: grid;
    gap: var(--space-0-5);
    min-width: 0;
  }
  .stat:nth-child(n + 4) {
    padding-top: var(--space-3);
    box-shadow: inset 0 1px 0 var(--line);
  }
  dt {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  dd {
    margin: 0;
  }
  .gain {
    color: var(--gain-text);
  }
  .note {
    margin: 0;
  }
</style>
