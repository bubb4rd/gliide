<!--
  The design system's specimen: the composed Review screen, then every primitive in every state, in the theme
  chosen at the top (Light, Dark, System; a preview that isn't saved). Content is synthetic (Jane Q. Doe).
  Open /specimen?theme=dark to start dark.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { page } from "$app/state";
  import Archive from "@lucide/svelte/icons/archive";
  import Check from "@lucide/svelte/icons/check";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import ChevronsDownUp from "@lucide/svelte/icons/chevrons-down-up";
  import ChevronsUpDown from "@lucide/svelte/icons/chevrons-up-down";
  import ClipboardPaste from "@lucide/svelte/icons/clipboard-paste";
  import Download from "@lucide/svelte/icons/download";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import Link from "@lucide/svelte/icons/link";
  import FileUp from "@lucide/svelte/icons/file-up";
  import FileText from "@lucide/svelte/icons/file-text";
  import ListChecks from "@lucide/svelte/icons/list-checks";
  import LayoutDashboard from "@lucide/svelte/icons/layout-dashboard";
  import Pencil from "@lucide/svelte/icons/pencil";
  import Plus from "@lucide/svelte/icons/plus";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import Search from "@lucide/svelte/icons/search";
  import SlidersHorizontal from "@lucide/svelte/icons/sliders-horizontal";
  import Sparkles from "@lucide/svelte/icons/sparkles";
  import X from "@lucide/svelte/icons/x";
  import { AGENT_LIST, AGENTS, makerIcon } from "$lib/agents";
  import type { HomeActionCard, Theme } from "$lib/api";
  import { bindKeys } from "$lib/keys";
  import { modelName } from "$lib/models";
  import { deviceLabel, deviceLabelCap, fmtKbd, isModKey, revealLabel } from "$lib/platform";
  import { app } from "$lib/stores/app.svelte";
  import { theme } from "$lib/stores/theme.svelte";
  import {
    ActionCard,
    AgentMark,
    Backdrop,
    Badge,
    BarChart,
    type ChartBar,
    Button,
    Card,
    ChangeRow,
    Checkbox,
    Chip,
    CompanyMark,
    dayKey,
    Desk,
    Empty,
    FileDrop,
    GroupHead,
    Heatmap,
    Icon,
    Input,
    Kbd,
    KeyFooter,
    LineTrend,
    type KeyCommand,
    LinkEdit,
    LogoDrop,
    Marked,
    Menu,
    Meter,
    MixPicker,
    type MixCard,
    Nav,
    NavItem,
    PartRow,
    Popover,
    PlaceMap,
    RankBars,
    type RankItem,
    ReleaseNotes,
    RouteLine,
    type RoutePoint,
    Scatter,
    type ScatterPoint,
    ScoreBar,
    ScoreHeader,
    ScorePill,
    Segmented,
    SeriesKey,
    Sheet,
    Showcase,
    SpeakButton,
    Sources,
    segmentStep,
    StackedBar,
    StackRows,
    type StackRow,
    StepKey,
    Steps,
    Switch,
    Table,
    Textarea,
    Thinking,
    TimeTrack,
    Toolbar,
    Tooltip,
    tip,
    type TipContent,
    toast,
    exit,
    WorkingRing,
    WhatsNew,
    WindowControls,
    type TableColumn,
    type TableSort,
  } from "$lib/ui";
  import { SEARCH_SOURCES_NOTE, searchSources } from "$lib/feed";
  import { RESUME_FORMATS } from "$lib/import";
  import { FITS, LOGO, MCLEAN, OVER, PLANO, RIVERWOODS, WIDE_LOGO } from "./sample";
  import BenchOverview from "../settings/BenchOverview.svelte";
  import { benchSample } from "./bench";

  let wcMaximized = $state(false);

  // ── ActionCard specimen: every state, interactive accept / reject / tweak / undo ──
  let demoCards = $state<HomeActionCard[]>([
    {
      id: "demo-1",
      index: 1,
      domain: "bank",
      breadcrumb: "Experience › Certifications (New section)",
      title: "Add AWS Certified Solutions Architect – Associate",
      why: "Creates a Certifications section in your experience bank so any resume can include it.",
      state: "pending",
      destructive: false,
      dependsOn: [],
      lines: [
        { kind: "add", label: "New section", text: "Certifications" },
        { kind: "add", label: "Entry", text: "AWS Certified Solutions Architect – Associate · Amazon Web Services · Mar 2026" },
      ],
      tweakable: true,
      editable: {
        title: "AWS Certified Solutions Architect – Associate",
        subtitle: "Amazon Web Services",
        place: null,
        dates: "Mar 2026",
        url: "",
        text: null,
        items: null,
        removeItems: null,
        tags: null,
      },
      undoable: false,
      route: "/bank",
      resultNote: null,
      copyText: null,
    },
    {
      id: "demo-2",
      index: 2,
      domain: "bank",
      breadcrumb: "Experience › Skills (Languages)",
      title: "Remove skills from bank",
      why: "Removes PHP from Languages and cascades to every master resume that showed it.",
      state: "pending",
      destructive: true,
      dependsOn: [],
      lines: [{ kind: "remove", label: "Remove", text: "PHP" }],
      tweakable: false,
      editable: null,
      undoable: false,
      route: "/bank",
      resultNote: null,
      copyText: null,
    },
    {
      id: "demo-3",
      index: 3,
      domain: "master",
      breadcrumb: "Resumes › Software Engineering",
      title: "Show AWS Certified Solutions Architect – Associate on Software Engineering",
      why: "Places the new certification below Education on your Software Engineering resume.",
      state: "accepted",
      destructive: false,
      dependsOn: ["demo-1"],
      lines: [
        { kind: "add", label: "Include", text: "AWS Certified Solutions Architect – Associate" },
        { kind: "context", label: "Placement", text: "After Education" },
      ],
      tweakable: false,
      editable: null,
      undoable: true,
      route: "/masters",
      resultNote: "Fits on 1 page",
      copyText: null,
    },
    {
      id: "demo-4",
      index: 4,
      domain: "jobs",
      breadcrumb: "Applications › Interview round",
      title: "Save Technical round",
      why: "Logs Tuesday's technical screen on Stripe.",
      state: "rejected",
      destructive: false,
      dependsOn: [],
      lines: [{ kind: "add", label: "Starts", text: "2026-12-16T14:00:00-06:00" }],
      tweakable: false,
      editable: null,
      undoable: false,
      route: null,
      resultNote: null,
      copyText: null,
    },
    {
      id: "demo-5",
      index: 5,
      domain: "stories",
      breadcrumb: "Stories › STAR story",
      title: "Save story “Zero-downtime Postgres migration”",
      why: "Captures your migration story linked to Acme Widgets Co.",
      state: "undone",
      destructive: false,
      dependsOn: [],
      lines: [],
      tweakable: false,
      editable: null,
      undoable: false,
      route: null,
      resultNote: "Undone",
      copyText: null,
    },
    {
      id: "demo-6",
      index: 6,
      domain: "profile",
      breadcrumb: "LinkedIn · Headline",
      title: "Update headline to include backend Rust and Security+",
      why: "Aligns your LinkedIn headline with your bank projects and target postings.",
      state: "pending",
      destructive: false,
      dependsOn: [],
      lines: [
        { kind: "add", label: "Suggested", text: "Software Engineer | Rust · TypeScript · CompTIA Security+" },
      ],
      tweakable: true,
      editable: {
        title: "Update headline to include backend Rust and Security+",
        subtitle: null,
        place: null,
        dates: null,
        url: null,
        text: "Software Engineer | Rust · TypeScript · CompTIA Security+",
        items: null,
        removeItems: null,
        tags: null,
      },
      undoable: false,
      route: null,
      resultNote: null,
      copyText: "Software Engineer | Rust · TypeScript · CompTIA Security+",
    },
    {
      id: "demo-7",
      index: 7,
      domain: "profile",
      breadcrumb: "LinkedIn · Education",
      title: "Remove Lincoln High School",
      why: "Superseded by your Computer Science degree and software engineering internships.",
      state: "pending",
      destructive: false,
      dependsOn: [],
      lines: [{ kind: "remove", label: "Remove", text: "Lincoln High School" }],
      tweakable: false,
      editable: null,
      undoable: false,
      route: null,
      resultNote: null,
      copyText: null,
    },
  ]);

  // ── Company photo: the job header's mark opens the panel; Paste sets the square logo, Choose file the wide one ──
  let logoOpen = $state(false);
  let logoMark = $state<HTMLElement>();
  let demoLogo = $state<string | null>(null);

  // ── Posting link: Add link opens the panel; once set, the link opens it and the pencil changes it ──
  let linkOpen = $state(false);
  let linkAnchor = $state<HTMLButtonElement>();
  let demoLink = $state<string | null>(null);
  async function saveDemoLink(url: string | null) {
    await new Promise((r) => setTimeout(r, 600));
    demoLink = url && (url.includes("://") ? url : `https://${url}`);
    linkOpen = false;
    return true;
  }

  // ── Theme preview ──
  const THEMES: { value: Theme; label: string }[] = [
    { value: "light", label: "Light" },
    { value: "dark", label: "Dark" },
    { value: "system", label: "System" },
  ];
  // `?theme=` previews a theme; it applies again once settings load (they set the saved theme).
  const asked = page.url.searchParams.get("theme");
  $effect(() => {
    void app.settings;
    if (asked === "light" || asked === "dark" || asked === "system") untrack(() => theme.preview(asked));
  });
  let replay = $state(0);
  /** The backdrop sample has scrolled under its toolbar. */
  let backdropScrolled = $state(false);
  /** Release notes as published: one paragraph, a change a sentence, some with a lead before a colon. */
  const RELEASE_PROSE =
    "Choose who does what: reading postings, tailoring, cover letters and interview coaching can each run on their own agent and model (Settings → Agents), with Fastest and Best edits presets. Settings opens over any screen. Postings now list the industry they ask for, and rewrites that run a line long are shortened to fit.";
  /** A release's notes for What's new: seven changes, two with leads, so it folds. */
  const WHATS_NEW = [
    `- Practice out loud: Speak (${fmtKbd("mod+d")}) hears your answer on ${deviceLabel} and keeps how long you took.`,
    "- Pull while closed: the feed can pull every 3 hours while gliide is closed (Settings → Feed).",
    "- Tell it hears a story out loud too, beside how long it should take.",
    "- Release notes open once on a new version, with the release’s picture.",
    "- The microphone and speech recognition are asked for only when you first press Speak.",
    "- The feed skips a pull when one ran in the last 3 hours.",
    "- Fixes: Settings → Feed reads its state again when the window comes back.",
  ].join("\n");
  /** Release notes as lines, longer than a showcase's room, so its card scrolls. */
  const RELEASE_LINES = [
    "- Interview prep: your practice is kept between launches.",
    "- The feed checks Wellfound and Otta as well as LinkedIn.",
    "- Cover letters keep your edits when you write them again.",
    "- Applications sorts by the next round, soonest first.",
    "- Settings → Usage shows a day’s calls in its tooltip.",
    "- Export names a cover letter after the posting.",
  ].join("\n");
  /** Release notes in GitHub Markdown: redundant heading, bold leads, inline code, long filenames, italics, compare URL. */
  const RELEASE_MARKDOWN = [
    "## What's New in Gliide 0.16.3",
    "",
    "- **Review chat edits on swapped entries, 1-page fit verification & auto-apply:** Review chat now reads the tailored resume (including swapped entries) instead of the base master, verifies proposals still fit on one page, and can auto-apply verified edits.",
    "- **Antigravity stdin (`stream-json`) prompts & Windows discovery:** Sends prompts over stdin via `stream-json` instead of CLI arguments — eliminating Windows' 8 KB / 32 KB limits — and prefers native `.exe` binaries over `.cmd` shims.",
    "",
    "### Installers",
    "- **macOS (Apple Silicon):** `gliide_0.16.3_aarch64.dmg` (Developer ID signed & notarized)",
    "- **Windows (x64):** `gliide_0.16.3_x64-setup.exe` (unsigned Authenticode — click *More info → Run anyway* on SmartScreen if prompted)",
    "- **Auto-updater:** `gliide.app.tar.gz`, `gliide_0.16.3_x64-setup.exe.sig`, and combined `latest.json` (`darwin-aarch64` + `windows-x86_64`)",
    "",
    "**Full Changelog:** https://github.com/bubb4rd/gliide/compare/v0.16.2...v0.16.3",
  ].join("\n");

  // ── Setup steps: the bar in every state, and a sample that turns as the setup's steps do ──
  const SETUP = ["Welcome", "Experience", "What it says", "Agents", "Appearance", "Ready"];
  const TURNS = [
    { title: "Your experience, fitted to every job", body: "The first step enters from the right, its parts 100ms apart." },
    { title: "Bring in your resume", body: "Next: this one leaves to the left and the new one comes in from the right." },
    { title: "What your resume says", body: "Back: the reverse, and the bar’s fill sweeps back out." },
    { title: "You’re set", body: "Reduced motion: the steps only fade, the fill only fades." },
  ];
  let turnAt = $state(0);
  let turnForward = $state(true);
  let turned = $state(false);
  function turnTo(index: number) {
    if (index < 0 || index >= TURNS.length || index === turnAt) return;
    turnForward = index > turnAt;
    turned = true;
    turnAt = index;
  }

  // ── Sheet: Settings over the window, on a sample of panes ──
  const SHEET_PANES = [
    { id: "agents", label: "Agents", icon: Sparkles, terms: "model calls models" },
    { id: "general", label: "General", icon: SlidersHorizontal, terms: "theme backdrop" },
    { id: "long", label: "A pane with a long name that truncates", icon: FileText, terms: "truncates" },
  ];
  let sheetPane = $state<string | null>(null);
  let sheetQuery = $state("");
  let sheetSearch = $state<ReturnType<typeof Input>>();
  const sheetShown = $derived.by(() => {
    const words = sheetQuery.toLowerCase().split(/\s+/).filter(Boolean);
    return SHEET_PANES.filter((p) => words.every((w) => `${p.label} ${p.terms}`.toLowerCase().includes(w)));
  });
  function openSheet(query = "") {
    sheetQuery = query;
    sheetPane = "agents";
  }

  // ── The composed Review screen: toggles update the score instantly ──
  type State = "in" | "off" | "left-out" | "forced";
  interface DemoChange {
    key: string;
    group: string;
    state: State;
    points: number | null;
    text: string;
    marks: string[];
    label: string;
    was?: string;
    reason?: string;
    warning?: string;
    yours?: boolean;
    meta?: string;
    editable?: boolean;
  }

  const NOW = 53;
  const CEILING = 85;
  let changes = $state<DemoChange[]>([
    {
      key: "acme.1",
      group: "Work · Acme Widgets Co.",
      state: "in",
      points: 9,
      text: "Built REST APIs in a Rust service that batches widget telemetry into Postgres, cutting ingest latency from 900 ms to 120 ms",
      marks: ["REST APIs"],
      was: "Built a Rust service that batches widget telemetry into Postgres, cutting ingest latency from 900 ms to 120 ms across 40 production lines",
      meta: "Rewrite · same 2 lines",
      label: "Include this rewrite",
      editable: true,
    },
    {
      key: "acme.2",
      group: "Work · Acme Widgets Co.",
      state: "left-out",
      points: 3,
      text: "Cut order API response time 40% by caching widget lookups with Redis",
      marks: ["Redis"],
      reason: "“40%” isn’t in your resume",
      label: "Include this rewrite",
      editable: true,
    },
    {
      key: "own.1",
      group: "Work · Acme Widgets Co.",
      state: "in",
      points: 3,
      text: "Add Unit testing to Tools & Technologies",
      marks: ["Unit testing"],
      yours: true,
      label: "Include your edit",
    },
    {
      key: "skills.1",
      group: "Skills",
      state: "in",
      points: 8,
      text: "Add CI/CD to Tools & Technologies",
      marks: ["CI/CD"],
      label: "Include this skill",
    },
    {
      key: "skills.2",
      group: "Skills",
      state: "in",
      points: 5,
      text: "Reword “Code reviews” as Code review",
      marks: ["Code review"],
      warning: "Runs 2 lines, not 1",
      label: "Include this skill",
    },
    {
      key: "bank.1",
      group: "From your bank",
      state: "off",
      points: 4,
      text: "Include Springfield Public Library, IT Assistant, Summer 2023",
      marks: [],
      meta: "Adds Troubleshooting and Ticketing · takes 3 lines",
      label: "Include this entry",
    },
  ]);

  const counted = (c: DemoChange) => c.state === "in" || c.state === "forced";
  const gain = $derived(changes.filter(counted).reduce((s, c) => s + (c.points ?? 0), 0));
  const groups = $derived(
    [...new Set(changes.map((c) => c.group))].map((label) => {
      const rows = changes.filter((c) => c.group === label);
      const pts = rows.filter(counted).reduce((s, c) => s + (c.points ?? 0), 0);
      const noun = label === "From your bank" ? "suggestion" : "change";
      return { label, rows, meta: `${rows.length} ${noun}${rows.length === 1 ? "" : "s"} · +${pts}` };
    }),
  );

  // Folded sections, kept by the specimen itself.
  const folded = new SvelteSet<string>();
  const sections = $derived(["skills", ...groups.map((g) => g.label)]);
  const allFolded = $derived(sections.every((id) => folded.has(id)));
  function fold(ids: string[], on: boolean) {
    for (const id of ids) {
      if (on) folded.add(id);
      else folded.delete(id);
    }
  }
  const foldAll = () => fold(sections, !allFolded);
  // GroupHead states, on their own.
  let headFolded = $state(true);
  let headOpen = $state(false);

  let selected = $state(0);
  let editing = $state<string | null>(null);
  let draft = $state("");
  let noting = $state<string | null>(null);
  let note = $state("");
  let doc = $state<"resume" | "cover">("resume");
  let master = $state("swe");
  let zoom = $state(100);
  let pickerOpen = $state(false);
  let addButton = $state<HTMLButtonElement>();

  const focus = (element: HTMLElement) => element.focus();

  function toggle(change: DemoChange, on: boolean) {
    if (change.state === "left-out" && on) change.state = "forced";
    else if (change.state === "forced" && !on) change.state = "left-out";
    else change.state = on ? "in" : "off";
  }

  function startEdit(change: DemoChange) {
    if (!change.editable) return;
    editing = change.key;
    draft = change.text;
  }

  function saveEdit(change: DemoChange) {
    if (draft.trim() && draft !== change.text) {
      change.was ??= change.text;
      change.text = draft.trim();
      change.yours = true;
    }
    editing = null;
  }

  function addOwn(target: string) {
    pickerOpen = false;
    changes.splice(changes.findIndex((c) => c.group === "Skills"), 0, {
      key: `own.${changes.length}`,
      group: "Work · Acme Widgets Co.",
      state: "in",
      points: 2,
      text: `Add ${target} to Tools & Technologies`,
      marks: [target],
      yours: true,
      label: "Include your edit",
    });
  }

  function exportDemo() {
    toast("Saved globex_jr_sde_doe_resume.pdf · 77% on file", {
      action: { label: revealLabel, run: () => {} },
    });
  }

  $effect(() =>
    bindKeys({
      ArrowDown: () => (selected = Math.min(selected + 1, changes.length - 1)),
      ArrowUp: () => (selected = Math.max(selected - 1, 0)),
      " ": () => toggle(changes[selected], !counted(changes[selected])),
      Enter: () => startEdit(changes[selected]),
      a: () => (pickerOpen = true),
      e: exportDemo,
      c: foldAll,
    }),
  );

  const masters = [
    { value: "swe", label: "Software Engineering", meta: "53%" },
    { value: "it", label: "IT Support", meta: "41%" },
    { value: "design", label: "Product Design", meta: "22%" },
  ];
  // Every popover state: met in full (green), partial, none met, and one the posting doesn't ask for.
  const parts = [
    { id: "hard_tool", label: "Hard skills and tools", value: 0.72, weight: 45, present: true, brief: "13 of 18 · missing Kafka, Docker +3" },
    { id: "domain_soft", label: "Domain and soft", value: 0.6, weight: 10, present: true, brief: "3 of 5 · missing collaborate, agile" },
    { id: "title", label: "Job title", value: 1, weight: 10, present: true, brief: "“Software Engineer” stated" },
    { id: "experience", label: "Experience", value: 0, weight: 15, present: true, brief: "0 of 2 years" },
    { id: "education", label: "Education", value: 1, weight: 10, present: true, brief: "Bachelor's in Computer Science" },
    { id: "format", label: "Format", value: 0, weight: 10, present: false, brief: "Not in the posting" },
  ];
  // Every command state: keys only (Select), can't run now (Toggle, Edit), runnable (Add your own, Export).
  const reviewKeys: KeyCommand[] = $derived([
    { keys: ["↑", "↓"], label: "Select" },
    { keys: ["Space"], label: "Toggle", run: () => {}, disabled: true },
    { keys: ["⏎"], label: "Edit", run: () => {}, disabled: true },
    { keys: ["A"], label: "Add your own", run: () => (pickerOpen = true) },
    { keys: ["C"], label: allFolded ? "Expand all" : "Collapse all", run: foldAll },
    { keys: ["E"], label: "Export", run: exportDemo },
  ]);

  // ── States gallery ──
  let seg = $state("light");
  let check = $state({ off: false, on: true });
  let switches = $state({ off: false, on: true });
  // SpeakButton: off, listening (opened 42 s ago; pressing it toggles), busy, unavailable.
  let speakOpenedAt = $state<number | null>(performance.now() - 42_000);
  let specimenAgent = $state<string>("claude");
  let text = $state("");
  let filled = $state("Globex · Junior Software Engineer");
  let longText = $state("");
  let menuValue = $state("applied");
  let popoverOpen = $state(false);
  let popoverAnchor = $state<HTMLButtonElement>();
  let progressRun = $state(0);
  // The working ring: on, then off once "finished"; the stage turns from Extract to Suggest.
  let ringOn = $state(true);
  let ringStage = $state(0);

  const statuses = [
    { value: "saved", label: "Saved" },
    { value: "applied", label: "Applied" },
    { value: "interviewing", label: "Interviewing" },
    { value: "offer", label: "Offer" },
    { value: "rejected", label: "Rejected" },
  ];
  // Amber means "left out" only (DESIGN.md), so no status is warn.
  const statusTone = {
    saved: "neutral",
    applied: "accent",
    interviewing: "accent",
    offer: "gain",
    rejected: "danger",
  } as const;

  interface AppRow {
    id: string;
    date: string;
    company: string;
    role: string;
    now: number;
    projected: number;
    onFile: number | null;
    status: keyof typeof statusTone;
    resume: string;
  }
  const appRows: AppRow[] = [
    { id: "1", date: "2026-10-12", company: "Globex", role: "Junior Software Engineer", now: 53, projected: 78, onFile: 77, status: "applied", resume: "globex_jr_sde_doe_resume.pdf" },
    { id: "2", date: "2026-10-10", company: "Northwind Traders", role: "Support Engineer", now: 61, projected: 71, onFile: 70, status: "interviewing", resume: "northwind_support_engineer_doe_resume.pdf" },
    { id: "3", date: "2026-10-07", company: "Contoso", role: "IT Analyst", now: 48, projected: 59, onFile: null, status: "saved", resume: "contoso_it_analyst_doe_resume.pdf" },
    { id: "4", date: "2026-10-01", company: "Fabrikam", role: "Product Designer", now: 40, projected: 64, onFile: 63, status: "rejected", resume: "fabrikam_product_designer_doe_resume.pdf" },
  ];
  // Every column but Role sorts; Date starts sorted, newest first.
  const appColumns: TableColumn<AppRow>[] = [
    { key: "date", label: "Date", width: "112px", sortBy: (r) => r.date, sortFirst: "desc" },
    { key: "company", label: "Company", width: "18%", sortBy: (r) => r.company },
    { key: "role", label: "Role" },
    { key: "now", label: "Now", numeric: true, width: "72px", sortBy: (r) => r.now },
    { key: "projected", label: "Projected", numeric: true, width: "96px", sortBy: (r) => r.projected },
    { key: "onFile", label: "On file", numeric: true, width: "80px", sortBy: (r) => r.onFile },
    { key: "status", label: "Status", width: "128px", sortBy: (r) => statuses.findIndex((s) => s.value === r.status) },
    { key: "resume", label: "Resume", width: "22%", sortBy: (r) => r.resume },
  ];
  let appSort = $state<TableSort>({ key: "date", dir: "desc" });
  /** The selected row (the Feed's keys act on it): Northwind to start; a click selects another. */
  let appSelected = $state<string | null>("2");
  /** Checked rows (Applications' multi-select): Contoso to start, so the header is mixed; Fabrikam has no checkbox. */
  let appChecked = $state(new Set(["3"]));
  let bulkStatus = $state<string | null>(null);

  // ── A leaderboard (Settings → Benchmark): neutral score pills, time tracks, header tooltips, a row's details ──
  interface BoardRow {
    id: string;
    name: string;
    agent: "claude" | "codex" | "antigravity";
    score: number;
    time: number;
    slow: number;
    yours: number | null;
    cost: number | null;
  }
  const boardRows: BoardRow[] = [
    { id: "opus", name: "Opus", agent: "claude", score: 91.2, time: 37.9, slow: 49.6, yours: 41.2, cost: 0.09 },
    { id: "flash", name: "Gemini 3.8 Flash Low", agent: "antigravity", score: 87.8, time: 10.5, slow: 18.3, yours: 11.2, cost: 0.016 },
    { id: "sonnet", name: "Sonnet", agent: "claude", score: 87.6, time: 20.6, slow: 29.8, yours: 21.4, cost: 0.034 },
    { id: "hydrogen", name: "Gemini 4 Hydrogen High", agent: "antigravity", score: 41.3, time: 86.3, slow: 110.6, yours: null, cost: null },
  ];
  const boardColumns: TableColumn<BoardRow>[] = [
    { key: "route", label: "Route" },
    { key: "score", label: "Score", numeric: true, width: "82px", sortBy: (r) => r.score, tip: "60% quality, 20% reliability, 20% speed." },
    { key: "time", label: "Typical time", numeric: true, width: "104px", sortBy: (r) => -r.time, tip: "The median call; the tick is Tailoring’s 30 s target." },
    { key: "cost", label: "Cost a call", numeric: true, width: "89px" },
  ];
  let boardSort = $state<TableSort>({ key: "score", dir: "desc" });
  /** Opus's details open; a name's disclosure opens or folds a row. */
  let boardOpen = $state<string[]>(["opus"]);
  const scorePills = [
    { name: "0", value: 0 },
    { name: "A sliver", value: 1 },
    { name: "Half", value: 50 },
    { name: "Unrounded 91.2", value: 91.2 },
    { name: "Full", value: 100 },
  ];
  const timeTracks: { name: string; seconds: number; slow?: number; target: number; yours?: number }[] = [
    { name: "Under its target (Reading, 8 s)", seconds: 6.8, slow: 7.6, target: 8 },
    { name: "Over its target, yours under it", seconds: 37.9, slow: 49.6, target: 30, yours: 41.2 },
    { name: "Past 4× its target: the track is full", seconds: 140.2, slow: 180.4, target: 30 },
    { name: "No slowest 1 in 10", seconds: 12.2, target: 20 },
  ];

  // ── Score bar: Applications' Fit column ──
  interface BarSample {
    state: string;
    now?: number | null;
    projected: number;
    onFile?: number | null;
    ceiling?: number | null;
  }
  const barSamples: BarSample[] = [
    { state: "Tailored, under its ceiling: 69 → 88, ceiling 92", now: 69, projected: 88, onFile: 88, ceiling: 92 },
    { state: "Small gain: 80 → 82", now: 80, projected: 82, onFile: 82, ceiling: 84 },
    { state: "At its ceiling: 64 → 85", now: 64, projected: 85, ceiling: 85 },
    { state: "Gain, then lost in the PDF: 60 → 80, reads 70", now: 60, projected: 80, onFile: 70, ceiling: 86 },
    { state: "Lost in the PDF, imported (no before): 76, reads 47", projected: 76, onFile: 47 },
    { state: "No edits in: 72 → 72, ceiling 79", now: 72, projected: 72, ceiling: 79 },
    { state: "Not sent: its fit only", projected: 60 },
    { state: "Edges: 0", projected: 0 },
    { state: "Edges: 90 → 100", now: 90, projected: 100, onFile: 100, ceiling: 100 },
  ];
  interface BarRow extends Omit<BarSample, "state"> {
    id: string;
    company: string;
    role: string;
  }
  const barRows: BarRow[] = [
    { id: "1", company: "Initech", role: "Software Engineer, New Grad", now: 80, projected: 82, onFile: 82, ceiling: 84 },
    { id: "2", company: "OneImaging", role: "Full Stack Associate Software Engineer", now: 69, projected: 88, onFile: 88 },
    { id: "3", company: "Amazon", role: "Front-End Engineer", now: 69, projected: 72, onFile: 72 },
    { id: "4", company: "Whatnot", role: "Software Engineer, 2027 New Grad", projected: 60 },
    { id: "5", company: "Together AI", role: "Software Engineer, New Grad", projected: 76, onFile: 47 },
    { id: "6", company: "BAE Systems", role: "Entry Level Software Engineer", projected: 88, onFile: 73 },
    { id: "7", company: "ID.me", role: "Software Development Engineer II", projected: 90, onFile: 90 },
  ];
  const barColumns: TableColumn<BarRow>[] = [
    { key: "company", label: "Company", width: "28%", sortBy: (r) => r.company },
    { key: "role", label: "Role" },
    { key: "fit", label: "Fit", numeric: true, width: "176px", sortBy: (r) => r.onFile ?? r.projected },
  ];
  let barSort = $state<TableSort>({ key: "fit", dir: "desc" });
  /** The sidebar's rolling fit, replayed: a Suggest running for the posting, then landing on a higher fit. */
  let rolling = $state({ projected: 64, rescoring: false });
  function replayCount() {
    rolling = { projected: 64, rescoring: true };
    setTimeout(() => (rolling = { projected: 81, rescoring: false }), 600);
  }
  /** ScoreHeader's 3-stage loading sequence, replayed: empty bar → baseline fills → projected rolls + gain fills. */
  let scoreStage = $state<{
    now: number | null;
    projected: number | null;
    ceiling: number | null;
    label: string;
  }>({
    now: 53,
    projected: 78,
    ceiling: 85,
    label: "Landed: 53% baseline filled, then +25 points rolled and swept in",
  });
  let scoreTimers: ReturnType<typeof setTimeout>[] = [];
  function replayScore() {
    for (const t of scoreTimers) clearTimeout(t);
    scoreStage = { now: null, projected: null, ceiling: null, label: "1. Reading requirements: empty bar and skeleton" };
    scoreTimers = [
      setTimeout(() => {
        scoreStage = {
          now: 53,
          projected: null,
          ceiling: null,
          label: "2. Baseline found: bar fills to 53% while edits are suggested",
        };
      }, 900),
      setTimeout(() => {
        scoreStage = {
          now: 53,
          projected: 78,
          ceiling: 85,
          label: "3. Review landed: gain sweeps out and 78% rolls up",
        };
      }, 2200),
    ];
  }
  $effect(() => () => {
    for (const t of scoreTimers) clearTimeout(t);
  });

  // ── Heatmap: nine weeks of made-up activity ending on a fixed day, so the specimen never shifts ──
  const heatEnd = new Date(2026, 9, 13);
  const heatBusy = new Map<string, number>();
  for (let i = 0, seed = 7; i < 63; i++) {
    seed = (seed * 48271) % 2147483647;
    const n = (seed % 7) - 2;
    if (n > 0) heatBusy.set(dayKey(new Date(2026, 9, 13 - i)), n);
  }
  const heatNone = new Map<string, number>();
  /** History began here (Heatmap `start`): the days before it are blank. */
  const heatStart = new Date(2026, 8, 23);

  // ── Bar chart: made-up cost a day by token kind, ending on the Heatmap's fixed day ──
  const shortDay = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });
  const longDay = new Intl.DateTimeFormat("en-US", { weekday: "short", month: "short", day: "numeric" });
  const weekdayShort = new Intl.DateTimeFormat("en-US", { weekday: "short" });
  const usd = (n: number) => (n > 0 && n < 0.005 ? "<$0.01" : `$${n.toFixed(2)}`);
  const KIND_NAMES = ["Output", "Input", "Cache write", "Cache read"];
  /** Sparse ticks, as Usage gives them: every day in a week, else the first, the middle and "Today". */
  function tickSparse(bars: ChartBar[]): ChartBar[] {
    const last = bars.length - 1;
    const at = bars.length <= 7 ? bars.map((_, i) => i) : [0, Math.floor(last / 2), last];
    for (const i of at) {
      const [y, m, d] = bars[i].key.split("-").map(Number);
      const date = new Date(y, m - 1, d);
      bars[i].tick = i === last ? "Today" : bars.length <= 7 ? weekdayShort.format(date) : shortDay.format(date);
    }
    return bars;
  }
  function costBars(days: number, seed: number): ChartBar[] {
    return tickSparse(
      Array.from({ length: days }, (_, i) => {
        seed = (seed * 48271) % 2147483647;
        const date = new Date(2026, 9, 13 - (days - 1 - i));
        const cost = seed % 5 === 0 ? 0 : (seed % 400) / 100;
        // Output most of it, then input, the cache's writes and reads.
        const parts = [0.42, 0.22, 0.14, 0.22].map((share, k) => cost * share * (1 + (((seed >> k) % 5) - 2) / 10));
        return {
          key: dayKey(date),
          value: cost,
          parts,
          tip: {
            title: longDay.format(date),
            value: usd(cost),
            rows: [
              ...KIND_NAMES.map((label, k) => ({ label, value: usd(parts[k]), step: segmentStep(k) })),
              { label: "Model calls", value: Math.round(cost * 20) },
            ],
            note: "Reported by Claude Code",
          },
        };
      }),
    );
  }
  const barsWeek = costBars(7, 5);
  const barsMonth = costBars(30, 11);
  const barsQuarter = costBars(90, 3);
  // A few cents a day, one of them a fraction of a cent (its 2px minimum), two quiet days (stubs); one series, plain
  // label tooltips.
  const barsSmall: ChartBar[] = tickSparse(
    [0.31, 0.004, 0, 0.12, 0.27, 0, 0.19].map((cost, i) => {
      const date = new Date(2026, 9, 7 + i);
      return { key: dayKey(date), value: cost, tip: `${longDay.format(date)}: ${usd(cost)}` };
    }),
  );
  const barsZero: ChartBar[] = tickSparse(
    Array.from({ length: 30 }, (_, i) => {
      const date = new Date(2026, 9, 13 - (29 - i));
      return { key: dayKey(date), value: 0, tip: `${longDay.format(date)}: ${usd(0)}` };
    }),
  );

  // ── Meter and stacked bar: shares of cost, tokens by kind ──
  const meterStates = [
    { name: "None", value: 0 },
    { name: "Tiny", value: 0.004 },
    { name: "Half", value: 0.5 },
    { name: "Full", value: 1 },
  ];
  const mixStates: { name: string; segments: { label: string; value: number }[] }[] = [
    {
      name: "Four kinds",
      segments: [
        { label: "Output", value: 1.1 },
        { label: "Input", value: 4.6 },
        { label: "Cache write", value: 2.9 },
        { label: "Cache read", value: 16.9 },
      ],
    },
    {
      name: "One kind at 0 (left out)",
      segments: [
        { label: "Output", value: 0.9 },
        { label: "Input", value: 3.2 },
        { label: "Cache write", value: 0 },
        { label: "Cache read", value: 7.4 },
      ],
    },
    {
      name: "A sliver (its 2px minimum)",
      segments: [
        { label: "Output", value: 1.2 },
        { label: "Input", value: 0.01 },
        { label: "Cache write", value: 3.1 },
        { label: "Cache read", value: 40 },
      ],
    },
    {
      name: "Nothing yet",
      segments: [
        { label: "Output", value: 0 },
        { label: "Input", value: 0 },
        { label: "Cache write", value: 0 },
        { label: "Cache read", value: 0 },
      ],
    },
  ];

  // ── Tooltips: every kind, from a label to a chart's legend ──
  const tipKinds: { name: string; content: TipContent }[] = [
    { name: "Label", content: "Delete posting" },
    { name: "Sentence", content: "Kept on by you: the fit check would leave it out, as “40%” isn’t in your resume" },
    { name: "Value", content: { value: "78%" } },
    { name: "Title and value", content: { title: "Fit", value: 78 } },
    {
      name: "Rows",
      content: {
        title: "Tue, Oct 13",
        rows: [
          { label: "Postings added", value: 2 },
          { label: "Applications sent", value: 1 },
        ],
      },
    },
    {
      name: "Rows with legend",
      content: {
        title: "Fit",
        value: 88,
        rows: [
          { key: "base", label: "Before your edits", value: 69 },
          { key: "gain", label: "From your edits", value: "+19", tone: "gain" },
          { key: "tick", label: "Ceiling", value: 90 },
        ],
        note: "Read back from the exported PDF",
      },
    },
    {
      name: "Rows with step keys (a stacked chart's bar)",
      content: {
        title: "Wed, Nov 4",
        value: "$10.52",
        rows: [
          { step: 4, label: "Output", value: "$4.27" },
          { step: 3, label: "Input", value: "$2.85" },
          { step: 2, label: "Cache write", value: "$1.52" },
          { step: 1, label: "Cache read", value: "$1.89" },
          { label: "Model calls", value: 60 },
        ],
        note: "$10.25 reported, $0.27 estimated",
      },
    },
    {
      name: "Lost in the PDF",
      content: {
        title: "Fit",
        value: 73,
        tone: "warn",
        rows: [{ key: "lost", label: "Lost in the PDF", value: "−15", tone: "warn" }],
        note: "Read back from the exported PDF",
      },
    },
    {
      name: "Named lists (keyword meter)",
      content: {
        title: "Keywords",
        value: "8 of 14",
        groups: [
          { label: "On your resume", key: "have", items: ["TypeScript", "React", "Node.js", "PostgreSQL", "Git", "REST APIs"] },
          { label: "Added by your edits", key: "add", items: ["CI/CD", "SQL"] },
          { label: "Missing", key: "missing", tone: "warn", items: ["Objective-C", "scripting language", "AWS", "GCP", "Bash", "Kubernetes"] },
        ],
      },
    },
    {
      name: "Rows with a sub-row, a rule and a failure (a leaderboard's numbers)",
      content: {
        title: "Quality",
        value: 88,
        rows: [
          { label: "Code checks", value: 86 },
          { label: "Kept vs your average", value: "76% ÷ 68% → ×1.03", sub: "78% kept of 46 decided · your average 68% of 139" },
          { label: "Grounded", value: "0.92", rule: true },
          { label: "Fits the page", value: "0.99" },
          { label: "Failed", value: 1, tone: "danger" },
        ],
        note: `86 ×1.03 = 88. Code checks from ${deviceLabelCap}’s run, Nov 16 · 36 runs.`,
      },
    },
  ];

  const swatches = [
    ["Surfaces", [["Paper", "--paper"], ["Surface", "--surface"], ["Sunken", "--sunken"], ["Desk", "--desk"], ["Sidebar", "--sidebar"]]],
    ["Ink", [["Ink · 16.6:1", "--ink"], ["Ink 2 · 7.4:1", "--ink-2"], ["Ink 3 · ≥4.6:1", "--ink-3"], ["Ink 4 · disabled", "--ink-4"]]],
    ["Meaning", [["Accent · act, focus", "--accent"], ["Gain · points, have", "--gain"], ["Warn · left out", "--warn"], ["Danger · cut, error", "--danger"], ["Mark · inserted words", "--mark"]]],
  ] as const;

  // ── Benchmark charts ──
  const M = {
    anthropic: { icon: "/agents/claude.png", color: "var(--maker-anthropic)" },
    google: { icon: "/agents/gemini.png", color: "var(--maker-google)" },
    openai: { icon: "/agents/openai.png", color: "var(--maker-openai)" },
  };
  const rank = (
    key: string,
    maker: keyof typeof M,
    name: string,
    value: number,
    text: string,
    more: Partial<RankItem> = {},
  ): RankItem => ({ key, ...M[maker], name, value, text, tip: `${name}: ${text}`, ...more });
  const rankQuality: RankItem[] = [
    rank("sonnet", "anthropic", "Sonnet", 78.1, "78.1"),
    rank("hydrogen", "google", "Gemini 4 Hydrogen (High)", 75.8, "75.8"),
    rank("luna", "openai", "GPT-6 Luna", 61.4, "61.4"),
    rank("flash", "google", "Gemini 3.8 Flash (Low)", 81.7, "81.7", { partial: true }),
    rank("opus", "anthropic", "Opus", 79.9, "79.9", { partial: true }),
  ];
  const rankCost: RankItem[] = [
    rank("luna", "openai", "GPT-6 Luna", 0.11, "$0.11"),
    rank("sonnet", "anthropic", "Sonnet", 2.04, "$2.04"),
    rank("hydrogen", "google", "Gemini 4 Hydrogen (High)", 14.63, "$14.63", { estimated: true }),
    rank("haiku", "anthropic", "Haiku", 0.1, "$0.10", { partial: true, estimated: true }),
  ];
  const rankTime: RankItem[] = [
    rank("sonnet", "anthropic", "Sonnet", 37, "37 s"),
    rank("luna", "openai", "GPT-6 Luna", 60, "60 s"),
    rank("hydrogen", "google", "Gemini 4 Hydrogen (High)", 174, "174 s"),
  ];
  const stack = (
    key: string,
    maker: keyof typeof M,
    name: string,
    parts: [number, number, number],
    stand: number[] = [],
  ): StackRow => ({
    key,
    icon: M[maker].icon,
    name,
    parts: ["Reading", "Tailoring", "Coaching"].map((label, i) => ({
      label,
      value: parts[i] / 3,
      placeholder: stand.includes(i),
      tip: `${label}: ${(parts[i] / 3).toFixed(1)} points`,
    })),
    text: ((parts[0] + parts[1] + parts[2]) / 3).toFixed(1),
    partial: stand.length > 0,
    aside: stand.length ? `needs ${stand.map((i) => ["Reading", "Tailoring", "Coaching"][i]).join(" and ")}` : undefined,
    tip: name,
  });
  const stackRows: StackRow[] = [
    stack("sonnet", "anthropic", "Sonnet", [90.3, 46.5, 97.6]),
    stack("luna", "openai", "GPT-6 Luna (a part of 0)", [85.0, 0, 99.2]),
    stack("haiku", "anthropic", "Haiku", [90.5, 46.5, 98.7], [1, 2]),
  ];
  const pt = (key: string, maker: keyof typeof M, label: string, x: number, y: number, hollow = false): ScatterPoint => ({
    key,
    x,
    y,
    label,
    color: M[maker].color,
    hollow,
    tip: `${label}: ${y}, ${x}`,
  });
  // ── Route lines and mixes (Settings → Agents) ──
  const CLAUDE = "/agents/claude.png";
  const OPENAI = "/agents/openai.png";
  const AGY = "/agents/antigravity.png";
  const rp = (key: string, icon: string, label: string, seconds: number, extra: Partial<RoutePoint> = {}): RoutePoint => ({
    key,
    icon,
    label,
    seconds,
    description: `${label}, ${seconds.toFixed(1)} s`,
    tip: {
      title: label,
      rows: [
        { label: "Median", value: `${seconds.toFixed(1)} s`, sub: "gliide’s reference" },
        ...(extra.quality != null ? [{ label: "Quality", value: extra.quality }] : []),
      ],
    },
    ...extra,
  });
  /** Choose a route on the first line: it becomes the current one. */
  let routeOn = $state("sonnet");
  let routeHover = $state<string | null>(null);
  const readLine = $derived(
    [
      rp("haiku", CLAUDE, "Haiku", 4.1, { invalid: true }),
      rp("flash", AGY, "Gemini 3.8 Flash Low", 5.2),
      rp("sonnet", CLAUDE, "Sonnet", 6.8),
      rp("gpt", OPENAI, "GPT-6 mini", 9.4),
    ].map((p) => ({ ...p, current: p.key === routeOn })),
  );
  const crowdedLine: RoutePoint[] = [
    rp("a", CLAUDE, "Sonnet", 12.2, { current: true }),
    rp("b", OPENAI, "GPT-6", 13.0, { blocked: "signed out" }),
    rp("c", OPENAI, "GPT-6 mini", 13.4, { blocked: "signed out", invalid: true }),
    rp("d", AGY, "Gemini 4 Neon", 14.1, { preview: true }),
    rp("e", CLAUDE, "Opus", 19.8),
    rp("f", AGY, "Gemini 4 Argon", 41.0),
  ];
  const tailorPlot: RoutePoint[] = [
    rp("flash", AGY, "Gemini 3.8 Flash Low", 10.5, { quality: 71 }),
    rp("sonnet", CLAUDE, "Sonnet", 15.9, { quality: 78, preview: true }),
    rp("haiku", CLAUDE, "Haiku", 8.2, { quality: 69, invalid: true }),
    rp("gpt", OPENAI, "GPT-6", 28.0, { quality: 81, blocked: "signed out" }),
    rp("opus", CLAUDE, "Opus", 34.5, { quality: 86, current: true }),
  ];
  const mixSample: MixCard[] = [
    { key: "fastest", name: "Fastest", minutes: 43, quality: 71, foot: "27 min less, quality 15 lower" },
    { key: "best", name: "Best edits", minutes: 68, quality: 86, foot: "2 min less, the same quality" },
    { key: "own", name: "Your own", minutes: 70, quality: 86, here: true, foot: "Where you are" },
  ];
  const mixCardStates: MixCard[] = [
    { key: "fastest", name: "Fastest", minutes: 43, quality: 71, disabled: "Needs Antigravity, which isn’t installed.", foot: "Needs Antigravity, which isn’t installed." },
    { key: "best", name: "Best edits", minutes: 68, quality: 86, on: true, foot: "Where you are" },
    { key: "own", name: "Your own", minutes: null, quality: null, disabled: "Choose a route", note: "Choose a route on any line below to make your own mix." },
  ];
  const mixEmpty: MixCard[] = [
    { key: "fastest", name: "Fastest", minutes: null, noTotal: "No model calls in the last 30 days to weigh it by", quality: null },
    { key: "own", name: "Your own", minutes: null, noTotal: "Writing isn’t benchmarked on it", quality: 78, here: true, foot: "Codex is signed out, so coaching can’t run.", footTone: "warn" },
  ];
  let mixPreview = $state<string | null>(null);
  let routeMenu = $state("claude:sonnet");
  const routeMenuOptions = [
    { value: "claude:opus", label: "Opus", meta: "18.4 s · 86", group: "Claude Code" },
    { value: "claude:sonnet", label: "Sonnet", meta: "6.8 s · 78", group: "Claude Code" },
    { value: "claude:haiku", label: "Haiku", meta: "4.1 s", group: "Claude Code" },
    { value: "custom:claude", label: "Other model…", group: "Claude Code" },
    { value: "codex:gpt-6", label: "GPT-6", meta: "14.1 s", group: "Codex" },
    { value: "custom:codex", label: "Other model…", group: "Codex" },
  ];

  const scatterPoints: ScatterPoint[] = [
    pt("flash", "google", "Gemini 3.8 Flash", 1.04, 81.7, true),
    pt("opus", "anthropic", "Opus", 3.84, 79.9, true),
    pt("haiku", "anthropic", "Haiku", 0.1, 78.5, true),
    pt("sonnet", "anthropic", "Sonnet", 2.04, 78.1),
    pt("hydrogen", "google", "Gemini 4 Hydrogen", 14.6, 75.8, true),
    pt("luna", "openai", "GPT-6 Luna", 0.11, 61.4),
    pt("argon-medium", "google", "Gemini 4 Argon (Medium)", 4.25, 80.6),
    pt("argon-low", "google", "Gemini 4 Argon (Low)", 3.85, 73.4),
    pt("neon-low", "google", "Gemini 4 Neon (Low)", 3.6, 77.6),
  ];
  const scY = { min: 50, max: 90, ticks: [50, 60, 70, 80, 90], format: (v: number) => String(v) };
  const scCost = {
    min: 0.05,
    max: 30,
    log: true,
    ticks: [0.1, 1, 10],
    format: (v: number) => `$${v}`,
    title: "Cost to run the suite (log)",
  };
  const trendTips = (name: string) => (i: number) => `${name} · snapshot ${i + 1}`;
  const trendLines = [
    { key: "flash", label: "Gemini 3.8 Flash", color: M.google.color, values: [85.5, 85.7, 87.9], tip: trendTips("Gemini 3.8 Flash") },
    { key: "hydrogen", label: "Gemini 4 Hydrogen", color: M.google.color, dash: "dashed" as const, values: [80.9, null, null], tip: trendTips("Gemini 4 Hydrogen") },
    { key: "opus", label: "Opus", color: M.anthropic.color, dash: "dashed" as const, values: [84.4, 83.7, null], tip: trendTips("Opus") },
    { key: "sonnet", label: "Sonnet", color: M.anthropic.color, values: [78.6, 82.2, 80.0], tip: trendTips("Sonnet") },
    { key: "luna", label: "GPT-6 Luna", color: M.openai.color, values: [65.8, null, 74.6], tip: trendTips("GPT-6 Luna") },
  ];
  const trendY = { min: 60, max: 90, ticks: [60, 70, 80, 90], format: (v: number) => (Number.isInteger(v) ? String(v) : v.toFixed(1)) };
  const longSnapshots = Array.from({ length: 8 }, (_, i) => `Nov ${10 + i}`);
  const longLine = [
    { key: "sonnet", label: "Sonnet", color: M.anthropic.color, values: [80, 81, 79, 82, 83, 82, 84, 85], tip: trendTips("Sonnet") },
    { key: "haiku", label: "Haiku", color: M.anthropic.color, dash: "dotted" as const, values: [75, 76, 76, 78, 77, 79, 80, 80], tip: trendTips("Haiku") },
  ];
</script>

<Toolbar>
  {#snippet crumbs()}<b>Specimen</b><span>· Paper &amp; Ink</span>{/snippet}
  <Button variant="ghost" icon={RotateCcw} onclick={() => replay++}>Replay entrances</Button>
  <hr />
  <Segmented options={THEMES} value={theme.current} label="Theme" onchange={(t) => theme.preview(t)} />
</Toolbar>

<div class="scroll">
  <div class="spec">
    <header class="spec__head">
      <p class="label">gliide design system</p>
      <h1 class="headline">Paper &amp; Ink</h1>
      <p class="meta">
        Warm paper, graphite ink, one cobalt accent. A serif for the numbers and titles you read; Inter for everything
        you operate. The resume page is the only object with depth. Every component below is the one screens use, from
        <code>$lib/ui</code>.
      </p>
    </header>

    <!-- ═══════════ Composed: the Review screen ═══════════ -->
    <section class="section">
      <h2 class="title">Review</h2>
      <p class="meta lede">
        Toggle a checkbox (or ↑↓ and Space): the projected score and bar update instantly, without animation. ⏎ edits
        the selected line, A adds your own, E exports.
      </p>

      <div class="frame">
        <aside class="frame__sidebar">
          <div class="lights" aria-hidden="true"><i></i><i></i><i></i></div>
          <Nav label="Main (specimen)">
            <NavItem href="#review" icon={LayoutDashboard}>Overview</NavItem>
            <NavItem href="#review" icon={ListChecks} meta={53}>Applications</NavItem>
            <NavItem href="#review" icon={Archive}>Experience</NavItem>
            <NavItem href="#review" icon={FileText}>Resumes</NavItem>
          </Nav>
          <div class="frame__recent">
            <p class="label">Recent</p>
            <Nav label="Recent (specimen)">
              <NavItem
                href="#review"
                quiet
                current
                sub="Junior Software Engineer"
                status={{ label: "Applied", tone: "accent" }}
              >
                {#snippet lead()}<CompanyMark size={28} />{/snippet}
                {#snippet trailing()}<ScoreBar bar={false} now={53} projected={78} onFile={78} />{/snippet}
                Globex
              </NavItem>
              <NavItem href="#review" quiet sub="Support Engineer" status={{ label: "Interviewing", tone: "accent" }}>
                {#snippet lead()}<CompanyMark size={28} />{/snippet}
                {#snippet trailing()}<ScoreBar bar={false} now={64} projected={74} onFile={71} />{/snippet}
                Northwind Traders
              </NavItem>
              <NavItem href="#review" quiet sub="Product Designer" status={{ label: "Saved", tone: "neutral" }}>
                {#snippet lead()}<CompanyMark size={28} />{/snippet}
                {#snippet trailing()}<ScoreBar bar={false} projected={64} />{/snippet}
                Fabrikam
              </NavItem>
              <NavItem href="#review" quiet sub="IT Analyst">
                {#snippet lead()}<CompanyMark size={28} />{/snippet}
                {#snippet trailing()}<ScoreBar bar={false} projected={59} />{/snippet}
                Contoso
              </NavItem>
              <NavItem
                href="#review"
                quiet
                sub="Software Engineer, New Grads"
                status={{ label: "Saved", tone: "neutral" }}
                busy="Suggesting…"
              >
                {#snippet lead()}<CompanyMark size={28} />{/snippet}
                {#snippet trailing()}<ScoreBar bar={false} projected={61} />{/snippet}
                Litware
              </NavItem>
            </Nav>
          </div>
          <div>
            <Nav label="App (specimen)">
              <NavItem href="#review" icon={SlidersHorizontal}>Settings</NavItem>
            </Nav>
            <NavItem href="#review" sub="Signed in · Max">
              {#snippet lead()}<AgentMark src="/agents/claude.png" tone="gain" />{/snippet}
              Claude Code
            </NavItem>
          </div>
        </aside>

        <div class="frame__main">
          <Toolbar chrome={false}>
            {#snippet crumbs()}
              <a href="#review">Applications</a><Icon icon={ChevronRight} size={14} weight="medium" /><b>Globex</b>
              <Menu bind:value={menuValue} options={statuses} label="Status" variant="ghost" size="sm">
                {#snippet trigger(current)}
                  <Badge tone={statusTone[menuValue as keyof typeof statusTone]}>{current?.label}</Badge>
                {/snippet}
              </Menu>
              {#if menuValue === "saved"}
                <Button variant="ghost" size="sm" icon={Check} onclick={() => (menuValue = "applied")}>
                  Mark applied
                </Button>
              {/if}
            {/snippet}
            <Segmented
              options={[
                { value: "resume", label: "Resume" },
                { value: "cover", label: "Cover letter" },
              ]}
              bind:value={doc}
              label="Document"
            />
            <Menu bind:value={master} options={masters} label="Master" placement="bottom-end" />
            <hr />
            <Button variant="primary" icon={Download} kbd="E" onclick={exportDemo}>Export</Button>
          </Toolbar>

          <div class="split">
            <div class="column">
              {#key replay}
                <div class="job enter" style:--i="0">
                  <div class="row">
                    <Badge tone="accent">Tailor first</Badge>
                    <span class="meta">Remote, US · read from globex.com</span>
                  </div>
                  <div class="named">
                    <span class="lead"><CompanyMark size={48} /></span>
                    <p class="company">Globex</p>
                    <h1 class="headline">Junior Software Engineer</h1>
                  </div>
                </div>

                <div class="enter" style:--i="1">
                  <ScoreHeader
                    now={NOW}
                    projected={NOW + gain}
                    ceiling={CEILING}
                    components={parts}
                    nowTitle="Your Software Engineering master as it is"
                  >
                    <strong>+{gain} points</strong> from {changes.filter(counted).length} changes · fits on 1 page
                  </ScoreHeader>
                </div>

                <div class="fold-all enter" style:--i="2">
                  <Button
                    variant="ghost"
                    size="sm"
                    icon={allFolded ? ChevronsUpDown : ChevronsDownUp}
                    kbd="C"
                    onclick={foldAll}>{allFolded ? "Expand all" : "Collapse all"}</Button
                  >
                </div>

                <div class="skills enter" style:--i="2">
                  <GroupHead
                    label="Skills and keywords"
                    meta="7 of 10 on the page"
                    collapsed={folded.has("skills")}
                    controls="spec-fold-skills"
                    ontoggle={(c) => fold(["skills"], c)}
                  />
                  <div class="fold" id="spec-fold-skills">
                    {#if !folded.has("skills")}
                      <div class="row chips">
                        <Chip state="have" p1>React</Chip>
                        <Chip state="have" p1>TypeScript</Chip>
                        <Chip state="add" p1>REST APIs</Chip>
                        <Chip state="add">CI/CD</Chip>
                        <Chip state="have">Postgres</Chip>
                        <Chip state="missing" p1>SQL Server</Chip>
                        <Chip state="add">Code review</Chip>
                        <Chip state="missing">Kafka</Chip>
                        <Chip state="have">Git</Chip>
                        <Chip state="not-mine">.NET</Chip>
                        <Chip state="on">Impact</Chip>
                        <Chip state="off">Conflict</Chip>
                      </div>
                    {/if}
                  </div>
                </div>

                <div class="changes enter" style:--i="3">
                  {#each groups as group, g (group.label)}
                    <GroupHead
                      label={group.label}
                      meta={group.meta}
                      collapsed={folded.has(group.label)}
                      controls="spec-fold-{g}"
                      ontoggle={(c) => fold([group.label], c)}
                    />
                    <div class="fold" id="spec-fold-{g}">
                      {#if !folded.has(group.label)}
                        {#each group.rows as change (change.key)}
                          {@const index = changes.indexOf(change)}
                          {#snippet editor()}
                            <Textarea
                              size="lg"
                              bind:value={draft}
                              aria-label="Your wording"
                              {@attach focus}
                              onkeydown={(e) => {
                                if (e.key === "Escape") editing = null;
                                if (e.key === "Enter" && isModKey(e)) saveEdit(change);
                              }}
                            />
                          {/snippet}
                          <ChangeRow
                            state={change.state}
                            checked={counted(change)}
                            selected={index === selected}
                            points={change.points}
                            label={change.label}
                            ontoggle={(on) => toggle(change, on)}
                            onselect={() => (selected = index)}
                            was={change.was}
                            reason={change.reason}
                            warning={change.warning}
                            yours={change.yours}
                            meta={change.meta}
                            editor={editing === change.key ? editor : undefined}
                          >
                            {#snippet text()}<Marked text={change.text} marks={change.marks} />{/snippet}
                            {#snippet actions()}
                              {#if change.editable}
                                <Button variant="ghost" size="sm" icon={Pencil} kbd="⏎" onclick={() => startEdit(change)}
                                  >Edit</Button
                                >
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  icon={Sparkles}
                                  onclick={() => ((noting = change.key), (note = ""))}>Rewrite with a note</Button
                                >
                              {/if}
                              {#if change.yours}
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  square
                                  icon={X}
                                  aria-label="Remove your edit"
                                  onclick={() => changes.splice(changes.indexOf(change), 1)}
                                />
                              {/if}
                            {/snippet}
                          </ChangeRow>
                          {#if noting === change.key}
                            <form
                              class="note"
                              onsubmit={(e) => {
                                e.preventDefault();
                                noting = null;
                                toast("Rewrote the line from your note", { tone: "gain" });
                              }}
                            >
                              <Input
                                size="md"
                                bind:value={note}
                                placeholder="What should change? “Shorter”, “mention Kafka”…"
                                aria-label="Note for the rewrite"
                                {@attach focus}
                                onkeydown={(e) => e.key === "Escape" && (noting = null)}
                              />
                              <Button type="submit" variant="primary" size="sm" disabled={!note.trim()}>Rewrite</Button>
                            </form>
                          {/if}
                        {/each}
                      {/if}
                    </div>
                  {/each}
                </div>
              {/key}

              <div class="picker-anchor">
                <Button bind:element={addButton} variant="ghost" size="sm" icon={Plus} kbd="A" onclick={() => (pickerOpen = true)}
                  >Add your own</Button
                >
              </div>
              <Popover bind:open={pickerOpen} anchor={addButton} aria-label="Add your own">
                <div class="picker">
                  <p class="label">Add a skill to Tools &amp; Technologies</p>
                  {#each ["SQL Server", "Kafka", "Docker"] as target (target)}
                    <Button variant="ghost" onclick={() => addOwn(target)}>{target}</Button>
                  {/each}
                </div>
              </Popover>

              <div class="keys-wrap"><KeyFooter keys={reviewKeys} /></div>
            </div>

            <Desk pages={FITS} bind:zoom>
              {#snippet status()}<Badge tone="gain" dot>Fits on 1 page</Badge>{/snippet}
              Highlights show what changed
            </Desk>
          </div>
        </div>
      </div>
    </section>

    <!-- ═══════════ Tokens ═══════════ -->
    <section class="section">
      <h2 class="title">Color</h2>
      <p class="meta lede">
        OKLCH, one warm graphite hue, one cobalt accent. Contrast measured against paper, surface and sunken; ink 4 is
        never readable text.
      </p>
      <div class="grid cols-3">
        {#each swatches as [group, items] (group)}
          <Card pad>
            <div class="tile">
              <p class="label">{group}</p>
              {#each items as [name, token] (token)}
                <div class="swatch">
                  <i style:background="var({token})"></i><b>{name}</b><code>{token}</code>
                </div>
              {/each}
            </div>
          </Card>
        {/each}
      </div>
    </section>

    <section class="section">
      <h2 class="title">Type</h2>
      <p class="meta lede">
        Source Serif 4 for what you read at a glance: titles, the score. Inter for what you operate. Numbers are
        tabular everywhere they change.
      </p>
      <Card pad>
        <div class="ramp">
          <div><code>--text-score · serif</code><span class="score-sample num">78<small>%</small></span></div>
          <div><code>--text-headline · serif</code><span class="headline">Junior Software Engineer</span></div>
          <div><code>--text-title · serif</code><span class="title">Experience</span></div>
          <div><code>--text-lg · 16/24</code><span class="lg">Section heading inside a screen</span></div>
          <div><code>--text-md · 14/22</code><span class="md">Resume lines you read and edit: bullets, rewrites, notes.</span></div>
          <div><code>--text-base · 13/20</code><span>Controls, labels, menus, everything you operate.</span></div>
          <div><code>--text-sm · 12/16</code><span class="meta">Metadata, reasons, counts.</span></div>
          <div><code>label · 11 caps</code><span class="label">Group label</span></div>
        </div>
      </Card>
    </section>

    <!-- ═══════════ Controls ═══════════ -->
    <section class="section">
      <h2 class="title">Controls</h2>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            <p class="label">Button · variants</p>
            <div class="row">
              <Button variant="primary" icon={Download} kbd="E">Export</Button>
              <Button>Rebuild</Button>
              <Button iconEnd={ChevronRight}>Software Engineering</Button>
              <Button variant="ghost">Cancel</Button>
              <Button variant="danger">Remove</Button>
            </div>
            <p class="label">Disabled</p>
            <div class="row">
              <Button variant="primary" kbd="E" disabled>Export</Button>
              <Button disabled>Rebuild</Button>
              <Button variant="ghost" disabled>Cancel</Button>
              <Button variant="danger" disabled>Remove</Button>
            </div>
            <p class="label">Sizes · square · static</p>
            <div class="row">
              <Button variant="primary" size="lg" kbd="V">Paste from clipboard</Button>
              <Button size="sm" icon={Plus}>Small</Button>
              <Button square icon={Search} aria-label="Search" />
              <Button size="sm" variant="ghost" square icon={X} aria-label="Close" />
              <Button size="lg" square icon={Search} aria-label="Search" />
              <Button static>No press scale</Button>
            </div>
          </div>
        </Card>

        <Card pad>
          <div class="tile">
            <p class="label">Segmented</p>
            <div class="row">
              <Segmented
                options={[
                  { value: "light", label: "Light" },
                  { value: "dark", label: "Dark" },
                  { value: "system", label: "System" },
                ]}
                bind:value={seg}
                label="Example choice"
              />
              <Segmented options={[{ value: 1, label: "1 page" }, { value: 2, label: "2 pages" }]} value={1} label="Page limit" disabled />
            </div>
            <p class="label">Badge · tones, dot</p>
            <div class="row">
              <Badge tone="accent">Tailor first</Badge>
              <Badge tone="gain" dot>Apply</Badge>
              <Badge tone="warn" dot>Stretch</Badge>
              <Badge tone="danger" dot>Rejected</Badge>
              <Badge>Skip</Badge>
              <Badge dot>Saved</Badge>
            </div>
            <p class="label">Kbd</p>
            <div class="row"><Kbd>{fmtKbd("mod")}</Kbd><Kbd>K</Kbd><Kbd>Space</Kbd><Kbd>⏎</Kbd><Kbd>↑</Kbd></div>
          </div>
        </Card>

        <Card pad>
          <div class="tile">
            <p class="label">Chip · have · add · missing · not yours</p>
            <div class="row">
              <Chip state="have">React</Chip>
              <Chip state="add">CI/CD</Chip>
              <Chip state="missing">Kafka</Chip>
              <Chip state="not-mine">.NET</Chip>
            </div>
            <p class="label">Priority 1 · disabled (only stated in bullets)</p>
            <div class="row">
              <Chip state="have" p1>TypeScript</Chip>
              <Chip state="add" p1>REST APIs</Chip>
              <Chip state="missing" p1>SQL Server</Chip>
              <Chip state="have" disabled {@attach tip("Only stated in your bullets")}>Agile</Chip>
            </div>
            <p class="label">Checkbox · off · on · mixed · disabled</p>
            <div class="row">
              <Checkbox bind:checked={check.off} label="Off example" />
              <Checkbox bind:checked={check.on} label="On example" />
              <Checkbox checked={false} mixed label="Mixed example" />
              <Checkbox checked={false} label="Disabled off" disabled />
              <Checkbox checked label="Disabled on" disabled />
            </div>
            <p class="label">Switch · off · on · locked off · locked on (focusable, its tooltip says why)</p>
            <div class="row">
              <Switch bind:checked={switches.off} label="Off example" />
              <Switch bind:checked={switches.on} label="On example" />
              <Switch checked={false} locked label="Locked off" {@attach tip("Sign in to Codex to turn it on.")} />
              <Switch checked locked label="Locked on" {@attach tip("Model calls run on Claude Code.")} />
            </div>
            <p class="label">SpeakButton · off · listening (ticks) · closing · unavailable (focusable, its tooltip says why)</p>
            <div class="row">
              <SpeakButton openedAt={null} kbd={fmtKbd("mod+d")} onclick={() => (speakOpenedAt = performance.now())} />
              <SpeakButton
                openedAt={speakOpenedAt}
                kbd={fmtKbd("mod+d")}
                onclick={() => (speakOpenedAt = speakOpenedAt === null ? performance.now() : null)}
              />
              <SpeakButton openedAt={performance.now() - 95_000} busy onclick={() => {}} />
              <SpeakButton
                openedAt={null}
                off="On-device speech recognition isn’t available for your language on this device."
                onclick={() => {}}
              />
            </div>
          </div>
        </Card>

        <Card pad>
          <div class="tile">
            <p class="label">Input · lg · md · sm · disabled</p>
            <Input bind:value={text} placeholder="Paste a job link or the posting’s text" />
            <div class="row nowrap">
              <Input size="md" bind:value={filled} aria-label="Filled" />
              <Input size="sm" placeholder="Small" aria-label="Small" />
            </div>
            <Input value="Can’t change while exporting" disabled aria-label="Disabled" />
            <p class="label">Textarea · md · lg (reading size) · disabled</p>
            <Textarea bind:value={longText} placeholder="What should change? “Shorter”, “mention Kafka”…" />
            <Textarea size="lg" value="Built REST APIs in a Rust service that batches widget telemetry into Postgres" aria-label="Reading size" />
            <Textarea value="Disabled" disabled aria-label="Disabled textarea" />
          </div>
        </Card>
      </div>
    </section>

    <!-- ═══════════ Change rows ═══════════ -->
    <section class="section">
      <h2 class="title">Change rows</h2>
      <p class="meta lede">
        Every state of one suggestion. Actions show on hover, focus or selection; reasons say why it was left out;
        your own edits say so.
      </p>
      <Card>
        <div class="rows">
          <GroupHead label="Work · Acme Widgets Co." meta="7 changes · +21" />
          {#snippet line()}<Marked text="Built REST APIs and webhooks for the order API" marks={["REST APIs"]} />{/snippet}
          {#snippet acts()}
            <Button variant="ghost" size="sm" icon={Pencil} kbd="⏎">Edit</Button>
            <Button variant="ghost" size="sm" icon={Sparkles}>Rewrite with a note</Button>
          {/snippet}
          <ChangeRow state="in" checked points={9} label="In" ontoggle={() => {}} text={line} meta="In · Rewrite · same 2 lines" was="Built order API integrations" actions={acts} />
          <ChangeRow state="in" checked selected points={9} label="Selected" ontoggle={() => {}} text={line} meta="Selected: actions show" actions={acts} />
          <ChangeRow state="off" checked={false} points={4} label="Off" ontoggle={() => {}} text={line} meta="Off: you turned it off" />
          <ChangeRow state="left-out" checked={false} points={3} label="Left out" ontoggle={() => {}} text={line} reason="“40%” isn’t in your resume" />
          <ChangeRow state="forced" checked points={3} label="Forced" ontoggle={() => {}} text={line} reason="“40%” isn’t in your resume" warning="Runs 3 lines, not 2" />
          <ChangeRow state="in" checked points={2} label="Yours" ontoggle={() => {}} text={line} yours meta="Your wording" />
          <ChangeRow state="in" checked points={null} label="No points alone" ontoggle={() => {}} text={line} meta="Moves with the reorder: no points alone" />
          {#snippet editingSnippet()}
            <Textarea size="lg" value="Built REST APIs and webhooks for the order API" aria-label="Your wording" />
          {/snippet}
          <ChangeRow state="in" checked selected points={9} label="Editing" ontoggle={() => {}} text={line} editor={editingSnippet} meta={`Editing: ${fmtKbd("mod+Enter")} saves, Esc cancels`} />
        </div>
      </Card>
    </section>

    <!-- ═══════════ Group heads ═══════════ -->
    <section class="section">
      <h2 class="title">Group heads</h2>
      <p class="meta lede">
        Plain (a letter's parts), or a toggle that folds its section: the whole head is the button, the chevron after
        the label points down while open and right while folded, the meta stays. Hover lifts the label to ink 2.
      </p>
      <Card>
        <div class="rows">
          <GroupHead label="Letter" meta="312 words · 4 paragraphs" />
          <GroupHead label="Work · Acme Widgets Co." meta="3 changes · +12" bind:collapsed={headOpen} controls="spec-head-open" />
          <div id="spec-head-open">{#if !headOpen}<p class="meta demo-body">The group's rows.</p>{/if}</div>
          <GroupHead label="Other lines" meta="6 lines as on the master" bind:collapsed={headFolded} controls="spec-head-folded" />
          <div id="spec-head-folded">{#if !headFolded}<p class="meta demo-body">The group's rows.</p>{/if}</div>
        </div>
      </Card>
    </section>

    <!-- ═══════════ Part rows ═══════════ -->
    <section class="section">
      <h2 class="title">Part rows</h2>
      <p class="meta lede">
        The parts of a cover letter, edited in place. Like change rows without the checkbox: actions show on hover,
        focus or selection; a part being rewritten stays, dimmed, under its progress.
      </p>
      <Card>
        <div class="rows">
          <GroupHead label="Letter" meta="312 words · 4 paragraphs" />
          {#snippet greeting()}Dear Acme Hiring Team,{/snippet}
          {#snippet para()}At Acme Widgets I built the REST APIs and webhooks behind the order API, and cut its p95
            latency from 900 ms to 240 ms with a Redis cache.{/snippet}
          {#snippet partActs()}
            <Button variant="ghost" size="sm" icon={Pencil} kbd="⏎">Edit</Button>
          {/snippet}
          {#snippet paraActs()}
            <Button variant="ghost" size="sm" icon={Pencil} kbd="⏎">Edit</Button>
            <Button variant="ghost" size="sm" icon={Sparkles} kbd="N">Rewrite with a note</Button>
          {/snippet}
          <PartRow label="Greeting" text={greeting} actions={partActs} />
          <PartRow label="Paragraph 2 · selected: actions show" selected text={para} actions={paraActs} />
          <PartRow label="Paragraph 3 · being rewritten" busy text={para} />
          <div class="part-progress">
            <Thinking label="Rewriting the paragraph…" oncancel={() => {}} />
          </div>
          {#snippet partEditor()}
            <Textarea
              size="lg"
              value="At Acme Widgets I built the REST APIs and webhooks behind the order API."
              aria-label="Your wording"
            />
          {/snippet}
          <PartRow label="Paragraph 4 · editing: ⏎ saves, Esc cancels" selected text={para} editor={partEditor} />
        </div>
      </Card>
    </section>

    <!-- ═══════════ Score ═══════════ -->
    <section class="section">
      <h2 class="title">Score</h2>
      <div class="grid cols-2">
        <Card pad>
          <ScoreHeader now={53} projected={78} ceiling={85} components={parts} nowTitle="Your master as it is">
            <strong>+25 points</strong> from 4 changes · hover or focus the numbers for the parts
          </ScoreHeader>
        </Card>
        <Card pad>
          <ScoreHeader now={64} projected={64} ceiling={70}>No changes in yet: no gain, no popover</ScoreHeader>
        </Card>
        <Card pad>
          <ScoreHeader now={null} />
        </Card>
        <Card pad>
          <ScoreHeader now={53} nowTitle="Your master as it is" />
        </Card>
      </div>
      <Card pad>
        <div class="stack">
          <div class="row">
            <p class="meta">{scoreStage.label}</p>
            <Button size="sm" icon={RotateCcw} onclick={replayScore}>Replay</Button>
          </div>
          <ScoreHeader
            now={scoreStage.now}
            projected={scoreStage.projected}
            ceiling={scoreStage.ceiling}
            components={scoreStage.projected !== null ? parts : []}
            nowTitle="Your master as it is"
          >
            <strong>+25 points</strong> from 4 edits · fits on 1 page
          </ScoreHeader>
        </div>
      </Card>
    </section>

    <!-- ═══════════ Score bar ═══════════ -->
    <section class="section">
      <h2 class="title">Score bar</h2>
      <p class="meta lede">
        Applications’ Fit column: the review’s score bar in small, from 0 to 100, before the score that counts (on file
        once exported, else projected). Ink 3 is what the master had, green what your edits added, amber what the PDF
        lost; a tick marks the ceiling. Hover a bar for the numbers. The number alone (`bar={false}`), styled the
        same with its percent sign: beside a name, in the sidebar’s Recent and the Overview’s lists.
      </p>
      <Card pad>
        <div class="bars">
          {#each barSamples as b, i (i)}
            <p class="meta">{b.state}</p>
            <ScoreBar now={b.now} projected={b.projected} onFile={b.onFile} ceiling={b.ceiling} />
          {/each}
        </div>
      </Card>
      <Card pad>
        <div class="bars bars--alone">
          {#each barSamples as b, i (i)}
            <p class="meta">{b.state}</p>
            <ScoreBar bar={false} now={b.now} projected={b.projected} onFile={b.onFile} ceiling={b.ceiling} />
          {/each}
        </div>
      </Card>
      <Card pad>
        <div class="bars bars--alone">
          <p class="meta">Rescoring (sidebar’s Recent): a Suggest lands, 64 → 81 rolls up in gain, then ink</p>
          <div class="row">
            <div class="rolling-nav">
              <Nav label="Rolling fit (specimen)">
                <NavItem href="#review" quiet sub="Software Engineer I" busy={rolling.rescoring ? "Suggesting…" : null}>
                  {#snippet lead()}<CompanyMark size={28} />{/snippet}
                  {#snippet trailing()}
                    <ScoreBar bar={false} projected={rolling.projected} rescoring={rolling.rescoring} />
                  {/snippet}
                  Rocket
                </NavItem>
              </Nav>
            </div>
            <Button size="sm" icon={RotateCcw} onclick={replayCount}>Replay</Button>
          </div>
        </div>
      </Card>
      <Card>
        <div class="table">
          <Table columns={barColumns} rows={barRows} bind:sort={barSort} key={(r) => r.id} label="Score bar (specimen)">
            {#snippet cell(row, column)}
              {#if column.key === "fit"}
                <ScoreBar now={row.now} projected={row.projected} onFile={row.onFile} ceiling={row.ceiling} />
              {:else if column.key === "company"}
                <CompanyMark>{row.company}</CompanyMark>
              {:else}
                {row.role}
              {/if}
            {/snippet}
          </Table>
        </div>
      </Card>
    </section>

    <!-- ═══════════ New primitives ═══════════ -->
    <section class="section">
      <h2 class="title">Menus, popovers, progress, company marks, sources</h2>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            <p class="label">Menu · default · ghost small · disabled</p>
            <div class="row">
              <Menu bind:value={master} options={masters} label="Master" />
              <Menu bind:value={menuValue} options={statuses} label="Status" variant="ghost" size="sm" />
              <Menu bind:value={menuValue} options={statuses} label="Status" variant="ghost" size="sm">
                {#snippet trigger(current)}
                  <Badge tone={statusTone[menuValue as keyof typeof statusTone]}>{current?.label}</Badge>
                {/snippet}
              </Menu>
              <Menu value="swe" options={masters} label="Master (disabled)" disabled />
              <Menu bind:value={bulkStatus} options={statuses} label="Set status" kbd="S">
                {#snippet trigger()}Set status{/snippet}
              </Menu>
            </div>
            <p class="label">Menu · with a lead (Settings' agent picker: each agent's 16px icon and presence dot)</p>
            <div class="row">
              <Menu
                bind:value={specimenAgent}
                options={AGENT_LIST.map((a) => ({ value: a.id as string, label: a.name }))}
                label="Model calls run on"
              >
                {#snippet lead(option)}<AgentMark size={16} src={AGENTS[option.value as keyof typeof AGENTS].icon} tone="gain" />{/snippet}
              </Menu>
            </div>
            <p class="meta">↑↓ or click opens; ↑↓ Home End move; ⏎ chooses; Esc closes.</p>
            <p class="label">Popover</p>
            <div class="row">
              <Button bind:element={popoverAnchor} onclick={() => (popoverOpen = !popoverOpen)}>Show popover</Button>
            </div>
            <Popover bind:open={popoverOpen} anchor={popoverAnchor}>
              <div class="picker">
                <p class="label">Anchored panel</p>
                <p class="meta">Esc or a click outside closes it.</p>
              </div>
            </Popover>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Thinking · with steps done · with Cancel · a named stop with its key · bare</p>
            {#key progressRun}
              <Thinking
                label="Suggesting edits…"
                steps={[{ label: "Read the requirements", ms: 6200 }]}
                oncancel={() => toast("Cancelled", { tone: "neutral" })}
              />
              <Thinking label="Reading the requirements…" oncancel={() => toast("Cancelled", { tone: "neutral" })} />
              <Thinking
                label="Priya is reading your answer…"
                cancelLabel="Take back"
                cancelKbd="Esc"
                oncancel={() => toast("Taken back", { tone: "neutral" })}
              />
              <Thinking label="Copying your resume…" />
            {/key}
            <div class="row"><Button size="sm" icon={RotateCcw} onclick={() => progressRun++}>Restart</Button></div>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">
              Working ring · a pane being written · centered Thinking · stage turning · finished (fades out) · reduced
              motion: a still outline, breathing
            </p>
            <div class="working-pane">
              {#if ringOn}
                {#key progressRun}
                  <Thinking
                    center
                    label={ringStage ? "Suggesting edits…" : "Reading the requirements…"}
                    steps={ringStage ? [{ label: "Read the requirements", ms: 4200 }] : []}
                    oncancel={() => (ringOn = false)}
                  />
                {/key}
              {/if}
              <WorkingRing on={ringOn} />
            </div>
            <div class="row">
              <Button size="sm" disabled={!ringOn || ringStage === 1} onclick={() => (ringStage = 1)}>Next stage</Button>
              <Button size="sm" disabled={!ringOn} onclick={() => (ringOn = false)}>Finish</Button>
              <Button
                size="sm"
                icon={RotateCcw}
                onclick={() => {
                  ringStage = 0;
                  ringOn = true;
                  progressRun++;
                }}>Restart</Button
              >
            </div>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Company mark · 16 sidebar · 20 beside a name · 28 two lines · 48 job header · with its name</p>
            <div class="row">
              <CompanyMark size={16} />
              <CompanyMark size={20} />
              <CompanyMark size={28} />
              <CompanyMark size={48} />
            </div>
            <div class="row">
              <CompanyMark size={16} src={LOGO} />
              <CompanyMark size={20} src={LOGO} />
              <CompanyMark size={28} src={LOGO} />
              <CompanyMark size={48} src={LOGO} />
              <CompanyMark size={48} src={WIDE_LOGO} />
            </div>
            <CompanyMark>Northwind Traders, a company name long enough that it truncates in a narrow cell</CompanyMark>
            <CompanyMark src={LOGO}>Northwind Traders, with its logo</CompanyMark>
            <p class="meta">Blank until you set a logo. A logo shows as the company publishes it: scaled to fit, rounded like the tile, never recolored.</p>
            <p class="label">Agents (Settings → Agents, the setup's Agents step) · Claude Code · Codex · Antigravity</p>
            <div class="row">
              {#each AGENT_LIST as agent (agent.id)}<CompanyMark size={28} src={agent.icon} />{/each}
            </div>
            <p class="label">A model's maker (who answered in a chat or a dig) · Claude · GPT · Gemini · another, on Antigravity: the agent's icon</p>
            <div class="row">
              {#each ["claude-sonnet-5-5-20261001", "gpt-6-luna", "gemini-3.8-flash-medium", "kimi-k2"] as model (model)}
                <CompanyMark size={20} src={makerIcon(model) ?? AGENTS.antigravity.icon}>{modelName(model)}</CompanyMark>
              {/each}
            </div>
            <p class="meta">Each shows as its maker publishes it; none is ever grayed.</p>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Agent mark · 28 · signed in · signed out · not installed · not checked or unknown · 16 (the agent picker)</p>
            {#each AGENT_LIST as agent (agent.id)}
              <div class="row">
                <AgentMark src={agent.icon} tone="gain" />
                <AgentMark src={agent.icon} tone="warn" />
                <AgentMark src={agent.icon} tone="danger" />
                <AgentMark src={agent.icon} tone="neutral" />
                <AgentMark size={16} src={agent.icon} tone="gain" />
                <AgentMark size={16} src={agent.icon} tone="warn" />
                <AgentMark size={16} src={agent.icon} tone="neutral" />
              </div>
            {/each}
            <Nav label="Agent states (specimen)">
              {#each [{ agent: AGENTS.claude, tone: "gain", sub: "Signed in · Max" }, { agent: AGENTS.codex, tone: "gain", sub: "Signed in · ChatGPT" }, { agent: AGENTS.antigravity, tone: "gain", sub: "Signed in" }, { agent: AGENTS.codex, tone: "warn", sub: "Signed out" }, { agent: AGENTS.antigravity, tone: "danger", sub: "Not installed" }, { agent: AGENTS.claude, tone: "neutral", sub: "Couldn't check sign-in" }] as const as state (state.agent.id + state.sub)}
                <NavItem href="#review" sub={state.sub}>
                  {#snippet lead()}<AgentMark src={state.agent.icon} tone={state.tone} />{/snippet}
                  {state.agent.name}
                </NavItem>
              {/each}
            </Nav>
            <p class="meta">The agent as the account you’re signed in to: a presence dot cut into its icon’s corner, its state in words under its name.</p>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Company mark as a button · blank (hover or focus: the icon) · set · files over it</p>
            <div class="row">
              <CompanyMark
                size={48}
                src={demoLogo}
                label="Upload company photo"
                bind:element={logoMark}
                popovertarget="specimen-logo-panel"
              />
              <CompanyMark size={48} src={LOGO} label="Change Northwind's photo" />
              <CompanyMark size={48} label="Upload company photo" over />
              <CompanyMark size={48} src={LOGO} label="Change Northwind's photo" over />
              {#if !demoLogo}
                <Button variant="ghost" size="sm" popovertarget="specimen-logo-panel">Upload company photo</Button>
              {/if}
            </div>
            <Popover bind:open={logoOpen} anchor={logoMark} id="specimen-logo-panel" aria-label="Company photo">
              <LogoDrop
                set={demoLogo !== null}
                onpaste={() => ((demoLogo = LOGO), (logoOpen = false))}
                onchoose={() => ((demoLogo = WIDE_LOGO), (logoOpen = false))}
                onremove={() => ((demoLogo = null), (logoOpen = false))}
              />
            </Popover>
            <p class="meta">The first opens the panel: Paste sets a square logo, Choose file a wide one.</p>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Logo drop · ready · files over it · setting · with a logo set</p>
            <div class="drops">
              <div class="drop-panel"><LogoDrop onpaste={() => {}} onchoose={() => {}} onremove={() => {}} /></div>
              <div class="drop-panel"><LogoDrop over onpaste={() => {}} onchoose={() => {}} onremove={() => {}} /></div>
              <div class="drop-panel"><LogoDrop busy onpaste={() => {}} onchoose={() => {}} onremove={() => {}} /></div>
              <div class="drop-panel"><LogoDrop set onpaste={() => {}} onchoose={() => {}} onremove={() => {}} /></div>
            </div>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Posting link · none (Add link) · yours (the pencil changes it)</p>
            <div class="row">
              {#if demoLink}
                <span class="meta"
                  >Plano, TX · <a class="specimen-source" href={demoLink} onclick={(e) => e.preventDefault()}
                    >{new URL(demoLink).host}</a
                  ></span
                >
                <Button
                  bind:element={linkAnchor}
                  variant="ghost"
                  size="sm"
                  square
                  icon={Pencil}
                  aria-label="Change the posting link"
                  {@attach tip("Change the posting link")}
                  onclick={() => (linkOpen = true)}
                />
              {:else}
                <span class="meta">Plano, TX · pasted</span>
                <Button bind:element={linkAnchor} variant="ghost" size="sm" icon={Link} onclick={() => (linkOpen = true)}
                  >Add link</Button
                >
              {/if}
            </div>
            <Popover bind:open={linkOpen} anchor={linkAnchor} aria-label="Posting link">
              {#if linkOpen}<LinkEdit url={demoLink} removable={demoLink !== null} onsave={saveDemoLink} />{/if}
            </Popover>
            <p class="meta">Saving takes 600ms here, so the panel shows it busy.</p>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Link panel · empty · yours (Remove) · read from the posting · not a link</p>
            <div class="drops">
              <div class="drop-panel"><LinkEdit url={null} autofocus={false} onsave={async () => true} /></div>
              <div class="drop-panel">
                <LinkEdit url="https://acme.com/jobs/123" removable autofocus={false} onsave={async () => true} />
              </div>
              <div class="drop-panel">
                <LinkEdit url="https://boards.greenhouse.io/acme/jobs/1" autofocus={false} onsave={async () => true} />
              </div>
              <div class="drop-panel"><LinkEdit url="mailto:jobs@acme.com" autofocus={false} onsave={async () => true} /></div>
            </div>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">File drop (md, the setup's Experience step) · ready · files over it · taking the file</p>
            <FileDrop icon={FileUp} text="Drop your resume here" hint={`${RESUME_FORMATS}. You check every line before it’s added.`}>
              <Button variant="primary" kbd="I">Choose a file…</Button>
            </FileDrop>
            <FileDrop icon={FileUp} text="Drop to import it" hint={`${RESUME_FORMATS}. You check every line before it’s added.`} over>
              <Button variant="primary" kbd="I">Choose a file…</Button>
            </FileDrop>
            <FileDrop icon={FileUp} text="Reading your resume…" hint={RESUME_FORMATS} busy>
              <Button variant="primary" kbd="I" disabled>Choose a file…</Button>
            </FileDrop>
            <p class="meta">sm is the well inside Logo drop. A file dropped anywhere else on the window does nothing.</p>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Sources · with LinkedIn · without · no note · an icon not bundled (the blank tile)</p>
            <Sources label="Searches" sources={searchSources(true)} note={SEARCH_SOURCES_NOTE} />
            <Sources label="Searches" sources={searchSources(false)} note={SEARCH_SOURCES_NOTE} />
            <Sources label="Pulls from" sources={searchSources(false).slice(0, 2)} />
            <Sources label="Searches" sources={[...searchSources(false).slice(0, 2), { name: "Recruitee", src: null }]} />
            <p class="meta">Each icon as its brand publishes it, at 16: scaled to fit, rounded like the tile. Hover one for its name.</p>
          </div>
        </Card>
      </div>
    </section>

    <section class="section">
      <h2 class="title">Table</h2>
      <p class="meta lede">
        Headers sort: the sorted column is ink with its arrow, others show the arrow faintly on hover or focus; a second
        click reverses. Role doesn’t sort; empty On file sorts last either way. One row can be selected (Northwind, in
        the selected wash); a click selects another. With checkboxes (second table), checked rows share that wash;
        Shift-click checks a range; the header is on, mixed or off for the rows shown; Fabrikam has no checkbox.
      </p>
      <Card>
        <div class="table">
          <Table
            columns={appColumns}
            rows={appRows}
            bind:sort={appSort}
            key={(r) => r.id}
            label="Applications (specimen)"
            selected={appSelected}
            onselect={(r) => (appSelected = r.id)}
          >
            {#snippet cell(row, column)}
              {#if column.key === "status"}
                <Badge tone={statusTone[row.status]}>{statuses.find((s) => s.value === row.status)?.label}</Badge>
              {:else if column.key === "resume"}
                <a class="file" href="#review">{row.resume}</a>
              {:else if column.key === "onFile"}
                {row.onFile ?? "—"}
              {:else if column.key === "company"}
                <CompanyMark>{row.company}</CompanyMark>
              {:else}
                {row[column.key as "date" | "role" | "now" | "projected"]}
              {/if}
            {/snippet}
          </Table>
        </div>
      </Card>
      <Card>
        <div class="table">
          <Table
            columns={appColumns}
            rows={appRows}
            key={(r) => r.id}
            label="Applications with checkboxes (specimen)"
            bind:checked={appChecked}
            checkable={(r) => r.status !== "rejected"}
            checkLabel={(r) => `Select ${r.company}`}
          >
            {#snippet cell(row, column)}
              {#if column.key === "status"}
                <Badge tone={statusTone[row.status]}>{statuses.find((s) => s.value === row.status)?.label}</Badge>
              {:else if column.key === "resume"}
                <a class="file" href="#review">{row.resume}</a>
              {:else if column.key === "onFile"}
                {row.onFile ?? "—"}
              {:else if column.key === "company"}
                <CompanyMark>{row.company}</CompanyMark>
              {:else}
                {row[column.key as "date" | "role" | "now" | "projected"]}
              {/if}
            {/snippet}
          </Table>
        </div>
      </Card>
    </section>

    <!-- ═══════════ Leaderboard: score pill, time track, a table's details ═══════════ -->
    <section class="section">
      <h2 class="title">Leaderboard</h2>
      <p class="meta lede">
        Settings → Benchmark’s parts. A score that isn’t a fit: a neutral pill in ink 3 and its whole number, never
        green. A typical time on a track to 4× its target, the slowest 1 in 10 fainter, a tick at the target, your own
        median under it. In a table, headers carry tooltips and a row opens its details under it (Opus, open; the
        hairline goes under the details).
      </p>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            {#each scorePills as p (p.name)}
              <div class="row">
                <ScorePill value={p.value} label="Score {Math.round(p.value)} (specimen)" />
                <span class="meta">{p.name}</span>
              </div>
            {/each}
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            {#each timeTracks as t (t.name)}
              <div class="row">
                <TimeTrack seconds={t.seconds} slow={t.slow ?? null} target={t.target} yours={t.yours ?? null} />
                <span class="meta">{t.name}</span>
              </div>
            {/each}
          </div>
        </Card>
      </div>
      <Card>
        <div class="table">
          <Table
            columns={boardColumns}
            rows={boardRows}
            bind:sort={boardSort}
            key={(r) => r.id}
            label="Leaderboard (specimen)"
            expanded={(r) => boardOpen.includes(r.id)}
          >
            {#snippet cell(row, column)}
              {#if column.key === "route"}
                <span class="row nowrap">
                  <CompanyMark size={20} src={AGENTS[row.agent].icon} />
                  <button
                    type="button"
                    class="board-name"
                    aria-expanded={boardOpen.includes(row.id)}
                    onclick={() =>
                      (boardOpen = boardOpen.includes(row.id)
                        ? boardOpen.filter((x) => x !== row.id)
                        : [...boardOpen, row.id])}
                  >
                    {row.name}
                  </button>
                </span>
              {:else if column.key === "score"}
                <ScorePill value={row.score} label="Score {Math.round(row.score)}" {@attach tip(`${row.score} before rounding`)} />
              {:else if column.key === "time"}
                <TimeTrack seconds={row.time} slow={row.slow} target={30} yours={row.yours} />
              {:else if row.cost === null}
                <span class="board-none">No price</span>
              {:else}
                ${row.cost.toFixed(3)}
              {/if}
            {/snippet}
            {#snippet detail(row)}
              <p class="board-detail meta">
                {row.name}’s details: the score’s sum, then its sources side by side (the pane draws them).
              </p>
            {/snippet}
          </Table>
        </div>
      </Card>
    </section>

    <!-- ═══════════ Heatmap ═══════════ -->
    <section class="section">
      <h2 class="title">Heatmap</h2>
      <p class="meta lede">
        Postings added and applications sent, by day. Shades step against the busiest day shown; hover a day for what
        happened.
      </p>
      <Card pad>
        <Heatmap counts={heatBusy} end={heatEnd} label="Activity (specimen), last 26 weeks">
          {#snippet caption()}Most of your activity lands on Tuesdays.{/snippet}
        </Heatmap>
      </Card>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            <p class="label">No activity yet</p>
            <Heatmap counts={heatNone} end={heatEnd} weeks={12} label="No activity (specimen), last 12 weeks" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">12 weeks, no caption</p>
            <Heatmap counts={heatBusy} end={heatEnd} weeks={12} label="Activity (specimen), last 12 weeks" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Since history began (Sep 23)</p>
            <Heatmap
              counts={heatBusy}
              end={heatEnd}
              start={heatStart}
              weeks={12}
              label="Activity (specimen), since Sep 23"
            />
          </div>
        </Card>
      </div>
    </section>

    <!-- ═══════════ Bar chart ═══════════ -->
    <section class="section">
      <h2 class="title">Bar chart</h2>
      <p class="meta lede">
        The ledger: estimated cost by day, each bar stacked by token kind from the baseline up (output first, in the
        accent). One dashed rule at the busiest day, its value over the trailing end; sparse ticks under their bars. Hover
        a bar, or Tab in and use ←/→, Home and End: the other bars step back and its tooltip opens beside it. 8px apart
        up to 14 bars, 2px up to 60, 1px past; a fraction of a cent still shows 2px; a quiet day keeps a 2px stub.
      </p>
      <Card pad>
        <div class="tile">
          <p class="label">30 days, stacked by kind</p>
          <BarChart bars={barsMonth} format={usd} label="Estimated cost by day (specimen), last 30 days" />
        </div>
      </Card>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            <p class="label">7 days, a weekday under each bar</p>
            <BarChart bars={barsWeek} format={usd} label="Estimated cost by day (specimen), last 7 days" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">90 days, dense: 1px apart</p>
            <BarChart bars={barsQuarter} format={usd} label="Estimated cost by day (specimen), last 90 days" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">One series: cents, a sliver, quiet days, 96px, label tooltips</p>
            <BarChart bars={barsSmall} format={usd} height={96} label="Estimated cost by day (specimen), last 7 days" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">All 0: the baseline and a stub a day, no rule</p>
            <BarChart bars={barsZero} format={usd} label="Estimated cost by day (specimen), nothing yet" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">No bars: the baseline alone</p>
            <BarChart bars={[]} format={usd} label="Estimated cost by day (specimen), no days" />
          </div>
        </Card>
      </div>
    </section>

    <!-- ═══════════ Meter, stacked bar ═══════════ -->
    <section class="section">
      <h2 class="title">Meter, stacked bar</h2>
      <p class="meta lede">
        A share as a 48×4 meter (any share above 0 shows 2px). Parts of a whole as one 8px pill, the parts 2px apart in
        the data steps, the first darkest; a part of 0 is left out, a sliver shows 2px. Legends key them with
        <code>StepKey</code>.
      </p>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            {#each meterStates as m (m.name)}
              <div class="row">
                <Meter value={m.value} label="Share of cost (specimen, {m.name.toLowerCase()})" />
                <span class="num">{Math.round(m.value * 100)}%</span>
                <span class="meta">{m.name}</span>
              </div>
            {/each}
          </div>
        </Card>
        {#each mixStates as mix (mix.name)}
          <Card pad>
            <div class="tile">
              <p class="label">{mix.name}</p>
              <StackedBar segments={mix.segments} label="Tokens by kind (specimen)" />
              <div class="row">
                {#each mix.segments as s, i (s.label)}
                  <span class="row nowrap meta"><StepKey step={segmentStep(i)} />{s.label}</span>
                {/each}
              </div>
            </div>
          </Card>
        {/each}
      </div>
    </section>

    <!-- ═══════════ Benchmark charts ═══════════ -->
    <section class="section">
      <h2 class="title">Benchmark charts</h2>
      <p class="meta lede">
        Settings → Benchmark's overview, composed at the sheet's widest (712px), then each chart in its states. A route is
        drawn in its maker's color (<code>--maker-*</code>, the logo's own hue) beside its maker's mark; partial routes
        follow under Partial, a stand-in is outlined or hollow. Hover any mark, or Tab in and use the arrows, Home and End.
      </p>
      <div class="pane-width">
        <BenchOverview view={benchSample} />
      </div>
      <div class="grid cols-3">
        <Card pad>
          <div class="tile">
            <p class="label">RankBars: linear, a leader, partial</p>
            <RankBars items={rankQuality} scale={{ max: 100 }} label="Quality (specimen)" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Log scale, estimated (outlined)</p>
            <RankBars items={rankCost} scale={{ log: true, min: 0.03, max: 18 }} label="Cost (specimen)" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">A target tick; empty</p>
            <RankBars items={rankTime} scale={{ max: 183 }} target={{ value: 58, label: "target 58 s" }} label="Time (specimen)" />
            <RankBars items={[]} scale={{ max: 1 }} label="Nothing ranked (specimen)" />
          </div>
        </Card>
      </div>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            <p class="label">StackRows: parts, a part of 0, stand-ins with the aside</p>
            <StackRows rows={stackRows} label="Index (specimen)" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Narrow (under 560px): the aside moves into the tooltip</p>
            <div class="narrow-chart"><StackRows rows={stackRows} label="Index, narrow (specimen)" /></div>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Scatter: log x, quadrant, frontier, hollow, crowded labels, one left off</p>
            <Scatter
              points={scatterPoints}
              x={scCost}
              y={scY}
              quadrant={{ x: 1.5, y: 78.9, label: "Most attractive" }}
              frontier={["haiku", "flash"]}
              label="Index against cost (specimen)"
            />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">A target; one point</p>
            <Scatter
              points={[pt("sonnet", "anthropic", "Sonnet", 37, 78.1)]}
              x={{ min: 10, max: 250, log: true, ticks: [10, 20, 50, 100, 200], format: (v) => `${v} s`, title: "Time per posting (log)" }}
              y={scY}
              target={{ x: 58, label: "target" }}
              height={200}
              label="Index against time (specimen)"
            />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">LineTrend: a floor, gaps, dashes within a maker, end labels pushed apart</p>
            <LineTrend
              lines={trendLines}
              snapshots={["Nov 16 · reference", `Nov 17 · ${deviceLabel}`, `Nov 18 · ${deviceLabel}`]}
              y={trendY}
              floor={{ value: 200 / 3, label: "An empty suggestion scores 66.7" }}
              label="Tailoring quality (specimen)"
            />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Eight snapshots: every other label; dotted</p>
            <LineTrend lines={longLine} snapshots={longSnapshots} y={{ min: 70, max: 90, ticks: [70, 80, 90], format: (v) => String(v) }} height={200} label="Quality over eight snapshots (specimen)" />
          </div>
        </Card>
      </div>
      <Card pad>
        <div class="row">
          {#each ["dot", "ring", "bar", "outline", "line", "dashed", "dotted"] as const as k (k)}
            <span class="row nowrap meta"><SeriesKey kind={k} color={M.google.color} />{k}</span>
          {/each}
          <span class="row nowrap meta"><SeriesKey color={M.anthropic.color} />Anthropic</span>
          <span class="row nowrap meta"><SeriesKey color={M.openai.color} />OpenAI</span>
          <span class="row nowrap meta"><SeriesKey />No maker</span>
        </div>
      </Card>
    </section>

    <!-- ═══════════ Route lines and mixes ═══════════ -->
    <section class="section">
      <h2 class="title">Route lines and mixes</h2>
      <p class="meta lede">
        Settings → Agents' Who does what and Your mix, at the role column's width. Every route the benchmark timed sits
        on its role's line by its median against the target (two thirds along); Tailoring's is a plot against quality.
        Hover a route or a card for what it changes; Tab into a line and use the arrows, ⏎ to choose.
      </p>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            <p class="label">A line: current (click another), not valid every first try</p>
            <RouteLine
              points={readLine}
              target={8}
              label="Reading (specimen)"
              onchoose={(k) => (routeOn = k)}
              onpreview={(k) => (routeHover = k)}
            />
            <p class="meta">{routeHover ? `In hand: ${routeHover}` : `Runs on ${routeOn}`}</p>
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">Crowded labels, blocked, a preview ring, past the line's end</p>
            <RouteLine points={crowdedLine} target={20} label="Coaching (specimen)" />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">A plot: quality up, the frontier, blocked, preview</p>
            <RouteLine
              points={tailorPlot}
              target={30}
              plot={{ min: 65, max: 90 }}
              frontier={["haiku", "flash", "sonnet", "gpt", "opus"]}
              label="Tailoring (specimen)"
            />
          </div>
        </Card>
        <Card pad>
          <div class="tile">
            <p class="label">One route; none</p>
            <RouteLine points={[rp("only", CLAUDE, "Sonnet", 6.2, { current: true })]} target={15} label="Writing (specimen)" />
            <RouteLine points={[]} target={15} label="Nothing timed (specimen)" />
          </div>
        </Card>
      </div>
      <div class="pane-width">
        <Card pad>
          <div class="tile">
            <p class="label">MixPicker: presets, your own where you are</p>
            <MixPicker cards={mixSample} label="Your mix (specimen)" onpreview={(k) => (mixPreview = k)} />
            <p class="meta">{mixPreview ? `In hand: ${mixPreview}` : "Hover a card"}</p>
            <p class="label">A preset on, one that can't be chosen, your own as a note</p>
            <MixPicker cards={mixCardStates} label="Your mix, states (specimen)" />
            <p class="label">No totals; a warning</p>
            <MixPicker cards={mixEmpty} label="Your mix, empty (specimen)" />
          </div>
        </Card>
      </div>
      <Card pad>
        <div class="row">
          <p class="label">Menu with groups (a role's route)</p>
          <Menu bind:value={routeMenu} options={routeMenuOptions} label="Reading runs on" size="sm" />
        </div>
      </Card>
    </section>

    <!-- ═══════════ Backdrop ═══════════ -->
    <section class="section">
      <h2 class="title">Backdrop</h2>
      <p class="meta lede">
        Settings → Appearance: a picture behind the top of the Overview, veiled and screened in paper so ink reads on
        it, fading out to paper (white in light, near black in dark). Switch the theme above to see both. The toolbar
        lies over it unpainted and without its crumb; scroll the sample and it takes its paper and hairline back.
      </p>
      <div class="backdrop-frame">
        <Toolbar chrome={false} over clear={!backdropScrolled}>
          {#snippet crumbs()}{/snippet}
          <Button icon={FileUp} kbd="I">Import resume</Button>
          <Button variant="primary" icon={ClipboardPaste} kbd="V">Paste from clipboard</Button>
        </Toolbar>
        <div class="backdrop-scroll" onscroll={(e) => (backdropScrolled = e.currentTarget.scrollTop > 0)}>
          <Backdrop name="meadow" />
          <div class="backdrop-content">
            <h3 class="headline">What’s up next, Jane?</h3>
            <Card pad>
              <div class="tile">
                <p class="label">Cards let it through, faintly</p>
                <p class="meta">Paste a job link or a posting’s text and it lands here.</p>
              </div>
            </Card>
          </div>
        </div>
      </div>
    </section>

    <!-- ═══════════ Showcase ═══════════ -->
    <section class="section">
      <h2 class="title">Showcase</h2>
      <p class="meta lede">
        A picture as a panel beside a form (Startup): as painted, no veil or fade, its card at the foot letting it
        through faintly. With a card; with notes longer than the room (the card scrolls); the picture alone. Forced
        colors: the card alone.
      </p>
      <div class="showcases">
        <div class="showcase-frame">
          <Showcase name="meadow">
            <ReleaseNotes notes="Add or change a posting’s link from the job header or Applications." version="0.9.0" date="2026-11-17T16:49:53Z" />
          </Showcase>
        </div>
        <div class="showcase-frame">
          <Showcase name="meadow">
            <ReleaseNotes notes={RELEASE_LINES} version="0.9.0" date="2026-11-17T16:49:53Z" />
          </Showcase>
        </div>
        <div class="showcase-frame"><Showcase name="meadow" /></div>
      </div>
    </section>

    <!-- ═══════════ Release notes ═══════════ -->
    <section class="section">
      <h2 class="title">Release notes</h2>
      <p class="meta lede">
        A release’s notes as a changelog: the version and the day over its changes. One paragraph becomes a change a
        sentence; lines stay lines; a short lead before a colon is the change’s title. Without a version, the list
        alone (Settings → About).
      </p>
      <Card pad>
        <div class="release-samples">
          <ReleaseNotes notes={RELEASE_PROSE} version="0.8.0" date="2026-11-17T16:49:53Z" />
          <ReleaseNotes notes={RELEASE_LINES} version="0.9.0" />
          <ReleaseNotes notes={RELEASE_PROSE} />
          <ReleaseNotes
            notes={RELEASE_MARKDOWN}
            version="0.16.3"
            date="2026-12-19T16:49:53Z"
            onlink={(url) => toast(`Opens ${url}`)}
          />
        </div>
      </Card>
    </section>

    <!-- ═══════════ What's new ═══════════ -->
    <section class="section">
      <h2 class="title">What’s new</h2>
      <p class="meta lede">
        The first launch on a new version, once: the release’s picture fading into the card with the title on it, then
        its notes folded to two (Show n more; three or fewer show whole). Unfolded, it grows to 560px (here capped at
        320) and the notes scroll, hairlines where content runs under. Without a picture, the app icon. Floats in the
        window’s lower right; Got it, × or Esc closes it.
      </p>
      <div class="whats-new">
        <WhatsNew
          version="0.11.0"
          date="2026-11-17T16:49:53Z"
          notes={WHATS_NEW}
          picture="/backdrops/meadow.webp"
          onrelease={() => toast("Opens the release on GitHub")}
          ondismiss={() => toast("Got it")}
        />
        <div style:--wn-room="320px">
          <WhatsNew
            version="0.10.0"
            date="2026-11-17T16:49:53Z"
            notes={WHATS_NEW}
            picture="/backdrops/sakura.webp"
            onrelease={() => {}}
            ondismiss={() => {}}
          />
        </div>
        <WhatsNew
          version="0.10.1"
          date="2026-11-09T16:49:53Z"
          notes={"- Modern sans keeps a role’s dates on one line when the company name is long.\n- Fixes: Benchmark’s chart no longer clips its tallest bar."}
          picture={null}
          onrelease={() => {}}
          ondismiss={() => {}}
        />
        <WhatsNew
          version="0.16.3"
          date="2026-12-19T16:49:53Z"
          notes={RELEASE_MARKDOWN}
          picture={null}
          onrelease={() => toast("Opens the release on GitHub")}
          onlink={(url) => toast(`Opens ${url}`)}
          ondismiss={() => toast("Got it")}
        />
      </div>
    </section>

    <!-- ═══════════ Tooltips ═══════════ -->
    <section class="section">
      <h2 class="title">Tooltips</h2>
      <p class="meta lede">
        One at a time, centered above what you hover (below when there’s no room above). The first opens after 300ms of
        rest, the next at once, so a chart reads as you move along it. Keyboard focus opens it at once; Esc, a click,
        scrolling or leaving closes it. A label, or data: a title and its value, rows, legend keys, a note.
      </p>
      <Card pad>
        <div class="tips">
          {#each tipKinds as kind (kind.name)}
            <div class="tile">
              <p class="label">{kind.name}</p>
              <Tooltip content={kind.content} />
            </div>
          {/each}
        </div>
      </Card>
      <Card pad>
        <div class="tile">
          <p class="label">Live · hover, or Tab to a button</p>
          <div class="row">
            {#each tipKinds as kind (kind.name)}
              <Button size="sm" {@attach tip(kind.content)}>{kind.name}</Button>
            {/each}
          </div>
        </div>
      </Card>
    </section>

    <!-- ═══════════ Feedback ═══════════ -->
    <section class="section">
      <h2 class="title">Feedback</h2>
      <div class="grid cols-2">
        <Card pad>
          <div class="tile">
            <p class="label">Toast · success with action · warning · error · neutral</p>
            <div class="row">
              <Button size="sm" onclick={exportDemo}>Success</Button>
              <Button size="sm" onclick={() => toast("Check the rewrite: “24/7” isn’t in your resume", { tone: "warn" })}>Warning</Button>
              <Button size="sm" onclick={() => toast("Claude Code isn’t signed in. Run `claude` in Terminal and sign in.", { tone: "danger" })}>Error</Button>
              <Button size="sm" onclick={() => toast("Cancelled", { tone: "neutral" })}>Neutral</Button>
            </div>
            <p class="meta">Errors stay until dismissed; the rest leave after 5 s (8 s with an action).</p>
          </div>
        </Card>
        <Card>
          {#key replay}
            <Empty title="No postings yet" body="Paste a job link or the posting’s text, and the score shows up in a few seconds.">
              {#snippet action()}<Button variant="primary" kbd="V">Paste from clipboard</Button>{/snippet}
            </Empty>
          {/key}
        </Card>
      </div>
    </section>

    <!-- ═══════════ Steps ═══════════ -->
    <section class="section">
      <h2 class="title">Steps</h2>
      <p class="meta lede">
        The first-run setup’s progress: a bar per step, done and current in accent, no names on screen (each is its
        tooltip and what assistive tech reads). The fill sweeps in from the leading edge as you go on and back out as you
        go back. Done steps are buttons back to themselves.
      </p>
      <div class="grid">
        <Card pad>
          <div class="tile">
            <p class="label">First step · a middle one (done steps are buttons) · the last · all done · no way back</p>
            <Steps steps={SETUP} current={0} label="Setup, first step" onselect={() => {}} />
            <Steps steps={SETUP} current={3} label="Setup, a middle step" onselect={() => {}} />
            <Steps steps={SETUP} current={5} label="Setup, the last step" onselect={() => {}} />
            <Steps steps={SETUP} current={6} label="Setup, all done" />
            <Steps steps={SETUP} current={3} label="Setup without a way back" />
            <p class="meta">Hover a step for its name; a done one lightens on hover.</p>
          </div>
        </Card>
      </div>
      <Card pad>
        <div class="tile">
          <p class="label">Live · a step turning: .turn in, exit({"{ side }"}) out</p>
          <Steps steps={SETUP.slice(0, TURNS.length)} current={turnAt} label="Sample steps" onselect={turnTo} />
          <div class="turns">
            {#key turnAt}
              <div
                class="turns__page"
                style:--side={turnForward ? 1 : -1}
                style:--wait={turned ? "var(--dur-fast)" : "0ms"}
                out:exit={{ side: turnForward ? -1 : 1 }}
              >
                <h3 class="title turn" style:--i="0">{TURNS[turnAt].title}</h3>
                <p class="meta turn" style:--i="1">{TURNS[turnAt].body}</p>
              </div>
            {/key}
          </div>
          <div class="row">
            <Button variant="ghost" disabled={turnAt === 0} onclick={() => turnTo(turnAt - 1)}>Back</Button>
            <Button variant="primary" disabled={turnAt === TURNS.length - 1} onclick={() => turnTo(turnAt + 1)}>
              Continue
            </Button>
          </div>
        </div>
      </Card>
    </section>

    <!-- ═══════════ Sheet ═══════════ -->
    <section class="section">
      <h2 class="title">Sheet</h2>
      <p class="meta lede">
        Settings over the window: a modal dialog on a scrim, the rail on the sidebar’s tone (a search, the panes, the
        version at its foot), the pane on paper with its title and Close, its body scrolling on its own. Esc, Close or
        a click on the scrim closes it, and focus goes back to what opened it. A search that matches nothing says so.
        While it’s open, toasts show over its pane and the screen’s keys are off.
      </p>
      <div class="row">
        <Button onclick={() => openSheet()}>Open the sheet</Button>
        <Button onclick={() => openSheet("zzz")}>Open on a search with no match</Button>
      </div>
      {#if sheetPane}
        <Sheet
          label="Sample settings"
          title={SHEET_PANES.find((p) => p.id === sheetPane)?.label ?? ""}
          keys={{ "/": () => sheetSearch?.focus(), "mod+f": () => sheetSearch?.focus() }}
          onclose={() => (sheetPane = null)}
        >
          {#snippet rail()}
            <Input
              bind:this={sheetSearch}
              size="md"
              placeholder="Search"
              aria-label="Search sample settings"
              bind:value={sheetQuery}
            />
            {#if sheetShown.length}
              <Nav label="Sample panes">
                {#each sheetShown as p (p.id)}
                  <NavItem icon={p.icon} current={sheetPane === p.id} onclick={() => (sheetPane = p.id)}>{p.label}</NavItem>
                {/each}
              </Nav>
            {:else}
              <p class="sheet-note">No settings match “{sheetQuery.trim()}”.</p>
            {/if}
            <p class="sheet-note sheet-version num">gliide 0.7.1</p>
          {/snippet}
          <p class="sheet-lede">One pane at a time; its lede, then its card.</p>
          <Card pad>
            <div class="tile">
              <p class="label">A toast while the sheet is open shows over its pane</p>
              <div class="row">
                <Button size="sm" onclick={exportDemo}>Success</Button>
                <Button size="sm" onclick={() => toast("Couldn’t save the settings: disk full", { tone: "danger" })}>
                  Error
                </Button>
              </div>
              {#each { length: 14 } as _, i (i)}
                <p class="meta">Line {i + 1}: enough of them to scroll the body on its own, under the pane’s title.</p>
              {/each}
            </div>
          </Card>
        </Sheet>
      {/if}
    </section>

    <!-- ═══════════ Desk ═══════════ -->
    <section class="section">
      <h2 class="title">Desk</h2>
      <p class="meta lede">
        100% fits the page to the desk's width. With the job's map, the pane splits: the map fills its top, the desk
        moves down under it, and the page shrinks so the two fill the pane exactly; the map takes the height the page
        leaves, at least 160px. A remote job has no map.
      </p>
      <div class="grid cols-3">
        <div class="desk-frame">
          <Desk pages={FITS}>
            {#snippet status()}<Badge tone="gain" dot>Fits on 1 page</Badge>{/snippet}
          </Desk>
        </div>
        <div class="desk-frame">
          <Desk pages={FITS}>
            {#snippet status()}<Badge tone="gain" dot>Fits on 1 page</Badge>{/snippet}
            {#snippet above()}<PlaceMap places={[PLANO]} onopen={() => {}} />{/snippet}
          </Desk>
        </div>
        <div class="desk-frame">
          <Desk pages={OVER} zoom={75}>
            {#snippet status()}<Badge tone="warn" dot>2 pages: over by 1</Badge>{/snippet}
          </Desk>
        </div>
      </div>
    </section>

    <!-- ═══════════ Place map ═══════════ -->
    <section class="section">
      <h2 class="title">Place map</h2>
      <p class="meta lede">
        Where the job is, as a maps search shows a town: the pin in accent with its name, the boundary dashed, the towns
        and roads around it in graphite, the place and its region labeled on top. Static; a click (or M on the job)
        opens it in Maps. Several places: framed together, the label counts them, and a pager at the foot steps the
        camera to each and back to all (its count shows them all). Until the tiles arrive, and when they can't, the name
        and region stand in.
      </p>
      <div class="grid cols-2">
        <div class="map-frame"><PlaceMap places={[PLANO]} onopen={() => {}} /></div>
        <div class="map-frame"><PlaceMap places={[MCLEAN]} /></div>
        <div class="map-frame"><PlaceMap places={[RIVERWOODS, MCLEAN, PLANO]} onopen={() => {}} /></div>
        <div class="map-frame"><PlaceMap places={[RIVERWOODS, MCLEAN, PLANO]} current={1} onopen={() => {}} /></div>
        <div class="map-frame"><PlaceMap places={[PLANO]} unavailable /></div>
      </div>
    </section>

    <!-- ═══════════ Chrome ═══════════ -->
    <section class="section">
      <h2 class="title">Toolbar, nav, key footer</h2>
      <Card>
        <Toolbar chrome={false}>
          {#snippet crumbs()}<a href="#review">Applications</a>{/snippet}
          <Button icon={ExternalLink}>Open applications.csv</Button>
          <Button variant="primary" icon={ClipboardPaste} kbd="V">Paste from clipboard</Button>
          <hr />
          <WindowControls
            maximized={wcMaximized}
            onminimize={() => toast("Minimize window")}
            ontogglemaximize={() => (wcMaximized = !wcMaximized)}
            onclose={() => toast("Close window")}
          />
        </Toolbar>
        <div class="wc-states">
          <div class="wc-state">
            <span class="meta">Default (unmaximized)</span>
            <WindowControls
              onminimize={() => toast("Minimize window")}
              ontogglemaximize={() => toast("Maximize window")}
              onclose={() => toast("Close window")}
            />
          </div>
          <div class="wc-state">
            <span class="meta">Maximized (restore)</span>
            <WindowControls
              maximized
              onminimize={() => toast("Minimize window")}
              ontogglemaximize={() => toast("Restore window")}
              onclose={() => toast("Close window")}
            />
          </div>
          <div class="wc-state wc-state--picture">
            <span class="meta">Surface tray (over picture)</span>
            <WindowControls
              surface
              onminimize={() => toast("Minimize window")}
              ontogglemaximize={() => toast("Maximize window")}
              onclose={() => toast("Close window")}
            />
          </div>
        </div>
        <div class="chrome">
          <div class="nav-sample">
            <Nav label="Nav states (specimen)">
              <NavItem href="#review" icon={ListChecks} current meta={12}>Current</NavItem>
              <NavItem href="#review" icon={Archive}>Default</NavItem>
              <NavItem icon={SlidersHorizontal} aria-haspopup="dialog" onclick={() => openSheet()}>A button: opens the sheet</NavItem>
              <NavItem href="#review" quiet meta={78}>
                {#snippet lead()}<CompanyMark size={16} />{/snippet}Quiet entry with a long title that truncates
              </NavItem>
              <NavItem
                href="#review"
                quiet
                sub="Senior Front-End Engineer, Payments Platform"
                status={{ label: "Rejected", tone: "danger" }}
              >
                {#snippet lead()}<CompanyMark size={28} />{/snippet}
                {#snippet trailing()}<ScoreBar bar={false} now={70} projected={76} />{/snippet}
                A company with a long name that truncates
              </NavItem>
              <NavItem
                href="#review"
                quiet
                sub="Senior Front-End Engineer, Payments Platform"
                status={{ label: "Applied", tone: "accent" }}
                busy="Suggesting…"
              >
                {#snippet lead()}<CompanyMark size={28} />{/snippet}
                {#snippet trailing()}<ScoreBar bar={false} projected={61} />{/snippet}
                Busy: a model call running for it
              </NavItem>
              <NavItem
                icon={SlidersHorizontal}
                sub="gliide-data"
                status={{ label: "Offline", tone: "warn" }}
                onclick={() => openSheet()}
              >
                GitHub sync
              </NavItem>
            </Nav>
          </div>
          <KeyFooter keys={reviewKeys} />
        </div>
        <!-- `bare`: the Commands button alone, inside another toolbar (the chat's composer). -->
        <div class="keys-bare">
          <span class="meta">Bare, in the chat composer’s toolbar</span>
          <KeyFooter bare keys={reviewKeys} />
        </div>
      </Card>
    </section>

    <section class="group">
      <h2 class="title">Action card</h2>
      <p class="meta">Reviewable workspace proposals and copy-ready profile suggestions for the Home agent: pending, destructive, inline tweak, copyable profile edit, removal, accepted/done (with undo), rejected and undone.</p>
      <div class="action-cards">
        {#each demoCards as c, i (c.id)}
          <ActionCard
            card={c}
            onaccept={() =>
              (demoCards[i] = {
                ...c,
                state: "accepted",
                undoable: true,
                resultNote: c.domain === "profile" ? "Marked done" : "Applied in specimen",
              })}
            onreject={() => (demoCards[i] = { ...c, state: "rejected" })}
            oncopy={(text) => toast(`Copied: ${text.slice(0, 48)}`)}
            ontweak={(patch) => {
              if (c.domain === "profile") {
                const text = patch.text ?? c.editable?.text ?? "";
                demoCards[i] = {
                  ...c,
                  title: patch.title ?? c.title,
                  editable: c.editable ? { ...c.editable, ...patch } : null,
                  lines: [{ kind: "add", label: "Suggested", text }],
                  copyText: text || null,
                };
                return;
              }
              const title = patch.title ?? c.editable?.title ?? c.title;
              const dates = patch.dates ?? c.editable?.dates ?? "";
              demoCards[i] = {
                ...c,
                title: `Add ${title}`,
                editable: c.editable ? { ...c.editable, ...patch } : null,
                lines: [
                  { kind: "add", label: "New section", text: "Certifications" },
                  { kind: "add", label: "Entry", text: [title, patch.subtitle ?? c.editable?.subtitle, dates].filter(Boolean).join(" · ") },
                ],
              };
            }}
            onundo={() =>
              (demoCards[i] =
                c.domain === "profile"
                  ? { ...c, state: "pending", undoable: false, resultNote: null }
                  : { ...c, state: "undone", undoable: false, resultNote: "Undone" })}
            onopen={(r) => toast(`Would open ${r}`)}
          />
        {/each}
      </div>
    </section>
  </div>
</div>

<style>
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
  }
  .spec {
    display: grid;
    gap: var(--space-16);
    max-width: 1280px;
    margin-inline: auto;
    padding: var(--space-10) var(--space-10) var(--space-16);
  }
  .spec__head {
    display: grid;
    gap: var(--space-1);
  }
  .spec__head .meta {
    max-width: 64ch;
    margin: 0;
  }
  .section {
    display: grid;
    gap: var(--space-4);
  }
  .lede {
    max-width: 72ch;
    margin: calc(var(--space-2) * -1) 0 0;
  }
  .grid {
    display: grid;
    gap: var(--space-4);
  }
  .cols-2 {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .cols-3 {
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  @media (max-width: 1100px) {
    .cols-2,
    .cols-3 {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .nowrap {
    flex-wrap: nowrap;
  }
  .pane-width {
    display: grid;
    gap: var(--space-8);
    max-width: 712px;
  }
  .narrow-chart {
    max-width: 480px;
  }
  .tile {
    display: grid;
    gap: var(--space-3);
    align-content: start;
  }
  code {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    color: var(--ink-3);
  }
  .swatch {
    display: grid;
    grid-template-columns: 40px 1fr;
    gap: 0 var(--space-3);
    align-items: center;
  }
  .swatch i {
    grid-row: span 2;
    width: 40px;
    height: 40px;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    box-shadow: var(--shadow-border);
  }
  .ramp {
    display: grid;
    gap: var(--space-3);
  }
  .ramp > div {
    display: grid;
    grid-template-columns: 200px 1fr;
    align-items: baseline;
    gap: var(--space-4);
  }
  .score-sample {
    font-family: var(--font-display);
    font-size: var(--text-score);
    line-height: var(--leading-score);
    letter-spacing: var(--tracking-score);
  }
  .score-sample small {
    font-size: 0.5em;
    color: var(--ink-3);
  }
  .lg {
    font-size: var(--text-lg);
    line-height: var(--leading-lg);
    letter-spacing: var(--tracking-lg);
  }
  .md {
    font-size: var(--text-md);
    line-height: var(--leading-md);
    letter-spacing: var(--tracking-md);
  }

  /* ── The framed window ── */
  .frame {
    display: grid;
    grid-template-columns: var(--sidebar-width) minmax(0, 1fr);
    height: 800px;
    overflow: hidden;
    border-radius: var(--radius-lg);
    border: 1px solid transparent;
    background: var(--paper);
    box-shadow: var(--shadow-page);
  }
  .frame__sidebar {
    display: grid;
    grid-template-rows: var(--toolbar-height) auto minmax(0, 1fr) auto;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-4);
    min-width: 0;
    padding: 0 var(--space-3) var(--space-3);
    background: var(--sidebar);
    box-shadow: inset -1px 0 0 var(--line);
  }
  .lights {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding-inline: var(--space-2);
  }
  .lights i {
    width: 12px;
    height: 12px;
    border-radius: var(--radius-full);
    background: var(--line-strong);
  }
  .frame__recent {
    display: grid;
    align-content: start;
    gap: var(--space-1);
  }
  .frame__recent .label {
    padding: var(--space-2) var(--space-2) 0;
  }
  .frame__main {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .split {
    flex: 1;
    display: grid;
    grid-template-columns: minmax(var(--column-min), 520px) minmax(0, 1fr);
    min-height: 0;
  }
  .column {
    display: grid;
    align-content: start;
    gap: var(--space-6);
    min-height: 0;
    overflow: auto;
    overscroll-behavior: contain;
    padding: var(--space-6) var(--space-5) 0;
    box-shadow: inset -1px 0 0 var(--line);
  }
  .job {
    display: grid;
    gap: var(--space-2);
    padding-inline: var(--space-1);
  }
  /* As the job header: the 48px mark spans the company and the title, from the company's cap height to its baseline. */
  .named {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    column-gap: var(--space-3);
    row-gap: var(--space-0-5);
    align-items: start;
  }
  .lead {
    display: flex;
    grid-row: span 2;
    margin-top: 6px;
  }
  .company {
    margin: 0;
    font-size: var(--text-lg);
    line-height: var(--leading-lg);
    letter-spacing: var(--tracking-lg);
    font-weight: var(--weight-medium);
    color: var(--ink-2);
  }
  /* As the job screen: sections share the change groups' inset. */
  .skills,
  .changes {
    display: grid;
    margin-inline: calc(var(--space-2) * -1);
  }
  .fold {
    display: grid;
  }
  .chips {
    padding: var(--space-2) var(--space-3) 0;
  }
  .fold-all {
    display: flex;
    justify-content: flex-end;
    margin-block: calc(var(--space-3) * -1) calc(var(--space-4) * -1);
  }
  .note {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    padding: 0 var(--space-3) var(--space-3) calc(var(--space-3) + 16px + var(--space-3));
  }
  .picker-anchor {
    margin-top: calc(var(--space-4) * -1);
  }
  .picker {
    display: grid;
    gap: var(--space-0-5);
    padding: var(--space-3);
    justify-items: start;
  }
  .picker .label {
    padding-bottom: var(--space-1);
  }
  .drops {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-4);
  }
  /* LogoDrop and LinkEdit as their popovers hold them. */
  .drop-panel {
    border: 1px solid transparent;
    border-radius: var(--radius-lg);
    background: var(--surface);
    box-shadow: var(--shadow-popover);
  }
  .specimen-source {
    color: var(--accent-text);
    text-decoration: none;
  }
  @media (hover: hover) {
    .specimen-source:hover {
      text-decoration: underline;
    }
  }
  .keys-wrap {
    position: sticky;
    bottom: 0;
    margin-inline: calc(var(--space-5) * -1);
  }
  .rows {
    display: grid;
    padding: 0 var(--space-2) var(--space-2);
  }
  .demo-body {
    margin: 0;
    padding: var(--space-2) var(--space-3);
  }
  .working-pane {
    position: relative;
    display: grid;
    place-items: center;
    height: 280px;
    border-radius: var(--radius-md);
    background: var(--paper);
    overflow: hidden;
  }
  .part-progress {
    padding: 0 var(--space-3) var(--space-3);
  }
  .table {
    overflow: hidden;
    border-radius: var(--radius-lg);
  }
  /* The leaderboard specimen: a route's name as its disclosure, a missing price, the details' stand-in. */
  .board-name {
    padding: 0;
    border: 0;
    border-radius: var(--radius-xs);
    background: none;
    font: inherit;
    font-weight: var(--weight-medium);
    color: var(--ink);
    cursor: default;
  }
  .board-none {
    color: var(--ink-3);
  }
  .board-detail {
    margin: 0;
    padding: var(--space-3) var(--space-4);
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    background: var(--sunken);
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .file {
    color: var(--accent-text);
    text-decoration: none;
  }
  .desk-frame {
    display: grid;
    height: 520px;
    overflow: hidden;
    border-radius: var(--radius-lg);
    border: 1px solid transparent;
    box-shadow: var(--shadow-border);
  }
  .map-frame {
    height: 200px;
    overflow: hidden;
    border-radius: var(--radius-lg);
    border: 1px solid transparent;
    box-shadow: var(--shadow-border);
  }
  /* The sample sheet's rail: a note when nothing matches, the version at its foot; its pane's lede. */
  .sheet-note {
    margin: 0;
    padding-inline: var(--space-2);
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
    color: var(--ink-3);
  }
  .sheet-version {
    margin-top: auto;
  }
  .sheet-lede {
    margin: 0 0 var(--space-4);
    color: var(--ink-2);
  }
  /* The leaving step and the arriving one share the cell while they cross. */
  .turns {
    display: grid;
    min-height: 96px;
  }
  .turns__page {
    grid-area: 1 / 1;
    display: grid;
    align-content: start;
    gap: var(--space-2);
  }
  .turns__page p {
    margin: 0;
  }
  .backdrop-frame {
    position: relative;
    height: 640px;
    overflow: hidden;
    border-radius: var(--radius-lg);
    border: 1px solid transparent;
    background: var(--paper);
    box-shadow: var(--shadow-border);
  }
  .backdrop-scroll {
    position: relative;
    height: 100%;
    overflow: auto;
    overscroll-behavior: contain;
  }
  .backdrop-content {
    position: relative;
    display: grid;
    gap: var(--space-6);
    max-width: 560px;
    margin-inline: auto;
    padding: calc(var(--toolbar-height) + var(--space-10)) var(--space-6) 640px;
  }
  .backdrop-content :global(.card) {
    background: color-mix(in oklab, var(--surface) var(--backdrop-card), transparent);
  }
  .backdrop-content .headline {
    margin: 0;
  }
  .showcases {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: var(--space-4);
  }
  .showcase-frame {
    height: 360px;
  }
  .whats-new {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--space-6);
  }
  .release-samples {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    align-items: start;
    gap: var(--space-8);
  }
  .chrome {
    display: grid;
    grid-template-columns: var(--sidebar-width) minmax(0, 1fr);
    align-items: end;
  }
  .nav-sample {
    padding: var(--space-3);
  }
  /* The rolling fit's demo, as wide as a Recent entry in the sidebar. */
  .rolling-nav {
    width: calc(var(--sidebar-width) - 2 * var(--space-3));
  }
  .keys-bare {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: var(--space-3);
    padding: var(--space-1-5) var(--space-3);
    box-shadow: inset 0 1px 0 var(--line);
  }

  /* ── The synthetic sheet (stands in for the renderer's SVG) ── */
  :global(.sheet) {
    height: 792px;
    padding: 40px 44px;
    color: var(--page-ink);
    font-family: var(--font-display);
    font-size: 10.5px;
    line-height: 1.32;
    letter-spacing: 0;
  }
  :global(.sheet h1) {
    margin: 0 0 1px;
    font-size: 19px;
    font-weight: var(--weight-semibold);
  }
  :global(.sheet h2) {
    margin: 6px 0 2px;
    padding: 1px 0;
    font-size: 11px;
    font-weight: var(--weight-semibold);
    box-shadow:
      inset 0 1px 0 var(--page-ink),
      inset 0 -1px 0 var(--page-ink);
  }
  :global(.sheet ul) {
    margin: 0;
    padding-inline-start: 14px;
  }
  :global(.sheet__contact) {
    margin-bottom: 4px;
  }
  :global(.sheet__entry) {
    display: flex;
    justify-content: space-between;
    margin-top: 3px;
    font-weight: var(--weight-semibold);
  }
  :global(.sheet__entry em) {
    font-weight: var(--weight-regular);
  }
  :global(.sheet__sub) {
    font-style: italic;
  }
  :global(.sheet__mark) {
    background: var(--page-mark);
  }

  /* Score bar: each state beside its bar, at a table cell's width. */
  .bars {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 176px;
    align-items: center;
    gap: var(--space-3) var(--space-8);
  }
  .bars p {
    margin: 0;
  }
  .bars--alone {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  /* Tooltips: each kind in place, as wide as it draws. */
  .tips {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: var(--space-6) var(--space-4);
  }
  .tips .tile {
    justify-items: start;
  }
  .action-cards {
    display: grid;
    gap: var(--space-3);
    max-width: var(--column-max);
  }
  .wc-states {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-4);
    padding: var(--space-3) var(--space-4);
    box-shadow: inset 0 -1px 0 var(--line);
  }
  .wc-state {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
  .wc-state--picture {
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-md);
    background: var(--desk);
  }
</style>
