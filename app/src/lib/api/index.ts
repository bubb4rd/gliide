// The app's commands, typed. Every call goes through here; screens never call `invoke` themselves.
// Types come from `bindings/` (generated from app/src-tauri/src/dto.rs by `cargo test -p gliide`).
// A failed command rejects with an `AppError` ({ kind, message }); show `message` as is.

import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import type { Accepted } from "./bindings/Accepted";
import type { AgentStatus } from "./bindings/AgentStatus";
import type { AppError } from "./bindings/AppError";
import type { ApplicationRow } from "./bindings/ApplicationRow";
import type { AppStatus } from "./bindings/AppStatus";
import type { BankEdit } from "./bindings/BankEdit";
import type { BenchEstimate } from "./bindings/BenchEstimate";
import type { BenchmarkView } from "./bindings/BenchmarkView";
import type { BenchPlan } from "./bindings/BenchPlan";
import type { BenchRunStatus } from "./bindings/BenchRunStatus";
import type { ClippedProfileDto } from "./bindings/ClippedProfileDto";
import type { CoverPart } from "./bindings/CoverPart";
import type { CoverView } from "./bindings/CoverView";
import type { CustomEdit } from "./bindings/CustomEdit";
import type { Debrief } from "./bindings/Debrief";
import type { DebriefView } from "./bindings/DebriefView";
import type { Decision } from "./bindings/Decision";
import type { DigAnswer } from "./bindings/DigAnswer";
import type { DigCapture } from "./bindings/DigCapture";
import type { DigQuestions } from "./bindings/DigQuestions";
import type { EditTargets } from "./bindings/EditTargets";
import type { EntryEdit } from "./bindings/EntryEdit";
import type { EntryView } from "./bindings/EntryView";
import type { Exported } from "./bindings/Exported";
import type { ExtensionBridgeStatus } from "./bindings/ExtensionBridgeStatus";
import type { ExtensionSettings } from "./bindings/ExtensionSettings";
import type { FeedSettingsDto } from "./bindings/FeedSettingsDto";
import type { FeedSettingsView } from "./bindings/FeedSettingsView";
import type { FeedStatus } from "./bindings/FeedStatus";
import type { FeedView } from "./bindings/FeedView";
import type { FolderPdf } from "./bindings/FolderPdf";
import type { FolderView } from "./bindings/FolderView";
import type { Heard } from "./bindings/Heard";
import type { Hearing } from "./bindings/Hearing";
import type { HomeActionPatch } from "./bindings/HomeActionPatch";
import type { HomeMention } from "./bindings/HomeMention";
import type { HomeThreadRow } from "./bindings/HomeThreadRow";
import type { HomeThreadView } from "./bindings/HomeThreadView";
import type { ImportChoices } from "./bindings/ImportChoices";
import type { ImportView } from "./bindings/ImportView";
import type { InstructTurn } from "./bindings/InstructTurn";
import type { Instructed } from "./bindings/Instructed";
import type { JobRow } from "./bindings/JobRow";
import type { JobView } from "./bindings/JobView";
import type { KeyDecision } from "./bindings/KeyDecision";
import type { Library } from "./bindings/Library";
import type { LiveRun } from "./bindings/LiveRun";
import type { LiveSession } from "./bindings/LiveSession";
import type { LiveTakenBack } from "./bindings/LiveTakenBack";
import type { LogoRow } from "./bindings/LogoRow";
import type { LogoSource } from "./bindings/LogoSource";
import type { MasterEdit } from "./bindings/MasterEdit";
import type { MasterExported } from "./bindings/MasterExported";
import type { MasterPreview } from "./bindings/MasterPreview";
import type { NotificationPermission } from "./bindings/NotificationPermission";
import type { Nudge } from "./bindings/Nudge";
import type { Place } from "./bindings/Place";
import type { PracticeTurn } from "./bindings/PracticeTurn";
import type { PrepView } from "./bindings/PrepView";
import type { PrivacyPane } from "./bindings/PrivacyPane";
import type { ProfileClipEvent } from "./bindings/ProfileClipEvent";
import type { Progress } from "./bindings/Progress";
import type { ReviewView } from "./bindings/ReviewView";
import type { Rewritten } from "./bindings/Rewritten";
import type { Round } from "./bindings/Round";
import type { RoundDraft } from "./bindings/RoundDraft";
import type { RoundsView } from "./bindings/RoundsView";
import type { RouteLatency } from "./bindings/RouteLatency";
import type { SalaryRange } from "./bindings/SalaryRange";
import type { SearchCursor } from "./bindings/SearchCursor";
import type { SearchResults } from "./bindings/SearchResults";
import type { SentView } from "./bindings/SentView";
import type { Settings } from "./bindings/Settings";
import type { SpeechStatus } from "./bindings/SpeechStatus";
import type { Spoken } from "./bindings/Spoken";
import type { StartupProblem } from "./bindings/StartupProblem";
import type { StatusSet } from "./bindings/StatusSet";
import type { StoriesView } from "./bindings/StoriesView";
import type { StoryDraft } from "./bindings/StoryDraft";
import type { StoryView } from "./bindings/StoryView";
import type { SyncAccountView } from "./bindings/SyncAccountView";
import type { SyncActionResult } from "./bindings/SyncActionResult";
import type { SyncConflictChoice } from "./bindings/SyncConflictChoice";
import type { SyncDevicePoll } from "./bindings/SyncDevicePoll";
import type { SyncDeviceStart } from "./bindings/SyncDeviceStart";
import type { SyncImportSelection } from "./bindings/SyncImportSelection";
import type { SyncNowResult } from "./bindings/SyncNowResult";
import type { SyncRepoPreview } from "./bindings/SyncRepoPreview";
import type { SyncRestoreMode } from "./bindings/SyncRestoreMode";
import type { SyncRestoreResult } from "./bindings/SyncRestoreResult";
import type { SyncStatusView } from "./bindings/SyncStatusView";
import type { UpdateStatus } from "./bindings/UpdateStatus";
import type { UsageView } from "./bindings/UsageView";
import type { WhatsNew } from "./bindings/WhatsNew";

export type * from "./bindings/Accepted";
export type * from "./bindings/Agent";
export type * from "./bindings/AgentSettings";
export type * from "./bindings/AgentsSettings";
export type * from "./bindings/AgentStatus";
export type * from "./bindings/AppError";
export type * from "./bindings/ApplicationRow";
export type * from "./bindings/AppStatus";
export type * from "./bindings/Backdrop";
export type * from "./bindings/BackgroundStatus";
export type * from "./bindings/BankEdit";
export type * from "./bindings/BankSummary";
export type * from "./bindings/BenchEstimate";
export type * from "./bindings/BenchHistory";
export type * from "./bindings/BenchIndex";
export type * from "./bindings/BenchSnapshot";
export type * from "./bindings/HistoryRoute";
export type * from "./bindings/IndexPart";
export type * from "./bindings/IndexRoute";
export type * from "./bindings/BenchmarkView";
export type * from "./bindings/BenchPart";
export type * from "./bindings/BenchPlan";
export type * from "./bindings/BenchResult";
export type * from "./bindings/BenchRole";
export type * from "./bindings/BenchRoute";
export type * from "./bindings/BenchRouteId";
export type * from "./bindings/BenchRunStatus";
export type * from "./bindings/BenchScore";
export type * from "./bindings/BenchSource";
export type * from "./bindings/BenchState";
export type * from "./bindings/BenchStep";
export type * from "./bindings/BulletView";
export type * from "./bindings/ChangeGroup";
export type * from "./bindings/ChangeState";
export type * from "./bindings/ChangeView";
export type * from "./bindings/ChipState";
export type * from "./bindings/ComponentView";
export type * from "./bindings/ContactItem";
export type * from "./bindings/CoverPart";
export type * from "./bindings/CoverView";
export type * from "./bindings/CustomEdit";
export type * from "./bindings/Decision";
export type * from "./bindings/Displaced";
export type * from "./bindings/Asked";
export type * from "./bindings/Debrief";
export type * from "./bindings/DebriefDig";
export type * from "./bindings/DebriefRead";
export type * from "./bindings/DebriefView";
export type * from "./bindings/DigAnswer";
export type * from "./bindings/DigCapture";
export type * from "./bindings/DigOp";
export type * from "./bindings/DigQuestion";
export type * from "./bindings/DigQuestions";
export type * from "./bindings/DigSkip";
export type * from "./bindings/EditTargets";
export type * from "./bindings/EntryDetails";
export type * from "./bindings/EntryEdit";
export type * from "./bindings/EntryRow";
export type * from "./bindings/EntryView";
export type * from "./bindings/ErrorKind";
export type * from "./bindings/ClippedPageSummaryDto";
export type * from "./bindings/ClippedProfileDto";
export type * from "./bindings/Exported";
export type * from "./bindings/ExtensionBridgeStatus";
export type * from "./bindings/ExtensionSettings";
export type * from "./bindings/FactKind";
export type * from "./bindings/FactLine";
export type * from "./bindings/Feature";
export type * from "./bindings/Feedback";
export type * from "./bindings/FeedAuto";
export type * from "./bindings/FeedItem";
export type * from "./bindings/FeedItemState";
export type * from "./bindings/FeedSettingsDto";
export type * from "./bindings/FeedSettingsView";
export type * from "./bindings/FeedStatus";
export type * from "./bindings/FeedView";
export type * from "./bindings/FileKind";
export type * from "./bindings/FolderFile";
export type * from "./bindings/FolderPdf";
export type * from "./bindings/FolderView";
export type * from "./bindings/GapView";
export type * from "./bindings/Heard";
export type * from "./bindings/Hearing";
export type * from "./bindings/HomeActionCard";
export type * from "./bindings/HomeActionDomain";
export type * from "./bindings/HomeActionPatch";
export type * from "./bindings/HomeActionState";
export type * from "./bindings/HomeDiffKind";
export type * from "./bindings/HomeDiffLine";
export type * from "./bindings/HomeMention";
export type * from "./bindings/HomeMentionKind";
export type * from "./bindings/HomePreviewSnapshot";
export type * from "./bindings/HomeSkipped";
export type * from "./bindings/HomeThreadRow";
export type * from "./bindings/HomeThreadView";
export type * from "./bindings/HomeTurnView";
export type * from "./bindings/ImportChoices";
export type * from "./bindings/ImportContact";
export type * from "./bindings/ImportEntry";
export type * from "./bindings/ImportGroup";
export type * from "./bindings/ImportSection";
export type * from "./bindings/ImportView";
export type * from "./bindings/InstructTurn";
export type * from "./bindings/Instructed";
export type * from "./bindings/JobHead";
export type * from "./bindings/JobRow";
export type * from "./bindings/JobView";
export type * from "./bindings/KeptShare";
export type * from "./bindings/KeyDecision";
export type * from "./bindings/Letter";
export type * from "./bindings/Library";
export type * from "./bindings/LineView";
export type * from "./bindings/LiveRun";
export type * from "./bindings/LiveSession";
export type * from "./bindings/LiveTakenBack";
export type * from "./bindings/LiveTurn";
export type * from "./bindings/LiveTurnKind";
export type * from "./bindings/LogoRow";
export type * from "./bindings/LogoSource";
export type * from "./bindings/MasterBulletPick";
export type * from "./bindings/MasterChoice";
export type * from "./bindings/MasterEdit";
export type * from "./bindings/MasterExported";
export type * from "./bindings/MasterPreview";
export type * from "./bindings/MasterRef";
export type * from "./bindings/MasterRow";
export type * from "./bindings/Mismatch";
export type * from "./bindings/Mode";
export type * from "./bindings/ModelOption";
export type * from "./bindings/NewClaim";
export type * from "./bindings/NoteLine";
export type * from "./bindings/NotificationPermission";
export type * from "./bindings/Notifications";
export type * from "./bindings/Nudge";
export type * from "./bindings/Picture";
export type * from "./bindings/Place";
export type * from "./bindings/PracticeTurn";
export type * from "./bindings/PrepGap";
export type * from "./bindings/PrepQuestion";
export type * from "./bindings/PrepView";
export type * from "./bindings/PrivacyPane";
export type * from "./bindings/ProfileClipEvent";
export type * from "./bindings/Proposal";
export type * from "./bindings/Progress";
export type * from "./bindings/QuestionGroup";
export type * from "./bindings/ReviewView";
export type * from "./bindings/Rewritten";
export type * from "./bindings/Role";
export type * from "./bindings/RoleModels";
export type * from "./bindings/Round";
export type * from "./bindings/RoundDraft";
export type * from "./bindings/RoundKind";
export type * from "./bindings/RoundState";
export type * from "./bindings/RoundsView";
export type * from "./bindings/RouteLatency";
export type * from "./bindings/Routes";
export type * from "./bindings/SalaryPeriod";
export type * from "./bindings/SalaryRange";
export type * from "./bindings/SameEntry";
export type * from "./bindings/ScoreView";
export type * from "./bindings/SearchCursor";
export type * from "./bindings/SearchResults";
export type * from "./bindings/SectionKindDto";
export type * from "./bindings/SectionRow";
export type * from "./bindings/SentFrom";
export type * from "./bindings/SentLine";
export type * from "./bindings/SentView";
export type * from "./bindings/Settings";
export type * from "./bindings/SkillChip";
export type * from "./bindings/Skipped";
export type * from "./bindings/SpeechState";
export type * from "./bindings/SpeechStatus";
export type * from "./bindings/Spoken";
export type * from "./bindings/Stage";
export type * from "./bindings/StarPart";
export type * from "./bindings/StartupKind";
export type * from "./bindings/StartupProblem";
export type * from "./bindings/StatusSet";
export type * from "./bindings/StoriesView";
export type * from "./bindings/StoryDraft";
export type * from "./bindings/StoryLink";
export type * from "./bindings/StorySource";
export type * from "./bindings/StoryTheme";
export type * from "./bindings/StoryUse";
export type * from "./bindings/StoryView";
export type * from "./bindings/SyncAccountView";
export type * from "./bindings/SyncActionResult";
export type * from "./bindings/SyncBackupManifest";
export type * from "./bindings/SyncConflictChoice";
export type * from "./bindings/SyncConflictView";
export type * from "./bindings/SyncDevicePoll";
export type * from "./bindings/SyncDevicePollState";
export type * from "./bindings/SyncDeviceStart";
export type * from "./bindings/SyncImportReport";
export type * from "./bindings/SyncImportSelection";
export type * from "./bindings/SyncLiveState";
export type * from "./bindings/SyncNowOutcome";
export type * from "./bindings/SyncNowResult";
export type * from "./bindings/SyncRepoKind";
export type * from "./bindings/SyncRepoOption";
export type * from "./bindings/SyncRepoPreview";
export type * from "./bindings/SyncRestoreMode";
export type * from "./bindings/SyncRestoreResult";
export type * from "./bindings/SyncStatusView";
export type * from "./bindings/Target";
export type * from "./bindings/TemplateRow";
export type * from "./bindings/Theme";
export type * from "./bindings/UpdateState";
export type * from "./bindings/UpdateStatus";
export type * from "./bindings/UsageDay";
export type * from "./bindings/UsageView";
export type * from "./bindings/WhatsNew";
export type * from "./bindings/Verdict";
export type * from "./bindings/WatchBoard";
export type * from "./bindings/WordingView";
export type * from "./bindings/YourUse";

/** `e` as an `AppError`: commands reject with one; anything else (a bridge failure) becomes `other`. */
export function appError(e: unknown): AppError {
  if (e && typeof e === "object" && "message" in e && "kind" in e) return e as AppError;
  return { kind: "other", message: e instanceof Error ? e.message : String(e) };
}

// ── Settings and the agents ──
/** Claude Code, Codex and Antigravity, in that order, checked at once. */
export const agentStatuses = () => invoke<AgentStatus[]>("agent_statuses");
export const getSettings = () => invoke<Settings>("get_settings");
export const setSettings = (settings: Settings) => invoke<Settings>("set_settings", { settings });
/** Live status of the opt-in local browser-extension loopback bridge. */
export const extensionBridgeStatus = () => invoke<ExtensionBridgeStatus>("extension_bridge_status");
/** Generates a fresh local pairing token for the browser extension and saves settings. */
export const regenerateExtensionToken = () => invoke<Settings>("regenerate_extension_token");
/** Each asked `--model` alias or name → the model id that last served it (what names a chat's model). */
export const models = () => invoke<Record<string, string>>("models");
/** Every model call recorded, summed per day, feature, agent and model (Settings → Usage). */
export const usage = () => invoke<UsageView>("usage");
/** Every model call recorded, one CSV row each, written to `path`. */
export const exportUsage = (path: string) => invoke<void>("export_usage", { path });
/** Each role's route and how fast it answers on this Mac, in Read, Tailor, Write, Coach order (Settings → Agents). */
export const routeLatencies = () => invoke<RouteLatency[]>("route_latencies");

// ── Benchmark ──
/** Settings → Benchmark: each role's routes ranked (best first), and the run on this Mac. */
export const benchmark = () => invoke<BenchmarkView>("benchmark");
/** How many calls `plan` makes, about how long they take, and how many each agent makes. */
export const benchmarkEstimate = (plan: BenchPlan) => invoke<BenchEstimate>("benchmark_estimate", { plan });
/** Starts `plan`, this Mac's earlier runs of its roles and routes deleted first. Rejects while a run is going. */
export const benchmarkStart = (plan: BenchPlan) => invoke<BenchRunStatus>("benchmark_start", { plan });
/** Goes on with the stopped run, skipping the runs it recorded. */
export const benchmarkResume = () => invoke<BenchRunStatus>("benchmark_resume");
/** Stops the run, the call in flight with it; event `benchmark` then says Stopped. */
export const benchmarkStop = () => invoke<void>("benchmark_stop");

// ── Startup ──
/** Why the data couldn't be opened at launch (the window then shows only Startup); `null` when it opened. */
export const startupProblem = () => invoke<StartupProblem | null>("startup_problem");
/** Quits and launches gliide again. */
export const relaunch = () => invoke<void>("relaunch");

// ── Updates ──
export const updateStatus = () => invoke<UpdateStatus>("update_status");
export const checkUpdate = () => invoke<UpdateStatus>("check_update");
/** Downloads and installs the release the last check found, then relaunches; rejects only when that failed. */
export const installUpdate = () => invoke<void>("install_update");
/** The running version's release when its notes are due (its first launch; GitHub asked, so it may take a moment),
 *  else `null`. */
export const whatsNew = () => invoke<WhatsNew | null>("whats_new");
/** Got it: `version`'s notes don't show again. */
export const dismissWhatsNew = (version: string) => invoke<void>("dismiss_whats_new", { version });

// ── Bank and masters ──
export const library = () => invoke<Library>("library");
/** `cancel` and `progress` name the import's model call with this job key. */
export const IMPORT_JOB = "import";
/**
 * Reads a resume file (.pdf, .docx, .md, .txt: one model call, emits `progress` for `IMPORT_JOB`; a v1 resume
 * JSON: none) and holds it for review: where each part goes, and the new master it makes, rendered.
 */
export const readImport = (path: string) => invoke<ImportView>("read_import", { path });
/** The waiting import as `choices` would add it. */
export const importView = (choices: ImportChoices) => invoke<ImportView>("import_view", { choices });
/** Adds the waiting import to the bank and saves its master. */
export const finishImport = (choices: ImportChoices) => invoke<Library>("finish_import", { choices });
export const discardImport = () => invoke<void>("discard_import");
/** Adds an entry named `name` at the end of bank section `section`, in no master: its id. Rejects with a sentence to
 * show (no name, or a section that holds no entries). */
export const addEntry = (section: string, name: string) => invoke<string>("add_entry", { section, name });
/** One bank entry with every bullet's wordings and which master shows which; `preview` picks the master on the desk
 * (null: the first that shows the entry; the entry alone when none does). */
export const entry = (entry: string, preview: string | null = null) =>
  invoke<EntryView>("entry", { entry, preview });
/** Edits an entry's bullet wordings (a new bank revision; masters keep the words they showed unless the edit is about
 * what one shows). Rejects with a sentence to show, e.g. when a master shows both bullets of a fold. */
export const editEntry = (entry: string, edit: EntryEdit, preview: string | null = null) =>
  invoke<EntryView>("edit_entry", { entry, edit, preview });
export const setMasterOptions = (master: string, template: string, pageLimit: number) =>
  invoke<Library>("set_master_options", { master, template, pageLimit });
/** Applies a whole-bank edit (new section, skills line/items, summary, contact) as a new bank revision. */
export const editBank = (edit: BankEdit) => invoke<Library>("edit_bank", { edit });
/** Creates a new master resume track (blank or cloned from `copyFrom`). */
export const createMaster = (
  title: string,
  template: string | null = null,
  pageLimit = 1,
  copyFrom: string | null = null,
) => invoke<Library>("create_master", { title, template, pageLimit, copyFrom });
/** Edits a master resume's selections and ordering directly without tailoring to a job posting. */
export const editMaster = (master: string, edit: MasterEdit) => invoke<Library>("edit_master", { master, edit });
/** Renders a master resume directly to SVG pages for live preview without a job posting. */
export const previewMaster = (master: string) => invoke<MasterPreview>("preview_master", { master });
/** Exports a master resume directly to PDF in the export folder without tailoring to a job posting. */
export const exportMasterPdf = (master: string) => invoke<MasterExported>("export_master_pdf", { master });

// ── Home workspace agent chat ──
/** Every Home chat thread, pinned first, then newest updated first. */
export const homeThreads = () => invoke<HomeThreadRow[]>("home_threads");
/** One Home chat thread with all turns and optional live Typst Desk preview. */
export const homeThread = (thread: string) => invoke<HomeThreadView>("home_thread", { thread });
/** Creates an empty Home chat thread. */
export const homeCreateThread = () => invoke<HomeThreadRow>("home_create_thread");
export const homeRenameThread = (thread: string, title: string) =>
  invoke<HomeThreadRow>("home_rename_thread", { thread, title });
export const homePinThread = (thread: string, pinned: boolean) =>
  invoke<HomeThreadRow>("home_pin_thread", { thread, pinned });
export const homeDeleteThread = (thread: string) => invoke<HomeThreadRow[]>("home_delete_thread", { thread });
export const homeSearchThreads = (query: string) => invoke<HomeThreadRow[]>("home_search_threads", { query });
/** Sends a prompt to the Home agent (creates a thread when `thread` is null); emits `progress` (`home:<id>`). */
export const homeSend = (thread: string | null, message: string, mentions: HomeMention[] = []) =>
  invoke<HomeThreadView>("home_send", { thread, message, mentions });
/** Accepts selected pending action cards (or all pending cards when `cards` is empty) in dependency order. */
export const homeAccept = (turn: string, cards: string[] = []) =>
  invoke<HomeThreadView>("home_accept", { turn, cards });
/** Rejects selected pending action cards (or all pending cards when `cards` is empty). */
export const homeReject = (turn: string, cards: string[] = []) =>
  invoke<HomeThreadView>("home_reject", { turn, cards });
/** Applies inline `Tweak [T]` field edits to a pending card and refreshes live preview. */
export const homeTweak = (turn: string, card: string, patch: HomeActionPatch) =>
  invoke<HomeThreadView>("home_tweak", { turn, card, patch });
/** Undoes accepted action cards (or all accepted undoable cards on the turn when `cards` is empty). */
export const homeUndo = (turn: string, cards: string[] = []) =>
  invoke<HomeThreadView>("home_undo", { turn, cards });
/** Remembered clipped profiles (LinkedIn, GitHub, portfolios, etc.) for Home chat `@` mentions. */
export const homeProfiles = () => invoke<ClippedProfileDto[]>("home_profiles");
/** Forgets a remembered clipped profile and returns the remaining list. */
export const homeDeleteProfile = (id: string) => invoke<ClippedProfileDto[]>("home_delete_profile", { id });

// ── The export folder ──
/** The export folder's PDFs, newest first. */
export const folder = () => invoke<FolderView>("folder");
/** One of them (`FolderFile.name`), its pages as SVG. */
export const folderPdf = (name: string) => invoke<FolderPdf>("folder_pdf", { name });

// ── Jobs ──
export const jobs = () => invoke<JobRow[]>("jobs");
/** Reads a link or pasted text into a posting (no model call). */
export const addJob = (input: string) => invoke<JobRow>("add_job", { input });
/** The posting's requirements (Extract, cached per posting) and every master scored. Emits `progress`. */
export const openJob = (job: string) => invoke<JobView>("open_job", { job });
export const deleteJob = (job: string) => invoke<JobRow[]>("delete_job", { job });
/** Sets the posting's salary range as yours (`null`: removed); its row with the range it now shows. */
export const setSalary = (job: string, salary: SalaryRange | null) => invoke<JobRow>("set_salary", { job, salary });
/** Sets the posting's link as yours (`null`: back to the one it was read from); its application's follows. */
export const setUrl = (job: string, url: string | null) => invoke<JobRow>("set_url", { job, url });
/** The places a job's location names, geocoded and cached (empty: remote, a country, or nothing found). */
export const places = (location: string) => invoke<Place[]>("places", { location });
/**
 * Opens the review for `job`: Suggest (cached per posting × master × Settings' suggestions-from × model; a call
 * already running for the same joins it), then the fit check. `master` null: the job's last review's, else the
 * best-ranked master. `fresh` calls Suggest again (`r`). Emits `progress`.
 */
export const startReview = (job: string, master: string | null, fresh = false) =>
  invoke<ReviewView>("start_review", { job, master, fresh });
/** As `startReview` with the job's last master, saved (with its fit score) without opening it. */
export const prepareReview = (job: string) => invoke<void>("prepare_review", { job });
/** Stops the model call running for `job`; its command rejects with kind `cancelled`. */
export const cancel = (job: string) => invoke<void>("cancel", { job });
/** The model calls running, oldest first. */
export const running = () => invoke<Progress[]>("running");
/** When a running call started, on the `performance.now()` clock. */
export const startedAt = (p: Progress) => performance.now() - (Date.now() - p.startedAt);

// ── Review (each returns the whole review, rebuilt) ──
export const decide = (review: string, key: string, decision: Decision | null) =>
  invoke<ReviewView>("decide", { review, key, decision });
/** Your wording for a change; null restores the suggested wording. */
export const setWording = (review: string, key: string, text: string | null) =>
  invoke<ReviewView>("set_wording", { review, key, text });
export const addEdit = (review: string, edit: CustomEdit) => invoke<ReviewView>("add_edit", { review, edit });
export const removeEdit = (review: string, key: string) => invoke<ReviewView>("remove_edit", { review, key });
export const toggleSkill = (review: string, term: string) => invoke<ReviewView>("toggle_skill", { review, term });
export const undo = (review: string) => invoke<ReviewView>("undo", { review });
export const redo = (review: string) => invoke<ReviewView>("redo", { review });
export const editTargets = (review: string) => invoke<EditTargets>("edit_targets", { review });
/** One model call: the line rewritten per your note, set as your wording. Emits `progress`. */
export const rewrite = (review: string, key: string, note: string) =>
  invoke<Rewritten>("rewrite", { review, key, note });
/**
 * One model call: a line no change touches (`LineView.line`; null for the summary) rewritten per your note, added as
 * your edit. Emits `progress`.
 */
export const rewriteLine = (review: string, line: string | null, note: string) =>
  invoke<Rewritten>("rewrite_line", { review, line, note });
/** Saves the change's line to the bank as a variant of its bullet (`ChangeView.savable`); the review goes on as it is. */
export const saveVariant = (review: string, key: string) => invoke<ReviewView>("save_variant", { review, key });
/** Keeps "I have `skill` experience" as a fact of bank entry `entry`: no review asks about it there again. */
export const keepFact = (review: string, entry: string, skill: string) =>
  invoke<ReviewView>("keep_fact", { review, entry, skill });
/**
 * One model call (plus an automatic 1-pass layout repair when fitting to the page limit still overflows):
 * `instruction` carried out over the page (or only `scope`: entry, bullet, note-line or skills-line ids, or
 * `"summary"`). When `autoApply` is false, each edit lands pending until `accept`; when true, edits land straight on
 * the page in one atomic undo step. `history` carries recent turns for follow-up context.
 */
export const instruct = (
  review: string,
  instruction: string,
  scope: string[],
  confirmed: string[] = [],
  history: InstructTurn[] = [],
  autoApply = false,
) => invoke<Instructed>("instruct", { review, instruction, scope, confirmed, history, autoApply });
/** Turns these changes on, one undo step; any other change in on the same line goes off (`displaced`). */
export const accept = (review: string, keys: string[]) => invoke<Accepted>("accept", { review, keys });
/** One undo step: your own edits among `keys` removed, suggestions turned off. */
export const reject = (review: string, keys: string[]) => invoke<ReviewView>("reject", { review, keys });
/**
 * A rewind of the chat, one undo step: `keys` off the page (your own edits removed, suggestions turned off), `restore`
 * (changes accepting them turned off) back to their default.
 */
export const withdraw = (review: string, keys: string[], restore: string[]) =>
  invoke<ReviewView>("withdraw", { review, keys, restore });
/** Several decisions as one undo step (`decision` null: back to the change's default). */
export const settle = (review: string, decisions: KeyDecision[]) => invoke<ReviewView>("settle", { review, decisions });
/** The PDF (no highlights) into the export folder, its application row, and the score read back from it. */
export const exportPdf = (review: string) => invoke<Exported>("export_pdf", { review });

// ── Cover letter (the open review's; each returns the letter, rendered) ──
/** The letter and its page; `letter` is null until it's written. */
export const cover = (review: string) => invoke<CoverView>("cover", { review });
/** One model call: the whole letter from the tailored resume as the draft has it now and the posting. Emits `progress`. */
export const writeCover = (review: string) => invoke<CoverView>("write_cover", { review });
/** One part of the letter in your own words. */
export const setCoverPart = (review: string, part: CoverPart, text: string) =>
  invoke<CoverView>("set_cover_part", { review, part, text });
/** One model call: paragraph `index` (from 0) rewritten per your note (may be empty). Emits `progress`. */
export const rewriteCoverParagraph = (review: string, index: number, note: string) =>
  invoke<CoverView>("rewrite_cover_paragraph", { review, index, note });
/** The letter's PDF into the export folder, recorded on the posting's application. Refuses over one page. */
export const exportCover = (review: string) => invoke<Exported>("export_cover", { review });

// ── Applications ──
export const applications = () => invoke<ApplicationRow[]>("applications");
/** Sets each application's status (all or none), rewriting applications.csv once. Moving to Offer or Rejected cancels
 *  their upcoming rounds (`cancelled`; `restoreRounds` takes them back). */
export const setStatus = (applications: string[], status: AppStatus) =>
  invoke<StatusSet>("set_status", { applications, status });
/** Sets the link of an application with no posting (`null`: removed), rewriting applications.csv. */
export const setApplicationUrl = (application: string, url: string | null) =>
  invoke<ApplicationRow>("set_application_url", { application, url });

// ── Interviews ──
/** An application's rounds: scheduled ones by when they start, then the unscheduled. */
export const rounds = (application: string) => invoke<Round[]>("rounds", { application });
/** Saves a round (a new one when `draft.id` is null). The first upcoming round of a Saved or Applied application
 *  moves it to Interviewing (`movedFrom` says from what). */
export const saveRound = (application: string, draft: RoundDraft) =>
  invoke<RoundsView>("save_round", { application, draft });
export const removeRound = (round: string) => invoke<RoundsView>("remove_round", { round });
/** Rounds a status change cancelled, upcoming again. */
export const restoreRounds = (rounds: string[]) => invoke<ApplicationRow[]>("restore_rounds", { rounds });
/** One model call: a pasted invite read into a round's fields (each it could read). Emits `progress` (`inviting`). */
export const readInvite = (application: string, text: string) =>
  invoke<RoundDraft>("read_invite", { application, text });
/** A calendar invite file (`.ics`) read into a round's fields; no model call. */
export const readInviteFile = (path: string) => invoke<RoundDraft>("read_invite_file", { path });
/** The resume the application sent: what it exported, rendered again (`marked` lines highlighted), else the exported
 *  PDF. */
export const sentResume = (application: string, marked: string[] = []) =>
  invoke<SentView>("sent_resume", { application, marked });
/** A round's prep: kept, else written now (one model call; emits `progress`, `prepping`). `again` writes it anew. */
export const prep = (round: string, again = false) => invoke<PrepView>("prep", { round, again });
/** A round's practiced answers, oldest first. */
export const practiceTurns = (round: string) => invoke<PracticeTurn[]>("practice_turns", { round });
/** One model call: your answer to prep question `question` read (emits `progress`, `practicing`), kept with it;
 *  `spoken` when it was said out loud (how long, how many words). */
export const practice = (round: string, question: string, answer: string, spoken: Spoken | null = null) =>
  invoke<PracticeTurn>("practice", { round, question, answer, spoken });
/** One model call (emits `progress`, `nudging`): nudges for prep question `question` while you answer it, read
 *  with `draft` (what you've typed; may be empty) and your last answer to it. Not kept. */
export const nudge = (round: string, question: string, draft: string) =>
  invoke<Nudge[]>("nudge", { round, question, draft });
/** Keeps what an answer said as a fact of bank entry `entry` (from practice for `round`; `null` for a story told
 *  alone, which was said for no posting). */
export const keepClaim = (round: string | null, entry: string, text: string) =>
  invoke<void>("keep_claim", { round, entry, text });
/** One model call (emits `progress`, `practicing`): `answer` to `asked` (a question the story answers, from
 *  `$lib/stories`), telling story `story` alone, read back and kept; `spoken` when it was said out loud. */
export const tellStory = (story: string, asked: string, answer: string, spoken: Spoken | null = null) =>
  invoke<PracticeTurn>("tell_story", { story, asked, answer, spoken });
/** The story's practiced tellings (Tell it), oldest first. */
export const storyTurns = (story: string) => invoke<PracticeTurn[]>("story_turns", { story });

// ── Live interview ──
/** Starts a live interview of the round: its first turn asks the prep's first question, verbatim (no model call).
 *  Rejects without a prep. */
export const liveStart = (round: string) => invoke<LiveSession>("live_start", { round });
/** A live interview as it stands, with what its readback has read so far. */
export const liveSession = (session: string) => invoke<LiveSession>("live_session", { session });
/** The round's live interviews, the newest first. */
export const liveRuns = (round: string) => invoke<LiveRun[]>("live_runs", { round });
/** `answer` to the current turn, kept first; then one model call (emits `progress`, `interviewing`, keyed by the
 *  round's job, so `cancel` stops it) for a follow-up, or none: then the next prep question, or the end past the last.
 *  No call after a question's second follow-up. A failed or cancelled call rejects with the answer kept and the
 *  session `waiting`. */
export const liveAnswer = (session: string, answer: string, spoken: Spoken | null = null) =>
  invoke<LiveSession>("live_answer", { session, answer, spoken });
/** The step a `waiting` session owes, again (one model call, as `liveAnswer`); the session as is when none is owed. */
export const liveRetry = (session: string) => invoke<LiveSession>("live_retry", { session });
/** Takes back your last answer: its turn unanswered again (a turn asked after it removed) and its text. `cancel` the
 *  round's job first. */
export const liveTakeBack = (session: string) => invoke<LiveTakenBack>("live_take_back", { session });
/** Next question: the current turn skipped (while `waiting`, the follow-up owed not asked), then the next prep
 *  question, or the end past the last. `cancel` the round's job first while waiting. */
export const liveSkip = (session: string) => invoke<LiveSession>("live_skip", { session });
/** Ends the interview with the clock as you kept it. `answer` (Send and end), when it says something, is kept on the
 *  current turn first, with no model call; `null` drops a turn unanswered. On one that ended by itself, only the clock
 *  is set. */
export const liveEnd = (session: string, activeMs: number, answer: string | null = null, spoken: Spoken | null = null) =>
  invoke<LiveSession>("live_end", { session, activeMs, answer, spoken });
/** One model call (emits `progress`, `practicing`): the ended interview's exchange on prep question `question` read as
 *  Practice reads an answer, kept as practice of the round (it counts as practiced). Read already: the row kept, no
 *  call. Rejects for a question never answered. One at a time: read the questions in turn. */
export const liveRead = (session: string, question: string) =>
  invoke<PracticeTurn>("live_read", { session, question });

// ── Spoken practice ──
/** Whether gliide can hear a spoken answer, without asking macOS. */
export const speechStatus = () => invoke<SpeechStatus>("speech_status");
/** Words Speak may hear in a round's answers: the company and the posting's terms. */
export const practiceHints = (round: string) => invoke<string[]>("practice_hints", { round });
/** Opens the microphone (asking macOS the first time); what's heard comes as `speech` events. `hints`: words it may
 *  hear (the company, the posting's terms). Rejects with why it can't. */
export const startListening = (hints: string[]) => invoke<void>("start_listening", { hints });
/** Closes the microphone: the answer heard, how long you spoke and its words. */
export const stopListening = () => invoke<Heard>("stop_listening");
/** Closes the microphone and drops what was heard. */
export const cancelListening = () => invoke<void>("cancel_listening");
/** System Settings → Privacy & Security, on the microphone or speech recognition. */
export const openSpeechSettings = (pane: PrivacyPane) => invoke<void>("open_speech_settings", { pane });

// ── Stories ──
export const stories = () => invoke<StoriesView>("stories");
export const story = (id: string) => invoke<StoryView>("story", { id });
/** Saves a story (a new one when `draft.id` is null, or one Undo brings back by its id). Words drawn from an answer
 *  (`draft.from`) are checked against it; words you typed are yours. */
export const saveStory = (draft: StoryDraft) => invoke<StoryView>("save_story", { draft });
export const removeStory = (id: string) => invoke<void>("remove_story", { id });

// ── Dig: gliide asks about an entry ──
/** One model call (emits `progress`, `digging`, keyed by the entry): the entry read and its questions; kept until the
 *  entry changes, unless `again`. */
export const digQuestions = (entry: string, again = false) => invoke<DigQuestions>("dig_questions", { entry, again });
/** One model call: your answers read; the facts in them kept at once, additions proposed. */
export const digCapture = (entry: string, answers: DigAnswer[], note: string) =>
  invoke<DigCapture>("dig_capture", { entry, answers, note });

// ── Debriefs and notifications ──
/** A round's debrief, if it has one. */
export const debrief = (round: string) => invoke<DebriefView | null>("debrief", { round });
/** Saves a round's debrief as you wrote it (no model call); its `read` is kept until the debrief changes. */
export const saveDebrief = (round: string, debrief: Debrief) => invoke<DebriefView>("save_debrief", { round, debrief });
/** One model call: the saved debrief read (emits `progress`, `debriefing`); what it found is kept with it. */
export const readDebrief = (round: string) => invoke<DebriefView>("read_debrief", { round });
/** Whether macOS lets gliide show banners. */
export const notificationPermission = () => invoke<NotificationPermission>("notification_permission");
/** Asks macOS for permission (only Turn on calls it); what it now allows. */
export const requestNotifications = () => invoke<NotificationPermission>("request_notifications");
/** System Settings → Notifications. */
export const openNotificationSettings = () => invoke<void>("open_notification_settings");

// ── Job feed (freehire) ──
/** Every row but skipped and dismissed: fits first (best score first), then not fit, checking, waiting, new. */
export const feed = () => invoke<FeedView>("feed");
/** Pulls new postings from every source that's on and checks them up to the daily cap; answers once both are done. */
export const pullFeed = () => invoke<FeedView>("pull_feed");
/** freehire's search with the feed's filters plus `query`, then LinkedIn's when it's on (no model call); `cursor` from
 *  the last page's `next` for more. */
export const searchFeed = (query: string, cursor: SearchCursor | null = null) =>
  invoke<SearchResults>("search_feed", { query, cursor });
/** Adds these jobs to the feed if missing and checks them now, past the daily cap. */
export const checkFeed = (slugs: string[]) => invoke<FeedView>("check_feed", { slugs });
/** Takes the job off the feed (its posting too, when you never opened it). */
export const dismissFeed = (slug: string) => invoke<FeedView>("dismiss_feed", { slug });
/** Reads and stores the posting if needed and marks it opened: from then on it's in Recent and Applications. */
export const openFeedJob = (slug: string) => invoke<JobRow>("open_feed_job", { slug });
export const feedSettings = () => invoke<FeedSettingsView>("feed_settings");
export const setFeedSettings = (settings: FeedSettingsDto) =>
  invoke<FeedSettingsView>("set_feed_settings", { settings });
/** System Settings → General → Login Items, where macOS holds back or lets run the pull while gliide is closed. */
export const openLoginItems = () => invoke<void>("open_login_items");

// ── Company logos ──
export const logos = () => invoke<LogoRow[]>("logos");
/** Sets the company's logo from an image file or the clipboard (a copied image file, else the copied picture), replacing
 * any. Rejects with a sentence to show when it isn't an image. */
export const setLogo = (company: string, source: LogoSource) => invoke<LogoRow>("set_logo", { company, source });
export const removeLogo = (company: string) => invoke<void>("remove_logo", { company });
/** The URL a logo shows from; a new logo gets a new one. */
export const logoUrl = (logo: LogoRow) => `${convertFileSrc(logo.key, "logo")}?v=${encodeURIComponent(logo.version)}`;

// ── GitHub private-repo sync ──
export const syncStatus = () => invoke<SyncStatusView>("sync_status");
export const syncAuthPat = (token: string) => invoke<SyncAccountView>("sync_auth_pat", { token });
export const syncDeviceStart = () => invoke<SyncDeviceStart>("sync_device_start");
export const syncDevicePoll = (deviceCode: string, interval: number) =>
  invoke<SyncDevicePoll>("sync_device_poll", { deviceCode, interval });
export const syncListRepos = () => invoke<SyncAccountView>("sync_list_repos");
export const syncPreviewRepo = (owner: string, name: string, branch: string | null = null) =>
  invoke<SyncRepoPreview>("sync_preview_repo", { owner, name, branch });
export const syncCreateRepo = (name: string, description: string | null = null) =>
  invoke<SyncActionResult>("sync_create_repo", { name, description });
export const syncRestoreRepo = (
  owner: string,
  name: string,
  branch: string | null,
  mode: SyncRestoreMode,
  selection: SyncImportSelection,
) => invoke<SyncRestoreResult>("sync_restore_repo", { owner, name, branch, mode, selection });
export const syncPush = (message: string | null = null) => invoke<SyncActionResult>("sync_push", { message });
export const syncConnectAndPush = (owner: string, name: string, branch: string | null = null) =>
  invoke<SyncActionResult>("sync_connect_and_push", { owner, name, branch });
export const syncNow = (resolutions: Record<string, SyncConflictChoice> = {}) =>
  invoke<SyncNowResult>("sync_now", { resolutions });
export const syncDisconnect = (forgetToken = false) => invoke<SyncStatusView>("sync_disconnect", { forgetToken });

// ── Events ──
/** Event `progress`: the model calls running (as `running`), whenever one starts or ends. */
export const onProgress = (handler: (calls: Progress[]) => void): Promise<UnlistenFn> =>
  listen<Progress[]>("progress", (e) => handler(e.payload));
/** Event `feed`: a row or the feed's status changed. */
export const onFeed = (handler: (s: FeedStatus) => void): Promise<UnlistenFn> =>
  listen<FeedStatus>("feed", (e) => handler(e.payload));
/** Event `benchmark`: the benchmark's run, after every call and on every change of state. */
export const onBenchmark = (handler: (s: BenchRunStatus) => void): Promise<UnlistenFn> =>
  listen<BenchRunStatus>("benchmark", (e) => handler(e.payload));
/** Event `update`: checking, what a check found, or how an install is going. */
export const onUpdate = (handler: (s: UpdateStatus) => void): Promise<UnlistenFn> =>
  listen<UpdateStatus>("update", (e) => handler(e.payload));
/** Event `notification`: a round's macOS banner was clicked; the page it opens (`/jobs/<id>`, `?debrief=<round>`). */
export const onNotification = (handler: (path: string) => void): Promise<UnlistenFn> =>
  listen<string>("notification", (e) => handler(e.payload));
/** Event `speech`: what's been heard while the microphone is open; `stopped` once it ended on its own. */
export const onSpeech = (handler: (h: Hearing) => void): Promise<UnlistenFn> =>
  listen<Hearing>("speech", (e) => handler(e.payload));
/** Event `clip`: a job posting arrived from the browser helper extension. */
export const onClip = (handler: (job: JobRow) => void): Promise<UnlistenFn> =>
  listen<JobRow>("clip", (e) => handler(e.payload));
/** Event `profile-clip`: a profile or social bio arrived from the browser helper extension for Home chat. */
export const onProfileClip = (handler: (ev: ProfileClipEvent) => void): Promise<UnlistenFn> =>
  listen<ProfileClipEvent>("profile-clip", (e) => handler(e.payload));
/** Event `logos`: one or more company logos were fetched or synced into the local store. */
export const onLogos = (handler: () => void): Promise<UnlistenFn> => listen<void>("logos", () => handler());
/** Event `sync`: GitHub sync lifecycle state changed (idle, syncing, pending, offline, or attention). */
export const onSync = (handler: (s: SyncStatusView) => void): Promise<UnlistenFn> =>
  listen<SyncStatusView>("sync", (e) => handler(e.payload));
