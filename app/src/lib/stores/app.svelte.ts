// What the shell and every screen share: jobs (the sidebar's counts and Recent), applications, company logos, the
// library (bank and masters counts), settings, the agents' statuses (and each role's route over them), the models
// their aliases last ran, the model calls running and updates. Each refresh keeps the last good value when a command
// fails (lists start empty, the agents unknown), so the window always draws; the failure goes to the console.

import {
  agentStatuses,
  appError,
  applications,
  checkUpdate,
  deleteJob,
  getSettings,
  installUpdate,
  jobs,
  library,
  logos,
  logoUrl,
  models as servedModels,
  onLogos,
  onProgress,
  onSync,
  onUpdate,
  restoreRounds,
  running,
  setApplicationUrl,
  setSettings,
  setStatus as saveStatus,
  setUrl,
  syncStatus,
  updateStatus,
  type Agent,
  type AgentStatus,
  type AppStatus,
  type ApplicationRow,
  type JobRow,
  type Progress,
  type Library,
  type Role,
  type LogoRow,
  type Settings,
  type SyncStatusView,
  type UpdateStatus,
} from "$lib/api";
import { AGENT_LIST, AGENTS, ROLES, type AgentInfo, type PresetRoutes } from "$lib/agents";
import { modelName } from "$lib/models";
import { LIFETIME_WITH_ACTION_MS, toast } from "$lib/ui/toast.svelte";
import { theme } from "./theme.svelte";

async function attempt<T>(what: string, call: () => Promise<T>): Promise<T | undefined> {
  try {
    return await call();
  } catch (e) {
    console.error(`${what}: ${appError(e).message}`);
    return undefined;
  }
}

/** A role's route as screens show it. */
export interface RouteView {
  role: Role;
  /** The agent it runs on. */
  info: AgentInfo;
  /** That agent's status; null while unknown. */
  status: AgentStatus | null;
  /** The `--model` alias or name it asks for; empty until settings load. */
  model: string;
}

class AppStore {
  /** Postings, newest first. */
  jobs = $state<JobRow[]>([]);
  /** The first `jobs()` answered: until then an empty list means "not known yet", not "no postings". */
  jobsLoaded = $state(false);
  applications = $state<ApplicationRow[]>([]);
  /** Postings without an application yet ("Not sent" in Applications), newest first. */
  unsent = $derived(this.jobs.filter((j) => j.status === null));
  /** Each company's logo URL by company key (`companyKey` on jobs and applications); none without a logo. */
  logos = $state<Record<string, string>>({});
  /** Null until the first load, or when it failed. */
  library = $state<Library | null>(null);
  settings = $state<Settings | null>(null);
  /** Every agent's status, in the order claude, codex, antigravity; null while unknown (not checked, or it failed). */
  agents = $state<AgentStatus[] | null>(null);
  /** Each role's route: the agent it runs on (as screens name it, and its status) and the model it asks for. Claude
   *  Code with no model named until settings load. */
  routes = $derived.by(() => {
    const s = this.settings;
    const of = (role: Role): RouteView => {
      const agent = s?.routes[role] ?? "claude";
      return { role, info: AGENTS[agent], status: this.status(agent), model: s?.agents[agent].models[role] ?? "" };
    };
    return { read: of("read"), tailor: of("tailor"), write: of("write"), coach: of("coach") };
  });
  /** The agents the roles run on, each once, Tailoring's first, then in the list's order. */
  routed = $derived.by(() => {
    const s = this.settings;
    const used = new Set<Agent>(s ? Object.values(s.routes) : ["claude"]);
    const first = s?.routes.tailor ?? "claude";
    return [AGENTS[first], ...AGENT_LIST.filter((a) => a.id !== first && used.has(a.id))];
  });
  /** Each `--model` alias or name asked for → the model id that last answered it; empty until one has. */
  models = $state<Record<string, string>>({});
  /** The model calls running, oldest first (`listen` keeps it current). */
  calls = $state<Progress[]>([]);
  /** Updates: this build's version, a newer release once a check found one, a check or install running. */
  update = $state<UpdateStatus | null>(null);
  /** GitHub private-repo sync status (updated live by the `sync` event). */
  sync = $state<SyncStatusView | null>(null);
  #lastSyncDataRev = 0;
  /** Postings deleted while their Undo is still offered: out of every list, still in the store. */
  #deleting = new Set<string>();

  async refreshJobs() {
    const rows = await attempt("jobs", jobs);
    if (!rows) return;
    this.jobs = rows.filter((r) => !this.#deleting.has(r.id));
    this.jobsLoaded = true;
  }

  /** Moves or inserts a job clipped from the browser extension to the top of Recent. */
  acceptClip(job: JobRow) {
    this.#deleting.delete(job.id);
    this.jobs = [job, ...this.jobs.filter((j) => j.id !== job.id)];
    this.jobsLoaded = true;
  }

  /**
   * Deletes a posting with Undo: it leaves every list at once and is deleted for good (its reviews and letter too;
   * its application stays, without the link) when the toast's Undo runs out. Quitting before then keeps it.
   */
  deleteJob(row: JobRow) {
    if (this.#deleting.has(row.id)) return;
    this.#deleting.add(row.id);
    this.jobs = this.jobs.filter((j) => j.id !== row.id);
    const timer = setTimeout(() => void this.#purge(row.id), LIFETIME_WITH_ACTION_MS);
    toast(`Deleted ${[row.company, row.role].filter(Boolean).join(" · ")}`, {
      action: {
        label: "Undo",
        run: () => {
          clearTimeout(timer);
          this.#deleting.delete(row.id);
          void this.refreshJobs();
        },
      },
    });
  }

  async #purge(id: string) {
    try {
      const rows = await deleteJob(id);
      this.#deleting.delete(id);
      this.jobs = rows.filter((r) => !this.#deleting.has(r.id));
      void this.refreshApplications();
    } catch (e) {
      this.#deleting.delete(id);
      toast(`Couldn’t delete the posting: ${appError(e).message}`, { tone: "danger" });
      void this.refreshJobs();
    }
  }

  async refreshApplications() {
    const rows = await attempt("applications", applications);
    if (rows) this.applications = rows;
  }

  /**
   * Sets the applications' status at once, here and on their postings (the sidebar's Recent), and saves them in one
   * call (rewriting applications.csv); puts each back, with the error in a toast, if the save fails. Moving to Offer or
   * Rejected cancels their upcoming rounds; a toast says so, with Undo. Resolves whether it saved.
   */
  async setStatus(rows: ApplicationRow[], status: AppStatus): Promise<boolean> {
    if (!rows.length) return true;
    const before = new Map(rows.map((r) => [r.id, r.status]));
    const byJob = new Map(rows.flatMap((r) => (r.job ? [[r.job, r.id] as const] : [])));
    const put = (of: (id: string) => AppStatus) => {
      this.applications = this.applications.map((a) => (before.has(a.id) ? { ...a, status: of(a.id) } : a));
      this.jobs = this.jobs.map((j) => {
        const id = byJob.get(j.id);
        return id ? { ...j, status: of(id) } : j;
      });
    };
    put(() => status);
    try {
      const set = await saveStatus([...before.keys()], status);
      this.#putApplications(set.applications);
      if (set.cancelled.length) {
        const n = set.cancelled.length;
        toast(n === 1 ? "Cancelled the upcoming round" : `Cancelled ${n} upcoming rounds`, {
          action: {
            label: "Undo",
            run: async () => {
              const rows = await attempt("rounds", () => restoreRounds(set.cancelled));
              if (rows) this.#putApplications(rows);
            },
          },
        });
      }
      return true;
    } catch (e) {
      put((id) => before.get(id) ?? status);
      toast(appError(e).message, { tone: "danger" });
      return false;
    }
  }

  /** Puts these applications, as saved, in place of the ones with their ids. */
  putApplications(rows: ApplicationRow[]) {
    this.#putApplications(rows);
    const status = new Map(rows.flatMap((r) => (r.job ? [[r.job, r.status] as const] : [])));
    this.jobs = this.jobs.map((j) => (status.has(j.id) ? { ...j, status: status.get(j.id) ?? j.status } : j));
  }

  #putApplications(rows: ApplicationRow[]) {
    const saved = new Map(rows.map((a) => [a.id, a]));
    this.applications = this.applications.map((a) => saved.get(a.id) ?? a);
  }

  /**
   * Sets a link as yours: a posting's (its application's follows), or the link of an application with no posting
   * (`null`: removed). Puts the saved rows in place; a failure goes to a toast. Resolves whether it saved.
   */
  async setLink(target: { job: string } | { application: string }, url: string | null): Promise<boolean> {
    try {
      if ("job" in target) {
        const row = await setUrl(target.job, url);
        this.jobs = this.jobs.map((j) => (j.id === row.id ? row : j));
        this.applications = this.applications.map((a) => (a.job === row.id ? { ...a, url: row.url } : a));
      } else {
        this.#putApplications([await setApplicationUrl(target.application, url)]);
      }
      return true;
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
      return false;
    }
  }

  async refreshLogos() {
    const rows = await attempt("logos", logos);
    if (rows) this.logos = Object.fromEntries(rows.map((row) => [row.key, logoUrl(row)]));
  }

  /** Shows the logo just set (or removed, with `null`) everywhere its company appears. */
  putLogo(key: string, row: LogoRow | null) {
    const { [key]: _, ...rest } = this.logos;
    this.logos = row ? { ...rest, [key]: logoUrl(row) } : rest;
  }

  async refreshLibrary() {
    const lib = await attempt("library", library);
    if (lib) this.library = lib;
  }

  /** `agent`'s status; null while unknown. */
  status(agent: Agent): AgentStatus | null {
    return this.agents?.find((a) => a.agent === agent) ?? null;
  }

  /** On in Settings, found and signed in: the role menus offer it, and calls may run on it. */
  offers(agent: Agent): boolean {
    const status = this.status(agent);
    return !!this.settings?.agents[agent].enabled && !!status?.found && status.signedIn === true;
  }

  /** `agent`'s status lists `model` (Claude Code's aliases always do). */
  lists(agent: Agent, model: string): boolean {
    return !!this.status(agent)?.models.some((m) => m.id === model);
  }

  /**
   * Runs each role in `routes` on the agent and model it names (Settings' presets; Benchmark's Use the best per role
   * and Use for …), with Undo in a toast that puts back the routes and models those roles had. A role already on its
   * route is left alone; with nothing to change, nothing is saved. Resolves whether it saved; a failed save says why in
   * a toast.
   */
  async applyRoutes(routes: Partial<PresetRoutes>): Promise<boolean> {
    if (!this.settings) return false;
    const before = $state.snapshot(this.settings);
    const roles = ROLES.map((r) => r.id).filter((role) => {
      const r = routes[role];
      return !!r && (before.routes[role] !== r.agent || before.agents[r.agent].models[role] !== r.model);
    });
    if (!roles.length) return true;
    const next = { ...before.routes };
    const agents = { ...before.agents };
    for (const role of roles) {
      const { agent, model } = routes[role]!;
      next[role] = agent;
      agents[agent] = { ...agents[agent], models: { ...agents[agent].models, [role]: model } };
    }
    try {
      await this.saveSettings({ ...before, routes: next, agents });
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
      return false;
    }
    toast(this.#moved(roles, routes), {
      action: { label: "Undo", run: () => void this.#restoreRoutes(roles, before) },
    });
    return true;
  }

  /** "Reading and coaching now run on Sonnet; tailoring now runs on Opus". */
  #moved(roles: Role[], routes: Partial<PresetRoutes>): string {
    const by = new Map<string, string[]>();
    for (const role of roles) {
      const name = this.modelName(routes[role]!.model);
      by.set(name, [...(by.get(name) ?? []), ROLES.find((r) => r.id === role)!.name.toLowerCase()]);
    }
    const and = (words: string[]) =>
      words.length < 2 ? words[0] : `${words.slice(0, -1).join(", ")} and ${words.at(-1)}`;
    const text = [...by].map(([name, rs]) => `${and(rs)} now ${rs.length > 1 ? "run" : "runs"} on ${name}`).join("; ");
    return text[0].toUpperCase() + text.slice(1);
  }

  /** Undo for `applyRoutes`: `roles` back on the routes they had, with the models they had on both agents. */
  async #restoreRoutes(roles: Role[], before: Settings) {
    const now = this.settings;
    if (!now) return;
    const routes = { ...now.routes };
    const agents = { ...now.agents };
    for (const role of roles) {
      for (const agent of new Set([before.routes[role], now.routes[role]])) {
        agents[agent] = { ...agents[agent], models: { ...agents[agent].models, [role]: before.agents[agent].models[role] } };
      }
      routes[role] = before.routes[role];
    }
    try {
      await this.saveSettings({ ...now, routes, agents });
    } catch (e) {
      toast(`Couldn’t undo: ${appError(e).message}`, { tone: "danger" });
    }
  }

  /** Checks every agent again (all three at once). */
  async refreshAgents() {
    const statuses = await attempt("agent statuses", agentStatuses);
    if (statuses) this.agents = statuses;
  }

  /** Looks for a newer release now (Settings → About's Check now). */
  async checkUpdate() {
    const status = await attempt("check update", checkUpdate);
    if (status) this.update = status;
  }

  /** Installs the newer release and relaunches; a failure stays in `update.error` and a toast. */
  async installUpdate() {
    try {
      await installUpdate();
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    }
  }

  /** After a model call: what each alias ran, for the names the chat shows. */
  async refreshModels() {
    const served = await attempt("models", servedModels);
    if (served) this.models = served;
  }

  /**
   * The model `asked` (an alias, slug or name) runs, by name: "Sonnet 5.5" once a call said which, "Sonnet" before;
   * an agent's own name for it ("Gemini 3.8 Flash (Medium)") when one lists it.
   */
  modelName(asked: string) {
    const served = this.models[asked] ?? asked;
    for (const status of this.agents ?? []) {
      const listed = status.models.find((m) => m.id === served);
      if (listed) return listed.name;
    }
    return modelName(served);
  }

  /** Keeps `calls`, `update`, `sync`, and fetched/synced `logos` current until the returned function runs. */
  async listen(): Promise<() => void> {
    let stops: (() => void)[];
    try {
      stops = await Promise.all([
        onProgress((calls) => (this.calls = calls)),
        onUpdate((status) => (this.update = status)),
        onLogos(() => void this.refreshLogos()),
        onSync((status) => this.#applySyncStatus(status)),
      ]);
    } catch (e) {
      console.error(`events: ${appError(e).message}`);
      return () => {};
    }
    const [now, update, sync] = await Promise.all([
      attempt("running", running),
      attempt("update status", updateStatus),
      attempt("sync status", syncStatus),
    ]);
    if (now) this.calls = now;
    if (update) this.update = update;
    if (sync) {
      this.#lastSyncDataRev = sync.dataRev;
      this.sync = sync;
    }
    return () => stops.forEach((stop) => stop());
  }

  /** Applies a live `SyncStatusView` update, refreshing local stores whenever a background pull/merge wrote data. */
  putSyncStatus(status: SyncStatusView) {
    this.#applySyncStatus(status);
  }

  #applySyncStatus(status: SyncStatusView) {
    const pulled = status.dataRev > this.#lastSyncDataRev;
    this.#lastSyncDataRev = status.dataRev;
    this.sync = status;
    if (pulled) {
      void Promise.all([
        this.loadSettings(),
        this.refreshLibrary(),
        this.refreshJobs(),
        this.refreshApplications(),
        this.refreshLogos(),
      ]);
    }
  }

  async loadSettings() {
    const settings = await attempt("settings", getSettings);
    if (!settings) return;
    this.settings = settings;
    theme.apply(settings.theme);
  }

  /** Saves settings and applies the theme; rejects with an `AppError` so the Settings screen can say why. */
  async saveSettings(settings: Settings) {
    this.settings = await setSettings(settings);
    theme.apply(this.settings.theme);
  }

  /**
   * The first-run setup is due: settings and the library are in, the setup was never done or skipped, and there's no
   * bank yet (someone with a bank is already using the app, whatever their settings say).
   */
  setupDue = $derived(
    this.settings !== null && !this.settings.onboarded && this.library !== null && this.library.bank === null,
  );

  /** Ends the first-run setup (done or skipped) for good. */
  async finishSetup() {
    if (!this.settings || this.settings.onboarded) return;
    try {
      await this.saveSettings({ ...this.settings, onboarded: true });
    } catch (e) {
      toast(`Couldn’t save that setup is done: ${appError(e).message}`, { tone: "danger" });
    }
  }

  /**
   * Everything the shell shows, in parallel. Resolves once settings and the library are in, which is all the window
   * needs to pick its first screen; the rest goes on loading.
   */
  async load() {
    void Promise.all([
      this.refreshJobs(),
      this.refreshApplications(),
      this.refreshLogos(),
      this.refreshAgents(),
      this.refreshModels(),
    ]);
    await Promise.all([this.loadSettings(), this.refreshLibrary()]);
  }
}

export const app = new AppStore();
