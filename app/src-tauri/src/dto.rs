//! What crosses the bridge: every command's arguments and results, and the events the UI listens to.
//!
//! These are view models, not the core's types: the UI gets lines ready to show (a change's text with the terms to
//! mark, its state and reason), never an `Op` to interpret. `cargo test -p gliide` regenerates their TypeScript
//! in `app/src/lib/api/bindings/` (ts-rs); the UI imports only those.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

// ── Errors ──────────────────────────────────────────────────────────────────────────────────────────────────────

/// Every command's error: a sentence the UI shows as is (DESIGN.md Voice), and what kind of failure it was.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct AppError {
    pub kind: ErrorKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ErrorKind {
    /// You cancelled it.
    Cancelled,
    /// The agent missing, signed out, timed out, or its output failed the schema.
    Agent,
    /// The posting couldn't be read (blocked site, empty page…).
    Ingest,
    /// No bank or master imported yet, or a stale id.
    Missing,
    /// SQLite, files.
    Storage,
    Other,
}

// ── Settings and the agent ──────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Theme {
    #[default]
    Light,
    Dark,
    System,
}

/// `master-only` or `bank-aware`, as `resume_core::change::Mode` serializes; bank-aware unless you choose otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum Mode {
    MasterOnly,
    #[default]
    BankAware,
}

/// The picture behind the top of the Overview (Settings → Appearance); `none` by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Backdrop {
    #[default]
    None,
    Meadow,
    Tokyo,
    Sakura,
}

/// An agent CLI gliide runs (`resume_llm::AgentKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Agent {
    #[default]
    Claude,
    Codex,
    Antigravity,
}

impl From<Agent> for resume_llm::AgentKind {
    fn from(a: Agent) -> Self {
        match a {
            Agent::Claude => Self::Claude,
            Agent::Codex => Self::Codex,
            Agent::Antigravity => Self::Antigravity,
        }
    }
}

impl From<resume_llm::AgentKind> for Agent {
    fn from(a: resume_llm::AgentKind) -> Self {
        match a {
            resume_llm::AgentKind::Claude => Self::Claude,
            resume_llm::AgentKind::Codex => Self::Codex,
            resume_llm::AgentKind::Antigravity => Self::Antigravity,
        }
    }
}

/// A kind of work gliide asks an agent for, each run on the agent and model Settings names for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Role {
    /// Postings, feed checks, imports and invites read into structure: fast, exact and the most frequent.
    Read,
    /// Suggestions, rewrites and the review's chat: reasoning grounded in the bank.
    Tailor,
    /// The cover letter: prose.
    Write,
    /// Prep, practice, nudges, the live interviewer, Dig and debriefs: conversational judgment.
    Coach,
}

impl Role {
    pub const ALL: [Self; 4] = [Self::Read, Self::Tailor, Self::Write, Self::Coach];

    /// Its name in the UI's words, for messages: "Reading", "Tailoring", "Writing", "Coaching".
    pub const fn name(self) -> &'static str {
        match self {
            Self::Read => "Reading",
            Self::Tailor => "Tailoring",
            Self::Write => "Writing",
            Self::Coach => "Coaching",
        }
    }

    /// The features it runs, in [`Feature::ALL`]'s order.
    pub fn features(self) -> Vec<Feature> {
        Feature::ALL
            .into_iter()
            .filter(|f| f.role() == self)
            .collect()
    }
}

/// The agent each role runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[ts(export)]
pub struct Routes {
    pub read: Agent,
    pub tailor: Agent,
    pub write: Agent,
    pub coach: Agent,
}

impl Routes {
    /// Every role on `agent`, as the setup chooses and as settings saved before routes load.
    pub fn all(agent: Agent) -> Self {
        Self {
            read: agent,
            tailor: agent,
            write: agent,
            coach: agent,
        }
    }

    pub fn get(&self, role: Role) -> Agent {
        match role {
            Role::Read => self.read,
            Role::Tailor => self.tailor,
            Role::Write => self.write,
            Role::Coach => self.coach,
        }
    }

    pub fn set(&mut self, role: Role, agent: Agent) {
        match role {
            Role::Read => self.read = agent,
            Role::Tailor => self.tailor = agent,
            Role::Write => self.write = agent,
            Role::Coach => self.coach = agent,
        }
    }
}

/// One agent's `--model` alias, slug or name for each role; its default to begin with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RoleModels {
    pub read: String,
    pub tailor: String,
    pub write: String,
    pub coach: String,
}

impl RoleModels {
    /// `model` for every role.
    pub fn all(model: &str) -> Self {
        Self {
            read: model.to_owned(),
            tailor: model.to_owned(),
            write: model.to_owned(),
            coach: model.to_owned(),
        }
    }

    pub fn get(&self, role: Role) -> &str {
        match role {
            Role::Read => &self.read,
            Role::Tailor => &self.tailor,
            Role::Write => &self.write,
            Role::Coach => &self.coach,
        }
    }

    pub fn get_mut(&mut self, role: Role) -> &mut String {
        match role {
            Role::Read => &mut self.read,
            Role::Tailor => &mut self.tailor,
            Role::Write => &mut self.write,
            Role::Coach => &mut self.coach,
        }
    }
}

/// One agent's own settings, kept while no role runs on it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSettings {
    /// Model calls may run on it, and the agent pickers offer it. Off, it never runs a call but is still checked
    /// (found, signed in), so it can be turned back on. An agent a role runs on is always on. On for settings saved
    /// before it existed.
    pub enabled: bool,
    /// The binary; `None` finds it (`resume_llm::AgentKind::find`).
    pub path: Option<String>,
    /// Its model for each role, so moving a role to another agent and back restores the model it had here.
    pub models: RoleModels,
}

impl AgentSettings {
    pub fn new(agent: Agent) -> Self {
        Self {
            enabled: true,
            path: None,
            models: RoleModels::all(resume_llm::AgentKind::from(agent).default_model()),
        }
    }
}

/// One agent's settings as stored, from any version: before roles it kept a model for reading postings and resumes
/// (`extractModel`) and one for every other call (`suggestModel`).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredAgentSettings {
    #[serde(default = "on")]
    enabled: bool,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    models: StoredRoleModels,
    #[serde(default)]
    extract_model: Option<String>,
    #[serde(default)]
    suggest_model: Option<String>,
}

/// Each role's model as stored; a role missing takes the older per-agent model, else the agent's default.
#[derive(Default, Deserialize)]
struct StoredRoleModels {
    read: Option<String>,
    tailor: Option<String>,
    write: Option<String>,
    coach: Option<String>,
}

impl StoredAgentSettings {
    fn load(self, agent: Agent) -> AgentSettings {
        let default = resume_llm::AgentKind::from(agent).default_model();
        // Reading was the extract model's work; every other role was the suggest model's.
        let read = self.extract_model.as_deref().unwrap_or(default);
        let rest = self.suggest_model.as_deref().unwrap_or(default);
        let m = self.models;
        AgentSettings {
            enabled: self.enabled,
            path: self.path,
            models: RoleModels {
                read: m.read.unwrap_or_else(|| read.to_owned()),
                tailor: m.tailor.unwrap_or_else(|| rest.to_owned()),
                write: m.write.unwrap_or_else(|| rest.to_owned()),
                coach: m.coach.unwrap_or_else(|| rest.to_owned()),
            },
        }
    }
}

fn on() -> bool {
    true
}

/// Each agent's settings.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentsSettings {
    pub claude: AgentSettings,
    pub codex: AgentSettings,
    pub antigravity: AgentSettings,
}

impl Default for AgentsSettings {
    fn default() -> Self {
        Self {
            claude: AgentSettings::new(Agent::Claude),
            codex: AgentSettings::new(Agent::Codex),
            antigravity: AgentSettings::new(Agent::Antigravity),
        }
    }
}

impl AgentsSettings {
    pub fn get(&self, agent: Agent) -> &AgentSettings {
        match agent {
            Agent::Claude => &self.claude,
            Agent::Codex => &self.codex,
            Agent::Antigravity => &self.antigravity,
        }
    }

    pub fn get_mut(&mut self, agent: Agent) -> &mut AgentSettings {
        match agent {
            Agent::Claude => &mut self.claude,
            Agent::Codex => &mut self.codex,
            Agent::Antigravity => &mut self.antigravity,
        }
    }
}

/// The agents' settings as stored: an agent added since loads with its defaults.
#[derive(Deserialize)]
struct StoredAgents {
    claude: Option<StoredAgentSettings>,
    codex: Option<StoredAgentSettings>,
    antigravity: Option<StoredAgentSettings>,
}

impl StoredAgents {
    fn load(self) -> AgentsSettings {
        let load = |s: Option<StoredAgentSettings>, agent| {
            s.map_or_else(|| AgentSettings::new(agent), |s| s.load(agent))
        };
        AgentsSettings {
            claude: load(self.claude, Agent::Claude),
            codex: load(self.codex, Agent::Codex),
            antigravity: load(self.antigravity, Agent::Antigravity),
        }
    }
}

/// Browser helper extension local loopback bridge settings (`docs/browser-extension.md`).
/// Off by default (opt-in) and strictly local to this device (never synced to GitHub).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExtensionSettings {
    /// Listen on `127.0.0.1` for job clips from the browser extension; off until turned on.
    #[serde(default)]
    pub enabled: bool,
    /// Bring gliide's window to front when a posting arrives from the extension.
    #[serde(default = "on")]
    pub focus_window: bool,
    /// Require a matching `X-Gliide-Token` header on `POST /v1/clip`.
    #[serde(default)]
    pub require_token: bool,
    /// Local secret token (auto-generated when `require_token` is enabled or regenerated).
    #[serde(default)]
    pub token: String,
}

impl Default for ExtensionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            focus_window: true,
            require_token: false,
            token: String::new(),
        }
    }
}

/// Live status of the local browser extension loopback bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExtensionBridgeStatus {
    pub enabled: bool,
    pub listening: bool,
    pub port: Option<u16>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Settings {
    pub theme: Theme,
    pub backdrop: Backdrop,
    /// What every review's suggestions draw on: the master alone, or the bank entries outside it too.
    pub suggestions_from: Mode,
    /// The agent each role runs on; Claude Code for all until you choose another.
    pub routes: Routes,
    /// Each agent's path and models.
    pub agents: AgentsSettings,
    /// Absolute folder for exported PDFs and `applications.csv`; `~/Documents/Resumes` by default.
    pub export_dir: String,
    /// The first-run setup (`/welcome`) is done or skipped.
    pub onboarded: bool,
    /// Look for a newer release at launch and once a day (release builds; Settings → About).
    pub check_updates: bool,
    pub notifications: Notifications,
    /// Opt-in local loopback bridge for the browser helper extension.
    pub extension: ExtensionSettings,
}

impl Settings {
    /// Where `role`'s calls run: its agent, and that agent's model for it.
    pub fn route(&self, role: Role) -> resume_llm::Route {
        let agent = self.routes.get(role);
        resume_llm::Route {
            agent: agent.into(),
            model: self.agents.get(agent).models.get(role).to_owned(),
        }
    }

    /// The agents some role runs on, each once, in `resume_llm::AgentKind::ALL`'s order.
    pub fn agents_in_use(&self) -> impl Iterator<Item = Agent> + '_ {
        resume_llm::AgentKind::ALL
            .into_iter()
            .map(Agent::from)
            .filter(|a| Role::ALL.into_iter().any(|r| self.routes.get(r) == *a))
    }
}

/// Settings as stored, from any version: what older ones lack takes its default; Claude Code's models and path,
/// stored at the top before there were other agents, move to `agents.claude`; and the one agent every call ran on
/// before routes runs every role.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSettings {
    #[serde(default)]
    theme: Theme,
    /// Settings saved before backdrops existed have none.
    #[serde(default)]
    backdrop: Backdrop,
    /// Settings saved while master-only was the default (as `defaultMode`) load bank-aware.
    #[serde(default)]
    suggestions_from: Mode,
    routes: Option<StoredRoutes>,
    /// The one agent every call ran on, before routes.
    #[serde(default)]
    agent: Agent,
    agents: Option<StoredAgents>,
    extract_model: Option<String>,
    suggest_model: Option<String>,
    claude_path: Option<String>,
    // Portable backups omit device settings. Legacy local rows have a folder but no setup flag.
    export_dir: Option<String>,
    onboarded: Option<bool>,
    /// On unless turned off, for settings saved before it existed too.
    #[serde(default = "checks_updates")]
    check_updates: bool,
    /// Settings saved before notifications existed have them all off.
    #[serde(default)]
    notifications: Notifications,
    /// Settings saved before the browser extension bridge existed have it off (opt-in).
    #[serde(default)]
    extension: ExtensionSettings,
}

/// Routes as stored: a role naming an agent this build doesn't know (or none) runs on Claude Code.
#[derive(Deserialize)]
struct StoredRoutes {
    read: Option<String>,
    tailor: Option<String>,
    write: Option<String>,
    coach: Option<String>,
}

impl StoredRoutes {
    fn load(self) -> Routes {
        let known = |a: Option<String>| {
            a.and_then(|a| serde_json::from_value(serde_json::Value::String(a)).ok())
                .unwrap_or_default()
        };
        Routes {
            read: known(self.read),
            tailor: known(self.tailor),
            write: known(self.write),
            coach: known(self.coach),
        }
    }
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = StoredSettings::deserialize(d)?;
        let agents = s.agents.unwrap_or_else(|| StoredAgents {
            claude: Some(StoredAgentSettings {
                enabled: true,
                path: s.claude_path,
                models: StoredRoleModels::default(),
                extract_model: s.extract_model,
                suggest_model: s.suggest_model,
            }),
            codex: None,
            antigravity: None,
        });
        Ok(Self {
            theme: s.theme,
            backdrop: s.backdrop,
            suggestions_from: s.suggestions_from,
            routes: s.routes.map_or(Routes::all(s.agent), StoredRoutes::load),
            agents: agents.load(),
            onboarded: s.onboarded.unwrap_or(s.export_dir.is_some()),
            export_dir: s
                .export_dir
                .filter(|path| !path.trim().is_empty())
                .unwrap_or_else(|| crate::state::default_settings().export_dir),
            check_updates: s.check_updates,
            notifications: s.notifications,
            extension: s.extension,
        })
    }
}

fn checks_updates() -> bool {
    true
}

/// Why gliide couldn't open its data at launch. The window then shows only this, with what can fix it (`Startup`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StartupProblem {
    pub kind: StartupKind,
    /// The cause in a sentence, as the store gave it.
    pub detail: String,
    /// The store file (Show in Finder).
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum StartupKind {
    /// Saved by a newer gliide than this one: updating fixes it; nothing was touched.
    Newer,
    /// Couldn't be read or opened (damaged, locked, no space…).
    Unreadable,
}

/// What Settings and the sidebar show about an agent: found (`--version`), signed in (`claude auth status`'s
/// `loggedIn`, `codex login status`, `agy models` answering), and the models it offers. The app reads no credential.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentStatus {
    pub agent: Agent,
    pub found: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// `None` when it couldn't be checked.
    pub signed_in: Option<bool>,
    /// The plan or sign-in, for the badge: Claude Code's `Pro`/`Max`…, Codex's `ChatGPT` or `API key`.
    pub plan: Option<String>,
    /// Why it isn't usable, and what to do: "Run `claude` in Terminal and sign in".
    pub problem: Option<String>,
    /// The models its menus offer: Claude Code's aliases; the ones Codex and Antigravity list (empty when they
    /// couldn't be read).
    pub models: Vec<ModelOption>,
}

/// A model an agent offers: what `--model` takes, and its name.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ModelOption {
    pub id: String,
    pub name: String,
}

/// Where updating is: nothing running, checking, or downloading and installing the newer release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    Installing,
}

/// The running version's release, shown once on its first launch (`whats_new.rs`, the `WhatsNew` card).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WhatsNew {
    pub version: String,
    /// When it was published, RFC 3339.
    pub date: Option<String>,
    /// The release's notes, as `ReleaseNotes` reads them.
    pub notes: String,
    /// The release on GitHub.
    pub url: String,
    /// The release's picture, when it carries one.
    pub picture: Option<Picture>,
}

/// An image's bytes and media type, for the UI to show as a blob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Picture {
    pub bytes: Vec<u8>,
    pub media_type: String,
}

/// What Settings → About and the sidebar show about updates (`update.rs`); the `update` event carries it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpdateStatus {
    /// This build's version.
    pub current: String,
    /// A newer release the last check found.
    pub available: Option<String>,
    /// Its release notes.
    pub notes: Option<String>,
    /// When it was published (RFC 3339), as its `latest.json` says.
    pub released: Option<String>,
    pub state: UpdateState,
    /// Share of the newer release downloaded (0–1), while installing and its size is known.
    pub progress: Option<f64>,
    /// When the last check finished (RFC 3339).
    pub checked_at: Option<String>,
    /// Why the last check or install failed.
    pub error: Option<String>,
}

// ── Bank and masters ────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Library {
    /// `None` before the first import.
    pub bank: Option<BankSummary>,
    pub masters: Vec<MasterRow>,
    /// The bank's sections in order, each entry with the masters that show it.
    pub sections: Vec<SectionRow>,
    pub templates: Vec<TemplateRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BankSummary {
    /// The person's name on the bank.
    pub name: String,
    /// Content hash of the current revision (12 hex).
    pub rev: String,
    pub entries: u32,
    pub bullets: u32,
    /// RFC 3339.
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MasterRow {
    pub id: String,
    /// The track: `Software Engineering`.
    pub title: String,
    pub template: String,
    pub page_limit: u32,
    pub entries: u32,
    /// Pages its resolved resume takes in its template.
    pub pages: u32,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SectionRow {
    pub id: String,
    pub title: String,
    /// `experience`, `projects`, `education`, `skills`, `summary`, `certifications` or `custom`.
    pub kind: String,
    pub entries: Vec<EntryRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EntryRow {
    pub id: String,
    /// The entry's name, or a skills line's label.
    pub name: String,
    pub subtitle: String,
    pub place: String,
    pub dates: String,
    /// First month, `YYYY-MM`; `None` when the printed dates couldn't be read, and for a skills line.
    pub start: Option<String>,
    /// Last month, `YYYY-MM`, or `present`; `None` as `start`.
    pub end: Option<String>,
    /// Bullets, or a skills line's items.
    pub items: u32,
    /// The first bullet's text; `""` for none and for a skills line.
    pub lead: String,
    /// Wordings beyond the bullets' texts, across the entry.
    pub variants: u32,
    /// A skills line's items; empty for an entry.
    pub skills: Vec<String>,
    pub tags: Vec<String>,
    /// Ids of the masters that show it.
    pub masters: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TemplateRow {
    pub id: String,
    pub name: String,
    pub ats_safe: bool,
    /// True for a user- or agent-created custom Typst template; false for built-ins.
    pub custom: bool,
    /// Built-in template this custom template inherits its cover letter letterhead from.
    pub base_template: Option<String>,
}

/// A resume file read for import, before anything is added: where each part goes, and the master it makes.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportView {
    /// The waiting import: `import_view` and `finish_import` name it.
    pub id: String,
    /// The file's name.
    pub file: String,
    /// The person's name as the file heads it.
    pub name: String,
    /// No bank yet: everything is new, and the file's name and contact line become the bank's.
    pub first: bool,
    pub sections: Vec<ImportSection>,
    /// The file's contact items the bank lacks; adding one puts it on every resume.
    pub contact: Vec<ImportContact>,
    /// Dates that can’t be read: "Can’t read the dates “Summer 2023” of …".
    pub warnings: Vec<String>,
    /// Entries added (kept-separate ones included).
    pub new_entries: u32,
    /// Entries merged into the bank's same entry.
    pub same_entries: u32,
    pub new_bullets: u32,
    pub new_items: u32,
    /// The master it makes, new lines highlighted, one SVG document per page.
    pub pages: Vec<String>,
    pub page_count: u32,
    pub page_limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportSection {
    /// The heading as the file prints it (the new master shows it).
    pub title: String,
    /// The bank section it joins, by its title; `None` for a new section.
    pub into: Option<String>,
    pub entries: Vec<ImportEntry>,
    pub groups: Vec<ImportGroup>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportEntry {
    /// What `ImportChoices.separate` names.
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub dates: String,
    pub bullets: u32,
    /// The bank entry with the same name and first month: merged into it unless kept separate.
    pub same: Option<SameEntry>,
    /// Kept separate: added as an entry of its own.
    pub separate: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SameEntry {
    pub name: String,
    pub subtitle: String,
    pub dates: String,
    /// The file's bullets the entry has already (as a bullet or a variant).
    pub matched: u32,
    /// The file's bullets merging adds to it.
    pub new: u32,
    /// `subtitle`, `place`, `dates`, `link`, `notes`: where the file prints something else; merging keeps the bank's.
    pub differs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportGroup {
    pub label: String,
    pub items: u32,
    /// The bank skills line it joins, by its label; `None` for a new line.
    pub into: Option<String>,
    /// Items that line lacks (all of them for a new line).
    pub new_items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportContact {
    pub text: String,
    pub url: String,
    pub chosen: bool,
}

/// How to add a waiting import.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportChoices {
    /// `ImportView.id`.
    pub import: String,
    /// Ids of entries with a same entry to add as entries of their own.
    pub separate: Vec<String>,
    /// Indexes into `ImportView.contact` to add to the contact line.
    pub contact: Vec<u32>,
    /// A master the import replaces (keeping its title, template and page limit); `None` makes a new master.
    pub replace: Option<String>,
    /// The new master's title.
    pub title: String,
}

/// One bank entry in its editor: its details, every bullet with its wordings (its text, then its variants) and which
/// master shows which, and the desk's preview.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EntryView {
    pub id: String,
    /// The bank section's title.
    pub section: String,
    pub details: EntryDetails,
    /// What you've said about the entry that its lines don't print.
    pub facts: Vec<FactLine>,
    pub bullets: Vec<BulletView>,
    /// The masters that show this entry, by title.
    pub masters: Vec<MasterRef>,
    /// The master on the desk; `None`: the entry alone, every bullet in its text.
    pub preview: Option<String>,
    /// The preview, the entry's bullets highlighted, one SVG document per page.
    pub pages: Vec<String>,
    pub page_count: u32,
    pub page_limit: u32,
}

/// What heads a bank entry on the page; the editor sends them back whole (`set-details`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EntryDetails {
    pub name: String,
    pub subtitle: String,
    pub place: String,
    /// As printed, e.g. `Aug 2022 – May 2026`.
    pub dates: String,
    /// Lines under the entry (an education entry's major or coursework).
    pub notes: Vec<NoteLine>,
}

/// A line under an entry: `label: text`, the label bold, or the text alone when the label is `""`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteLine {
    pub label: String,
    pub text: String,
}

/// One of an entry's facts. The editor sends the list back whole (`set-facts`): a line with an empty `id` is new and
/// gets one, the others keep theirs and where they came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FactLine {
    pub id: String,
    pub text: String,
    /// Skills it shows ("Kafka", from the review's "Do you have Kafka experience?").
    pub skills: Vec<String>,
    pub kind: FactKind,
    /// When it was said, RFC 3339.
    pub at: String,
    /// The posting it was said for, and its company then.
    pub posting: Option<String>,
    pub company: Option<String>,
}

/// Where a fact came from: the review's "Do you have … experience?", the entry's editor, or a practiced answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum FactKind {
    Review,
    Edit,
    Practice,
    /// Answering an entry's Interview tab (Dig).
    Dig,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MasterRef {
    pub id: String,
    pub title: String,
}

/// A bullet as the editor shows it; sent back whole to put a removed one back (`restore-bullet`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BulletView {
    pub id: String,
    /// The bullet's text first (`variant` null), then each variant.
    pub wordings: Vec<WordingView>,
    /// Skills you say it demonstrates.
    pub skills: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WordingView {
    /// `None` for the bullet's text, else the variant's index.
    pub variant: Option<u32>,
    pub text: String,
    /// Ids of the masters that show this wording.
    pub masters: Vec<String>,
}

/// An edit of a bank entry: its details, or its bullets and their wordings. Every master keeps showing the words it
/// showed, except where the edit says otherwise (`show`, or editing the wording it shows); every master that shows the
/// entry prints its details.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum EntryEdit {
    /// The entry's details, whole.
    SetDetails {
        details: EntryDetails,
    },
    /// A new variant of a bullet.
    AddVariant {
        bullet: String,
        text: String,
    },
    /// New words for one wording (`variant` null: the bullet's text), in every master that shows it.
    SetWording {
        bullet: String,
        variant: Option<u32>,
        text: String,
    },
    RemoveVariant {
        bullet: String,
        variant: u32,
    },
    /// A variant becomes the bullet's text, and the text a variant.
    MakeMain {
        bullet: String,
        variant: u32,
    },
    /// Bullet `from` becomes variants of `into`, a bullet of the same entry.
    Fold {
        from: String,
        into: String,
    },
    /// Which wording `master` shows.
    Show {
        master: String,
        bullet: String,
        variant: Option<u32>,
    },
    /// The entry's facts, whole, in order.
    SetFacts {
        facts: Vec<FactLine>,
    },
    /// A new bullet at the entry's end, in no master yet.
    AddBullet {
        text: String,
    },
    /// The bullet, every wording, leaves the bank and every master that shows it.
    RemoveBullet {
        bullet: String,
    },
    /// A removed bullet put back as the editor showed it (Undo): at `at` among the entry's bullets, under its id, in
    /// the masters that showed it with the wording each showed.
    RestoreBullet {
        bullet: BulletView,
        at: u32,
    },
    /// The skills you say a bullet demonstrates, whole.
    SetSkills {
        bullet: String,
        skills: Vec<String>,
    },
}

/// A bank section's kind (`resume_core::bank::SectionKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SectionKindDto {
    Summary,
    Experience,
    Projects,
    Education,
    Skills,
    Certifications,
    Custom,
}

impl From<SectionKindDto> for resume_core::bank::SectionKind {
    fn from(k: SectionKindDto) -> Self {
        match k {
            SectionKindDto::Summary => Self::Summary,
            SectionKindDto::Experience => Self::Experience,
            SectionKindDto::Projects => Self::Projects,
            SectionKindDto::Education => Self::Education,
            SectionKindDto::Skills => Self::Skills,
            SectionKindDto::Certifications => Self::Certifications,
            SectionKindDto::Custom => Self::Custom,
        }
    }
}

/// One item of the bank's contact line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContactItem {
    pub text: String,
    pub url: String,
}

/// Whole-bank edits outside a single entry's editor (sections, skills lines, summary, contact).
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum BankEdit {
    AddSection {
        section_kind: SectionKindDto,
        title: String,
    },
    RenameSection {
        section: String,
        title: String,
    },
    RemoveSection {
        section: String,
    },
    RemoveEntry {
        entry: String,
    },
    AddSkills {
        group: Option<String>,
        section: Option<String>,
        label: Option<String>,
        items: Vec<String>,
    },
    RenameSkillGroup {
        group: String,
        label: String,
    },
    RemoveSkillGroup {
        group: String,
    },
    RemoveSkills {
        group: String,
        items: Vec<String>,
    },
    SetSummary {
        text: String,
    },
    UpsertContact {
        items: Vec<ContactItem>,
    },
    RemoveContact {
        query: String,
    },
}

/// A bullet selection on a master resume (`variant` null: the bullet's main text).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MasterBulletPick {
    pub id: String,
    pub variant: Option<u32>,
}

/// Direct edits to a master resume's selection and order (without tailoring to a job posting).
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum MasterEdit {
    Rename {
        title: String,
    },
    IncludeSection {
        section: String,
        after_section: Option<String>,
    },
    ExcludeSection {
        section: String,
    },
    SetSectionTitle {
        section: String,
        title: Option<String>,
    },
    IncludeEntry {
        entry: String,
        bullets: Option<Vec<MasterBulletPick>>,
        after_section: Option<String>,
        after_entry: Option<String>,
    },
    ExcludeEntry {
        entry: String,
    },
    SetEntryBullets {
        entry: String,
        bullets: Vec<MasterBulletPick>,
    },
    IncludeBullet {
        bullet: String,
        variant: Option<u32>,
    },
    ExcludeBullet {
        bullet: String,
    },
    SetSkills {
        group: String,
        add: Vec<String>,
        remove: Vec<String>,
        after_section: Option<String>,
    },
    ReorderSections {
        order: Vec<String>,
    },
    ReorderEntries {
        section: String,
        order: Vec<String>,
    },
    ReorderGroups {
        section: String,
        order: Vec<String>,
    },
}

/// A master resume rendered as SVG pages for live preview without a job posting.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MasterPreview {
    pub master_id: String,
    pub title: String,
    pub template: String,
    pub pages: Vec<String>,
    pub page_count: u32,
    pub page_limit: u32,
}

/// A master resume exported directly to PDF without a job posting.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MasterExported {
    /// Absolute path of the PDF.
    pub path: String,
    /// `software_engineering_doe_resume.pdf`.
    pub file_name: String,
    pub pages: u32,
    pub page_limit: u32,
    /// Whether the exported PDF's text layer read back cleanly.
    pub ats_readable: bool,
}

// ── Home chat ───────────────────────────────────────────────────────────────────────────────────────────────────

/// What kind of item a composer `@` mention or `"` quote points to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum HomeMentionKind {
    Master,
    Section,
    Entry,
    Bullet,
    Skill,
    Application,
    Story,
    Profile,
}

/// One `@` mention or `"` quote chip attached to a Home chat message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeMention {
    pub kind: HomeMentionKind,
    pub id: String,
    pub label: String,
}

/// One Home chat thread row for the sidebar list and `⌘K` search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeThreadRow {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub turn_count: u32,
    pub created_at: String,
    pub updated_at: String,
}

/// The app domain an action card modifies (for icon, badge, and grouping).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum HomeActionDomain {
    Bank,
    Master,
    Jobs,
    Stories,
    Profile,
    Navigation,
}

/// Lifecycle state of one proposed action card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum HomeActionState {
    Pending,
    Accepted,
    Rejected,
    Undone,
}

/// Visual polarity of a diff/preview line on an action card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum HomeDiffKind {
    Add,
    Remove,
    Context,
}

/// One preview line shown inside an `ActionCard`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeDiffLine {
    pub kind: HomeDiffKind,
    pub label: String,
    pub text: String,
}

/// Inline edits the user makes via `Tweak [T]` on a pending action card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeActionPatch {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub place: Option<String>,
    pub dates: Option<String>,
    pub url: Option<String>,
    pub text: Option<String>,
    pub items: Option<Vec<String>>,
    pub remove_items: Option<Vec<String>>,
    pub tags: Option<Vec<String>>,
}

/// One reviewable proposal card inside a Home chat turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeActionCard {
    pub id: String,
    /// 1-based display number within the turn (`1`, `2`, …).
    pub index: u32,
    pub domain: HomeActionDomain,
    /// e.g. `"Experience › Certifications (New section)"` or `"Resumes › Software Engineering"`.
    pub breadcrumb: String,
    /// Short title of the proposed action (e.g. `"Add AWS Certified Solutions Architect – Associate"`).
    pub title: String,
    pub why: String,
    pub state: HomeActionState,
    /// True when the card is a deletion/removal action (`−` emphasis).
    pub destructive: bool,
    /// Card IDs within this turn that must be accepted before this card.
    pub depends_on: Vec<String>,
    pub lines: Vec<HomeDiffLine>,
    /// Whether `Tweak [T]` is available on this card while pending.
    pub tweakable: bool,
    /// Current editable fields for inline `Tweak [T]` (empty/unused fields omitted).
    pub editable: Option<HomeActionPatch>,
    /// True when the card has a stored undo snapshot and can be undone.
    pub undoable: bool,
    /// Optional route to open (e.g. for `ui.navigate`, `job.add`, or after accepting).
    pub route: Option<String>,
    /// Optional status note after accepting (e.g. exported PDF filename).
    pub result_note: Option<String>,
    /// Optional ready-to-paste text for external profile/bio suggestions (`domain == "profile"`).
    pub copy_text: Option<String>,
}

/// A part of the user's request the agent or Rust validator skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeSkipped {
    pub what: String,
    pub why: String,
}

/// Live Typst Desk preview rendered when a turn touches a master resume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomePreviewSnapshot {
    pub master_id: String,
    pub title: String,
    pub template: String,
    pub pages: Vec<String>,
    pub page_count: u32,
    pub page_limit: u32,
    pub overflows: bool,
    /// True while showing unaccepted draft changes; false once showing the saved master.
    pub draft: bool,
}

/// One user ask + assistant reply turn in a Home chat thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeTurnView {
    pub id: String,
    pub seq: u32,
    pub ask: String,
    pub mentions: Vec<HomeMention>,
    pub agent: String,
    pub model: String,
    #[ts(type = "number")]
    pub latency_ms: u64,
    pub reply: String,
    pub cards: Vec<HomeActionCard>,
    pub skipped: Vec<HomeSkipped>,
    pub questions: Vec<String>,
    pub preview_master_id: Option<String>,
    pub created_at: String,
}

/// Full open Home thread: metadata, all turns oldest-first, and optional Desk preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeThreadView {
    pub thread: HomeThreadRow,
    pub turns: Vec<HomeTurnView>,
    pub preview: Option<HomePreviewSnapshot>,
}

/// Summary of one captured page stored inside a remembered clipped profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClippedPageSummaryDto {
    pub section_key: String,
    pub url: String,
    pub title: String,
    pub char_count: u32,
    pub truncations: Vec<String>,
    pub captured_at: String,
}

/// A remembered external profile (LinkedIn, GitHub, portfolio, etc.) clipped via the browser extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClippedProfileDto {
    pub id: String,
    pub platform: String,
    pub label: String,
    pub canonical_url: String,
    pub pages: Vec<ClippedPageSummaryDto>,
    pub captured_at: String,
    pub updated_at: String,
}

/// Emitted as `"profile-clip"` when the browser extension sends a profile or bio page to Home chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProfileClipEvent {
    pub profile: ClippedProfileDto,
    pub section_key: String,
    pub updated: bool,
}

// ── Jobs ────────────────────────────────────────────────────────────────────────────────────────────────────────

/// A posting in Applications (as "Not sent" until it has an application) and the sidebar's Recent.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct JobRow {
    /// The posting's id.
    pub id: String,
    /// From Extract once it ran; else the posting's own metadata; else `"Untitled posting"`.
    pub role: String,
    pub company: String,
    /// The company's logo key (`LogoRow.key`); empty without a company name.
    pub company_key: String,
    pub location: String,
    /// Yours once you've set one, else the one it was read from, else the one you gave; `None` for pasted text.
    pub url: Option<String>,
    /// `url` is the one you set (Remove takes it back to the one it was read from).
    pub your_url: bool,
    /// The link's words: `"acme.com"` for yours, `"read from acme.com"`, `"from Greenhouse"`, `"pasted"`.
    pub source: String,
    /// The latest review's projected score, else the best master's score now; `None` before Extract.
    pub score: Option<f64>,
    pub status: Option<AppStatus>,
    pub added_at: String,
    /// Yours once you've set or removed it, else the posting's (its source's fields, else its text).
    pub salary: Option<SalaryRange>,
}

/// A salary range: either end open ("up to"), in one currency, per year or per hour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SalaryRange {
    /// In cents (minor units); `None` for "up to".
    pub min_cents: Option<u32>,
    /// In cents; `None` for "from". Equal to `minCents` for one amount.
    pub max_cents: Option<u32>,
    /// ISO 4217: `USD`.
    pub currency: String,
    pub period: SalaryPeriod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SalaryPeriod {
    Year,
    Hour,
}

/// A posting with its requirements and every master scored against it: what opens before Suggest runs.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct JobView {
    pub job: JobRow,
    pub head: JobHead,
    /// Best first (`resume_core::rank`); the first is preselected.
    pub masters: Vec<MasterChoice>,
    /// Requirement skills in the posting's order (no have/add state yet).
    pub skills: Vec<SkillChip>,
    pub knockouts: Vec<String>,
}

/// The job header (DESIGN.md Review): badge, meta line, serif headline.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct JobHead {
    pub role: String,
    pub company: String,
    /// The company's logo key (`LogoRow.key`); empty without a company name.
    pub company_key: String,
    pub location: String,
    pub seniority: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MasterChoice {
    pub id: String,
    pub title: String,
    /// Its score now against this posting.
    pub score: f64,
}

/// One place a job is in, geocoded (OpenStreetMap's Nominatim), for the review's map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Place {
    /// Its own name: "Plano".
    pub name: String,
    /// Where it is: "Texas, United States" (state or nearest region, then country; either may be missing).
    pub region: String,
    pub lat: f64,
    pub lon: f64,
    /// [west, south, east, north], degrees.
    pub bbox: [f64; 4],
    /// Its boundary as GeoJSON geometry text (Polygon or MultiPolygon); None when Nominatim has only a point.
    pub boundary: Option<String>,
}

// ── Review ──────────────────────────────────────────────────────────────────────────────────────────────────────

/// The open review: everything the column and the desk draw. Every review command returns a fresh one.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReviewView {
    /// The analysis id: review commands name it, so a stale screen can't edit another review.
    pub id: String,
    pub job: JobRow,
    pub head: JobHead,
    pub verdict: Verdict,
    /// Suggest's one line.
    pub headline: String,
    /// The `--model` alias or name the suggestions were made with (`models` maps it to the id that served it).
    pub model: String,
    pub master: MasterChoice,
    pub masters: Vec<MasterChoice>,
    pub now: ScoreView,
    pub projected: ScoreView,
    pub ceiling: ScoreView,
    pub skills: Vec<SkillChip>,
    /// In the resume's section order, then `bank` ("From your bank") last; empty groups omitted.
    pub groups: Vec<ChangeGroup>,
    /// The master's lines no change touches, in page order ("Other lines"): Edit and Rewrite with a note make one
    /// your edit (`add_edit` with `CustomEdit::Line`/`Summary`, `rewrite_line`).
    pub lines: Vec<LineView>,
    /// Requirements the resume can't back, each with one honest fix.
    pub gaps: Vec<GapView>,
    pub knockouts: Vec<String>,
    /// The tailored resume, highlighted, one SVG document per page.
    pub pages: Vec<String>,
    pub page_count: u32,
    pub page_limit: u32,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Wall time of the last tailor step (fit, scores, points, SVG), ms.
    pub tailor_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Verdict {
    Apply,
    Tailor,
    Stretch,
    Skip,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScoreView {
    /// 0–100, one decimal.
    pub total: f64,
    pub components: Vec<ComponentView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ComponentView {
    /// `hard_tool`, `domain_soft`, `title`, `experience`, `education`, `format`.
    pub id: String,
    /// `Hard skills and tools`, `Domain and soft`, `Job title`, `Experience`, `Education`, `Format`.
    pub label: String,
    pub weight: f64,
    /// The posting specifies it; absent components don't count.
    pub present: bool,
    /// 0–1.
    pub value: f64,
    /// The gist in a few words: `2 of 3 · missing Docker`, `Partly: Software, Engineering`.
    pub brief: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ChipState {
    /// On the page as the master has it.
    Have,
    /// On the page because a change that is in adds it.
    Add,
    /// Not on the page.
    Missing,
    /// You said it isn't yours: removed from the page, never suggested again for this review.
    NotMine,
}

/// A requirement skill. Clicking toggles it (`toggle_skill`): `missing`/`not-mine` → on the page (a change adding it
/// to a skills line), `have`/`add` → `not-mine` (the adding change off, or a skill removal of yours).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SkillChip {
    pub term: String,
    /// 1 most important … 3. Priority-1 chips are weight 600 (`chip--p1`).
    pub priority: u8,
    pub required: bool,
    pub state: ChipState,
    /// Why a click can't remove it (`"Stated in a bullet: edit the bullet"`); `None` when it can toggle.
    pub locked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChangeGroup {
    /// A section id, or `bank`.
    pub id: String,
    /// `Work · Chamber of Commerce`-style label: the section title, sentence case; `From your bank`.
    pub label: String,
    /// Sum of the points of the changes that are in.
    pub points: f64,
    pub changes: Vec<ChangeView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ChangeState {
    In,
    Off,
    LeftOut,
    Forced,
}

/// One change row (DESIGN.md `.change`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChangeView {
    pub key: String,
    /// The op: `rewrite`, `use_variant`, `cut`, `add`, `skill_add`, `skill_remove`, `skill_rename`, `skill_move`,
    /// `note_add`, `swap`, `set`, `include`, `exclude`, `swap_entry`, `reorder`, `summary`.
    pub op: String,
    /// The id `instruct` takes in `scope` for this change's line: the bullet or note line for line edits
    /// (`rewrite`, `use_variant`, `set`, `swap`, `note_add`, `cut`), `summary` for the summary, the entry for `add`,
    /// the skills line for skill ops; `None` for entry-level ops (`include`, `exclude`, `swap_entry`, `reorder`).
    pub target: Option<String>,
    /// What the row reads: the line as it will read for line edits; a sentence otherwise
    /// (`Add CI/CD to Tools & Technologies`, `Include Campus IT Help Desk, Arizona State University, 2023–2024`).
    pub text: String,
    /// Terms inside `text` to mark as inserted (`.mark`).
    pub marks: Vec<String>,
    /// The line it replaces, for line edits (`Was “…”`).
    pub was: Option<String>,
    /// Meta under the row: `Rewrite · same 2 lines`, `Add skill · adds SQL` (terms the text doesn't show marked).
    pub meta: String,
    pub state: ChangeState,
    /// Left out: why (`"40%" isn't in your resume`, `Takes 3 lines, not 2`).
    pub reason: Option<String>,
    /// Kept although it runs long (yours and forced).
    pub warning: Option<String>,
    /// Marginal points (see `resume_tailor` docs); `None` when it can't be toggled alone.
    pub points: Option<f64>,
    /// You wrote it (`Your edit`): an own change, or a suggestion whose wording you changed.
    pub yours: bool,
    /// One of your own edits (`remove_edit` takes it off); `false` for a suggestion, reworded or not
    /// (`set_wording(null)` restores its wording).
    pub custom: bool,
    /// Its wording can be edited inline (line edits and summary); the field starts from `text`.
    pub editable: bool,
    /// Rewrite with a note applies (bullet and summary edits).
    pub rewritable: bool,
    /// Its line can be saved to the bank as a variant of its bullet (`save_variant`): a bullet edit that isn't left
    /// out and reads unlike every wording the bullet has.
    pub savable: bool,
    /// Suggest's reason, for the hover/selected detail.
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GapView {
    pub skill: String,
    pub fix: String,
}

/// Your decision on a change: `on`, `off`, or `null` for the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Decision {
    On,
    Off,
}

/// An edit of your own (`a` in the review).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum CustomEdit {
    /// A new bullet at the end of an entry.
    Bullet { entry: String, text: String },
    /// A skill added to a skills line.
    Skill { group: String, item: String },
    /// A skill removed from a skills line for this posting.
    RemoveSkill { group: String, item: String },
    /// A skill renamed on a skills line for this posting.
    RenameSkill {
        group: String,
        from: String,
        to: String,
    },
    /// A skill moved from one skills line to another for this posting.
    MoveSkill {
        from: String,
        to: String,
        item: String,
    },
    /// A bullet or note line in your own words.
    Line { line: String, text: String },
    /// A bullet or note line cut from the resume for this posting.
    Cut { bullet: String },
    /// An entry's subtitle updated for this posting.
    Subtitle { entry: String, text: String },
    /// Entries reordered within a section for this posting.
    Reorder { section: String, entries: Vec<String> },
    /// A bank entry (e.g. certification or project) included for this posting.
    Include { entry: String, bullets: Vec<String> },
    /// A shown entry replaced in place by an unshown bank entry for this posting.
    SwapEntry {
        out: String,
        entry: String,
        bullets: Vec<String>,
    },
    /// A shown entry hidden for this posting.
    Exclude { entry: String },
    /// A skills line hidden for this posting.
    ExcludeGroup { group: String },
    /// A section hidden for this posting.
    ExcludeSection { section: String },
    /// The summary line.
    Summary { text: String },
}

/// Where your own new edits can go: the open review's entries and skills lines, for the `a` picker. Existing lines
/// are edited in place (`ReviewView::lines`).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EditTargets {
    pub entries: Vec<Target>,
    pub groups: Vec<Target>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Target {
    pub id: String,
    /// What the picker shows: an entry's `Name · subtitle`, a skills line's label.
    pub label: String,
}

/// A line on the master that no change touches, as "Other lines" shows it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LineView {
    /// The bullet or note line (`entry#n`) it is, for `CustomEdit::Line`; `None` for the summary
    /// (`CustomEdit::Summary`).
    pub line: Option<String>,
    /// Where it sits: its entry's `Name · subtitle` (and a note line's label), or `Summary`.
    pub place: String,
    pub text: String,
    /// Rewrite with a note applies: bullets and the summary, not note lines.
    pub rewritable: bool,
}

/// What `rewrite` did: the review with the new wording in, and the grounding validator's findings on it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Rewritten {
    pub review: ReviewView,
    pub flags: Vec<String>,
}

/// One prior turn in the chat thread, passed to `instruct` for follow-up context.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InstructTurn {
    pub ask: String,
    pub reply: String,
    #[serde(default)]
    pub outcome: String,
}

/// What `instruct` did: the review with every proposal in it (pending in review mode, or applied straight to the page
/// in auto-apply mode), the model's reply, any displaced changes, and what it left undone.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Instructed {
    pub review: ReviewView,
    /// 1–2 sentences on what it did.
    pub reply: String,
    /// The model id that served this call, else the `--model` alias or name it asked for.
    pub model: String,
    pub proposals: Vec<Proposal>,
    /// Changes turned off to make room when auto-apply landed edits straight on the page.
    pub displaced: Vec<Displaced>,
    /// True when `auto_apply` turned the proposals on immediately.
    pub applied: bool,
    /// Parts of the instruction it couldn't do honestly, and edits that couldn't be placed.
    pub skipped: Vec<Skipped>,
}

/// One proposed edit, landed as your own edit turned off.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Proposal {
    /// The change's key (`accept`, `reject`).
    pub key: String,
    pub edit: CustomEdit,
    /// What it does for the instruction.
    pub why: String,
    /// The line as it read on the page before; `None` for a new bullet or skill.
    pub was: Option<String>,
    /// The grounding validator's findings.
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Skipped {
    pub what: String,
    pub why: String,
    /// The skill or tool the resume doesn't show that blocked this part, as it would be written ("Bash"); `None`
    /// when it was skipped for another reason.
    pub term: Option<String>,
}

/// What `accept` did: the review with the accepted changes on, and the changes turned off to make room.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Accepted {
    pub review: ReviewView,
    pub displaced: Vec<Displaced>,
}

/// A change turned off so an accepted one could take its line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Displaced {
    pub key: String,
    /// The accepted change that took the line.
    pub by: String,
}

/// One decision in a `settle`: `None` goes back to the change's default.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyDecision {
    pub key: String,
    pub decision: Option<Decision>,
}

// ── Export and applications ─────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Exported {
    /// Absolute path of the PDF.
    pub path: String,
    /// `acme_swe_doe_resume.pdf`.
    pub file_name: String,
    /// The score from the PDF's own text ("on file"); `None` when the text couldn't be read back.
    pub on_file: Option<f64>,
    pub application: ApplicationRow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum AppStatus {
    Saved,
    Applied,
    Interviewing,
    Offer,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApplicationRow {
    pub id: String,
    /// The posting, when the application came from one in the app (not from a row imported from `applications.csv`).
    pub job: Option<String>,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub company: String,
    /// The company's logo key (`LogoRow.key`); empty without a company name.
    pub company_key: String,
    pub role: String,
    pub now: Option<f64>,
    pub projected: Option<f64>,
    pub on_file: Option<f64>,
    pub resume: Option<String>,
    pub cover_letter: Option<String>,
    pub url: Option<String>,
    pub status: AppStatus,
    /// The soonest upcoming round that is scheduled and hasn't ended.
    pub next_round: Option<Round>,
    /// The latest round that has ended (not cancelled) with no debrief yet, within the last 14 days.
    pub debrief_due: Option<Round>,
    /// The latest of its status changes, its rounds' ends that have passed and its debriefs (RFC 3339): Up next's
    /// "No word in 7 days".
    pub last_activity: String,
}

// ── Interviews ──────────────────────────────────────────────────────────────────────────────────────────────────

/// One interview round of an application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Round {
    pub id: String,
    /// The application it belongs to.
    pub application: String,
    pub kind: RoundKind,
    /// When it starts, RFC 3339 with the offset it was given in; `None` while not scheduled.
    pub starts_at: Option<String>,
    /// How long, in minutes; `None` when not known.
    pub minutes: Option<u32>,
    /// Who you meet ("Priya Shah, Senior Engineer"); may be empty.
    pub with: String,
    /// A meeting link or an address; may be empty.
    pub place: String,
    pub notes: String,
    pub state: RoundState,
    /// When its debrief was saved (RFC 3339); `None` while it has none.
    pub debriefed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum RoundKind {
    RecruiterScreen,
    HiringManager,
    Technical,
    TakeHome,
    SystemDesign,
    Behavioral,
    Onsite,
    Final,
    Other,
}

/// A round's state: upcoming (scheduled or not; one whose end has passed is over, shown as such), or cancelled (when
/// the application moved to Offer or Rejected, or by you).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum RoundState {
    Upcoming,
    Cancelled,
}

/// A round as the form sends it, and what reading an invite fills in (each field it could read): `id` `None` for a
/// new round, or one removed that Undo brings back.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoundDraft {
    pub id: Option<String>,
    pub kind: Option<RoundKind>,
    pub starts_at: Option<String>,
    pub minutes: Option<u32>,
    pub with: String,
    pub place: String,
    pub notes: String,
}

/// An application's rounds after one was saved or removed, oldest scheduled first and the unscheduled after them, and
/// the application as it now stands.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoundsView {
    pub rounds: Vec<Round>,
    pub application: ApplicationRow,
    /// The status it had, when saving its first upcoming round moved it to Interviewing (Undo sets it back).
    pub moved_from: Option<AppStatus>,
}

/// After a status change: the applications as saved, and the upcoming rounds that moving to Offer or Rejected
/// cancelled (Undo restores them).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StatusSet {
    pub applications: Vec<ApplicationRow>,
    pub cancelled: Vec<String>,
}

/// What you say after a round: the questions they asked (from its prep, or yours), what you got stuck on, notes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Debrief {
    pub asked: Vec<Asked>,
    /// Short topics ("Kafka consumer groups"), in the order you added them.
    pub stuck_on: Vec<String>,
    pub notes: String,
}

/// A question they asked: one of the round's prep questions (`prep`, its `q…` id, with its text as prep wrote it), or
/// one you typed (`prep` `None`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Asked {
    pub text: String,
    pub prep: Option<String>,
}

/// A round's debrief as saved, and what reading it found (`None` until it's read, or when reading it failed).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DebriefView {
    pub round: String,
    pub debrief: Debrief,
    pub read: Option<DebriefRead>,
    /// When it was saved, RFC 3339.
    pub at: String,
}

/// One model call over a debrief: what to dig into, per entry, and what the next round's prep should know.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DebriefRead {
    pub digs: Vec<DebriefDig>,
    /// One sentence each ("Kubernetes came up twice"); prep for this application's later rounds reads them.
    pub prep_notes: Vec<String>,
    pub model: String,
}

/// Dig questions about one entry, from what you got stuck on: Dig on the entry opens with them
/// (`/bank/entries/<entry>?debrief=<round>`). Question ids are `b1`, `b2`…
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DebriefDig {
    pub entry: String,
    pub entry_name: String,
    /// What it digs into: one of the debrief's `stuck_on` topics exactly as saved ("Kafka consumer groups"); one dig a
    /// topic, so a topic no dig names is one no entry touched.
    pub topic: String,
    pub questions: Vec<DigQuestion>,
}

/// Settings → Notifications. All off until you turn Interviews on; turning it on checks Day before and Hour before.
/// The three can't be checked while Interviews is off (the UI's rule; saved as they are).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Notifications {
    pub interviews: bool,
    pub day_before: bool,
    pub hour_before: bool,
    /// An hour after a round ends, while it has no debrief.
    pub debrief: bool,
    /// When Interviews was first turned on (RFC 3339), and with what ("Initech’s first round"); Settings says so.
    pub turned_on: Option<String>,
    pub turned_on_with: Option<String>,
    /// The one-time offer under your first round was answered (Turn on) or dismissed; it never shows again.
    pub offered: bool,
}

/// Whether macOS lets gliide show banners: `unknown` before it's been asked (or where it can't be told, as in
/// `tauri dev`'s unbundled binary).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum NotificationPermission {
    Granted,
    Denied,
    Unknown,
}

/// Whether gliide can hear a spoken answer (spoken practice), by macOS's own speech recognition on this Mac.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SpeechStatus {
    pub state: SpeechState,
    /// Why it can't (`denied`, `unavailable`), as a sentence.
    pub reason: Option<String>,
    /// The System Settings pane that turns it on (`denied`), for Open Settings.
    pub pane: Option<PrivacyPane>,
}

/// System Settings → Privacy & Security: Microphone, or Speech Recognition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum PrivacyPane {
    Microphone,
    Speech,
}

/// `ask`: macOS hasn't asked yet (the first Speak does); `denied`: the microphone or speech recognition is turned off
/// for gliide in System Settings; `unavailable`: this Mac or this build can't (no on-device recognition for your
/// language, no microphone, `tauri dev`'s binary without the usage descriptions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SpeechState {
    Ready,
    Ask,
    Denied,
    Unavailable,
}

/// What's been heard so far while you speak (the `speech` event); `stopped` once recognition ended on its own (a long
/// silence, the time limit, an error), so the UI closes the microphone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Hearing {
    pub text: String,
    pub stopped: bool,
}

/// The answer heard once you stop: its words, and how long you spoke and how many words that was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Heard {
    pub text: String,
    pub spoken: Spoken,
}

/// An answer said out loud: how long you spoke (the microphone open, pauses included) and the words heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Spoken {
    pub ms: u32,
    pub words: u32,
}

/// The resume an application sent, for the Interview tab's desk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SentView {
    /// One SVG document per page.
    pub pages: Vec<String>,
    /// `sent`: the tailored resume as exported, rendered again; `pdf`: the exported PDF itself (applications exported
    /// before the app kept what it sent).
    pub from: SentFrom,
    /// The resume's lines (bullets, note lines, the summary) as sent, by id, so prep and practice can name them; empty
    /// for `pdf`.
    pub lines: Vec<SentLine>,
}

/// One line of the resume as sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SentLine {
    /// `acme.2`, `state-u#1`, `summary`.
    pub id: String,
    /// The entry it sits under ("Acme Widgets Co."); empty for the summary.
    pub entry: String,
    pub text: String,
}

/// One round's prep (one model call, kept until what it was written from changes): what the round will likely test,
/// the questions it will likely ask, the requirements the resume you sent doesn't show with an honest answer for
/// each, and questions to ask them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PrepView {
    pub round: String,
    /// One sentence.
    pub focus: String,
    pub questions: Vec<PrepQuestion>,
    pub gaps: Vec<PrepGap>,
    pub ask_them: Vec<String>,
    /// The model that wrote it, as the agent named it.
    pub model: String,
    /// When it was written, RFC 3339.
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PrepQuestion {
    /// `q1`, `q2`…: what practice names it by.
    pub id: String,
    pub group: QuestionGroup,
    pub text: String,
    /// Why it's likely, in a few words ("A number on the page invites a follow-up").
    pub why: String,
    /// The lines of the resume as sent it's about (`SentLine.id`), each one that exists.
    pub lines: Vec<String>,
    /// The story of yours that answers it, if one does (`StoryView.id`).
    pub story: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum QuestionGroup {
    /// About a line of the resume you sent.
    Resume,
    /// A skill the posting asks for.
    Skills,
    Behavioral,
    /// Start date, pay, location, authorization.
    Logistics,
}

/// A requirement the resume you sent doesn't show, and what you can truthfully say about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PrepGap {
    /// The posting's term.
    pub term: String,
    pub required: bool,
    /// Never claims the skill; draws only on the resume as sent and the bank's facts.
    pub answer: String,
    /// The lines it draws on (`SentLine.id`).
    pub lines: Vec<String>,
}

/// One practiced answer and what came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PracticeTurn {
    pub id: String,
    /// The round it was practiced for; `None` for a story told alone (Tell it).
    pub round: Option<String>,
    /// The story it told, when it told one (Tell it, or a prep question's story).
    pub story: Option<String>,
    /// The prep question's id.
    pub question: String,
    /// The question as asked.
    pub asked: String,
    pub answer: String,
    pub feedback: Feedback,
    /// Said out loud (spoken practice): how long and how many words; `None` when typed.
    pub spoken: Option<Spoken>,
    /// The live run it was read from (a readback row), `LiveSession.id`; `None` for practice.
    pub live: Option<String>,
    /// RFC 3339.
    pub at: String,
}

/// What a live turn asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum LiveTurnKind {
    /// The prep question, verbatim.
    Ask,
    /// A follow-up on your answer.
    Follow,
}

/// One turn of a live interview: what she asked and your answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveTurn {
    /// Its place in the session, from 0.
    pub seq: u32,
    /// The prep question's id.
    pub question: String,
    pub kind: LiveTurnKind,
    /// What she asked.
    pub asked: String,
    /// A follow-up's phrase of your previous answer to this question that it takes up, as that answer writes it;
    /// `None` when none matched, and for an ask.
    pub picked: Option<String>,
    /// `None` while unanswered (the current turn), or skipped.
    pub answer: Option<String>,
    /// Next question was pressed on it.
    pub skipped: bool,
    pub spoken: Option<Spoken>,
    /// When it was asked, RFC 3339.
    pub at: String,
}

/// A live interview of a round: the prep's questions in order, each with up to two follow-ups, then its readback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveSession {
    pub id: String,
    pub round: String,
    /// RFC 3339.
    pub started_at: String,
    /// RFC 3339; `None` while live.
    pub ended_at: Option<String>,
    /// The session's clock as the UI kept it (waits excluded), set at its end.
    pub active_ms: Option<u32>,
    /// The prep's question count when it started.
    pub questions: u32,
    /// In order; the last unanswered and not skipped is the current one.
    pub turns: Vec<LiveTurn>,
    /// The last turn is answered, the next not asked yet, the session not ended: the step after the answer is owed (it
    /// failed, or was stopped). `liveRetry` runs it.
    pub waiting: bool,
    /// The readback's rows read so far, in question order.
    pub read: Vec<PracticeTurn>,
}

/// A past live interview, as the prep lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveRun {
    pub id: String,
    /// RFC 3339.
    pub started_at: String,
    /// RFC 3339; `None` while live.
    pub ended_at: Option<String>,
    pub active_ms: Option<u32>,
    /// Questions asked.
    pub asked: u32,
    /// Follow-ups asked.
    pub follows: u32,
}

/// Your last answer taken back: the session with that turn unanswered again, and the answer to put back in the box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveTakenBack {
    pub session: LiveSession,
    pub answer: String,
}

/// What an answer did, never a grade: the lines it drew on, which parts of situation, task, action and result it has,
/// what it says differently from the resume you sent, what it says the bank doesn't have yet, a tighter telling
/// grounded in the answer and the bank, and the follow-up they'd likely ask.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Feedback {
    pub lines: Vec<String>,
    pub situation: StarPart,
    pub task: StarPart,
    pub action: StarPart,
    pub result: StarPart,
    /// One short sentence on the part that's thin or missing, if one is.
    pub star_note: Option<String>,
    pub mismatches: Vec<Mismatch>,
    pub new_claims: Vec<NewClaim>,
    pub tighter: Option<String>,
    pub follow_up: Option<String>,
    /// The answer as a story to keep (situation, task, action, result), drawn only from the answer and what it cites;
    /// `None` when it tells none.
    pub story: Option<StoryDraft>,
}

/// A small suggestion for the question you're answering, never the answer: a direction or a question that jogs your
/// memory, the resume lines it points to (`SentLine.id`), and what you could say for it, with `…` where only you know
/// the words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Nudge {
    pub text: String,
    pub lines: Vec<String>,
    pub example: Option<String>,
}

// ── Stories ─────────────────────────────────────────────────────────────────────────────────────────────────────

/// A story you tell in interviews: situation, task, action, result, in your words. Never printed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StoryView {
    pub id: String,
    pub title: String,
    /// The bank entry it happened in, and its name; `None` off the resume.
    pub entry: Option<String>,
    pub entry_name: Option<String>,
    pub situation: String,
    pub task: String,
    pub action: String,
    pub result: String,
    pub skills: Vec<String>,
    pub themes: Vec<StoryTheme>,
    /// The bullets and facts it draws on, as they read now (a removed one reads `gone`).
    pub links: Vec<StoryLink>,
    pub source: StorySource,
    /// Last changed, RFC 3339.
    pub updated_at: String,
    /// About how long it takes to tell, in seconds (its words at 150 a minute).
    pub seconds: u32,
    /// Where it was practiced or asked, newest first.
    pub used: Vec<StoryUse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StoryLink {
    /// A bullet (`acme.2`) or a fact (`acme~1`).
    pub id: String,
    pub fact: bool,
    /// Its words now; empty when it's gone from the bank.
    pub text: String,
    pub gone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StoryUse {
    /// "Globex · Technical", or "Told alone".
    pub label: String,
    /// RFC 3339.
    pub at: String,
}

/// A story as the editor, Dig or practice sends it: `id` `None` for a new one (or one Undo brings back by its id).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StoryDraft {
    pub id: Option<String>,
    pub title: String,
    pub entry: Option<String>,
    pub bullets: Vec<String>,
    pub facts: Vec<String>,
    pub situation: String,
    pub task: String,
    pub action: String,
    pub result: String,
    pub skills: Vec<String>,
    pub themes: Vec<StoryTheme>,
    /// Where it came from; `None` from the editor (typed by you).
    pub source: Option<StorySource>,
    /// The practice turn or Dig answer it was drawn from, which grounds its words.
    pub from: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum StoryTheme {
    Conflict,
    Failure,
    Leadership,
    Ambiguity,
    Deadline,
    Impact,
    Learning,
    Teamwork,
    Initiative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum StorySource {
    Dig,
    Practice,
    Edit,
}

/// Every story, newest first, and the themes no story covers yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StoriesView {
    pub stories: Vec<StoryView>,
    pub uncovered: Vec<StoryTheme>,
}

// ── Dig: gliide asks about an entry ─────────────────────────────────────────────────────────────────────────────

/// An entry's Interview tab opening: the agent's read of it and the questions it asks at once (one model call).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DigQuestions {
    pub entry: String,
    /// One or two sentences: what the entry shows and what it leaves out.
    pub read: String,
    pub questions: Vec<DigQuestion>,
    /// The model that wrote them.
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DigQuestion {
    /// `d1`, `d2`…
    pub id: String,
    /// The bullet it's about, or the entry's id for the entry as a whole.
    pub about: String,
    /// "Bullet 2", "The entry".
    pub about_label: String,
    pub text: String,
    /// Why it asks, in a few words ("A number would make this bullet land").
    pub why: String,
}

/// Your answer to one Dig question: `answer` `None` when you skipped it; `not_applicable` when it doesn't apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DigAnswer {
    pub question: DigQuestion,
    pub answer: Option<String>,
    pub not_applicable: bool,
}

/// What your answers became (one model call): facts kept at once (your words; each removable), additions proposed
/// for you to accept (never a rewrite of a bullet's text), questions where an answer was vague, and what it couldn't
/// use.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DigCapture {
    pub reply: String,
    /// The facts kept, as the entry now holds them.
    pub facts: Vec<FactLine>,
    pub ops: Vec<DigOp>,
    pub follow_ups: Vec<DigQuestion>,
    pub skipped: Vec<DigSkip>,
    /// The entry with the facts kept.
    pub entry: EntryView,
    pub model: String,
}

/// An addition Dig proposes, pending until you accept it (`key` names it in the thread).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[ts(export)]
pub enum DigOp {
    /// Accept: `edit_entry` `add-variant`.
    AddVariant { key: String, bullet: String, text: String, why: String },
    /// Accept: `edit_entry` `add-bullet`.
    AddBullet { key: String, text: String, why: String },
    /// Accept: `edit_entry` `set-skills` (the bullet's skills with these added).
    TagSkills { key: String, bullet: String, skills: Vec<String>, why: String },
    /// Accept: `save_story`. (Boxed: a story is many times the size of the other ops; the JSON is the same.)
    AddStory { key: String, story: Box<StoryDraft>, why: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DigSkip {
    pub what: String,
    pub why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum StarPart {
    Yes,
    Thin,
    No,
}

/// A name, number or title the answer says differently from the resume you sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Mismatch {
    /// What the answer said ("20 regressions").
    pub said: String,
    /// What the resume says ("14 regressions").
    pub resume: String,
    /// The line that says it (`SentLine.id`).
    pub line: String,
}

/// Something the answer claims that the bank doesn't hold: offered as a fact of `entry`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NewClaim {
    /// One claim, in your words as the answer put it.
    pub text: String,
    /// The bank entry it happened in, and its name.
    pub entry: String,
    pub entry_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SentFrom {
    Sent,
    Pdf,
}

// ── The export folder ───────────────────────────────────────────────────────────────────────────────────────────

/// The export folder's PDFs, newest first: what Resumes lists beside the masters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FolderView {
    /// Absolute path of the export folder.
    pub dir: String,
    /// Empty when the folder holds no PDF yet, or doesn't exist yet.
    pub files: Vec<FolderFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FolderFile {
    /// `acme_swe_doe_resume.pdf`: what `folder_pdf` takes.
    pub name: String,
    /// Absolute path.
    pub path: String,
    /// Last modified, RFC 3339.
    pub modified_at: String,
    pub kind: FileKind,
}

/// What a PDF in the export folder is, from its name: the app's exports end in `_resume` or `_cover_letter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum FileKind {
    /// The name says cover letter (`cover_letter`, `Cover Letter`, `coverletter`…).
    CoverLetter,
    /// Otherwise, the name says resume or CV.
    Resume,
    /// Neither.
    Other,
}

/// One of the export folder's PDFs, for the desk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FolderPdf {
    pub name: String,
    pub path: String,
    /// One SVG document per page.
    pub pages: Vec<String>,
}

// ── Company logos ───────────────────────────────────────────────────────────────────────────────────────────────

/// A company with a logo, yours or fetched: the UI shows it from `logo://localhost/<key>?v=<version>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogoRow {
    /// The company's name lowercased, each run of anything but letters and digits as one `_`: postings and
    /// applications with the same name share the logo.
    pub key: String,
    /// When the logo was set: a new logo gets a new URL, so no stale image shows.
    pub version: String,
}

/// Where a logo you set comes from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[ts(export)]
pub enum LogoSource {
    /// An image file: chosen, or dropped on the mark.
    File { path: String },
    /// The clipboard: a copied image file, else the copied picture.
    Clipboard,
}

// ── Cover letter ────────────────────────────────────────────────────────────────────────────────────────────────

/// The open review's cover letter: its parts and its page, rendered under the resume's letterhead.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CoverView {
    /// The review (analysis) the letter belongs to.
    pub review: String,
    /// `None` until it's written.
    pub letter: Option<Letter>,
    /// One SVG document per page; empty without a letter.
    pub pages: Vec<String>,
    pub page_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Letter {
    pub greeting: String,
    /// 3 or 4 as written; yours to edit.
    pub paragraphs: Vec<String>,
    pub closing: String,
    /// Words across the paragraphs (the prompt asks for 250–350).
    pub words: u32,
}

/// One part of the letter, for `set_cover_part`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[ts(export)]
pub enum CoverPart {
    Greeting,
    /// Paragraph `index`, from 0.
    Paragraph {
        index: u32,
    },
    Closing,
}

// ── Job feed ────────────────────────────────────────────────────────────────────────────────────────────────────

/// Where a feed job stands. A checked job is a fit when its best master's score now reaches the threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum FeedItemState {
    /// Pulled, waiting for its check.
    New,
    /// Left out by the local check (`reason` says why), or its posting couldn't be read.
    Skipped,
    /// Over the day's checks: checked after the next pull.
    Waiting,
    /// Its check is running.
    Checking,
    Fit,
    NotFit,
    Dismissed,
}

/// A job from one of the feed's sources: a feed row, or a search result.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedItem {
    /// The feed's id for the job.
    pub slug: String,
    /// The source that found it, as a person reads it (`freehire`, `LinkedIn`, `Watchlist`, `Fantastic.jobs`).
    pub origin: String,
    pub role: String,
    pub company: String,
    /// The company's logo key (`LogoRow.key`), as `JobRow.companyKey`.
    pub company_key: String,
    pub location: String,
    /// The employer's link (LinkedIn's job page for a LinkedIn job).
    pub url: String,
    pub state: FeedItemState,
    /// The best master's score now, once checked.
    pub score: Option<f64>,
    /// The best master's title, once checked.
    pub master: Option<String>,
    /// The posting's id once read: what `/jobs/{id}` opens.
    pub job: Option<String>,
    /// The employer's posting date (RFC 3339), when the source states one.
    pub posted_at: Option<String>,
    /// When its source first recorded it (RFC 3339).
    pub found_at: String,
    /// Its requirements' knockouts, once checked.
    pub knockouts: Vec<String>,
    /// Why it was skipped, or why its check failed.
    pub reason: Option<String>,
    pub salary: Option<SalaryRange>,
}

/// Event `feed`, and the feed's heading: the pull and the day's checks.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedStatus {
    /// Pulls run on their own (Settings → Feed).
    pub enabled: bool,
    /// LinkedIn is pulled and searched beside freehire (Settings → Feed).
    pub linkedin: bool,
    /// The sources are being read.
    pub pulling: bool,
    /// The slug of the job being checked.
    pub checking: Option<String>,
    /// The last pull that finished (RFC 3339).
    pub last_pull: Option<String>,
    /// When the next pull runs (RFC 3339); `None` with the feed off.
    pub next_pull: Option<String>,
    /// Checks since local midnight.
    pub checked_today: u32,
    pub daily_checks: u32,
    /// The fit threshold, in percent.
    pub threshold: f64,
    /// A source the feed is leaving alone for now, and until when (LinkedIn after it limited requests); not an error.
    pub paused: Option<String>,
    /// Why the last pull or check failed.
    pub error: Option<String>,
}

/// The feed: every row but skipped and dismissed ones. Fits first (best score first), then not fits, the one being
/// checked, waiting, new.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedView {
    pub items: Vec<FeedItem>,
    pub status: FeedStatus,
}

/// One page of a search: freehire's matches in its order, then LinkedIn's. Jobs the feed has show as stored, the
/// others as `new`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchResults {
    pub items: Vec<FeedItem>,
    /// Every match freehire has, plus LinkedIn's found so far (LinkedIn doesn't say how many it has).
    #[ts(type = "number")]
    pub total: u64,
    /// Where the next page starts; `None`: no more from either source.
    pub next: Option<SearchCursor>,
    /// A source that failed on this page, as a sentence (`LinkedIn: …`); the other's results still show.
    pub error: Option<String>,
}

/// Where a search's next page starts in each source.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchCursor {
    /// freehire's offset; `None`: freehire has no more.
    pub freehire: Option<u32>,
    /// LinkedIn's `start`; `None`: LinkedIn is off, failed or has no more.
    pub linkedin: Option<u32>,
    /// LinkedIn's found so far, for `total`.
    pub linkedin_found: u32,
    /// freehire's matches, for `total` once freehire has no more.
    #[ts(type = "number")]
    pub freehire_total: u64,
}

/// Settings → Feed: the settings, what Auto works out now, and the masters to choose from.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedSettingsView {
    pub settings: FeedSettingsDto,
    pub auto: FeedAuto,
    pub masters: Vec<MasterRef>,
    /// The watchlist's boards, in its order.
    pub boards: Vec<WatchBoard>,
    /// Where the launchd agent that pulls while gliide is closed stands (`settings.background` asks for it).
    pub background: BackgroundStatus,
}

/// The feed's launchd agent, as macOS's SMAppService reports it: `enabled` runs every few hours; `requiresApproval` is
/// registered but held back until you allow gliide in System Settings → General → Login Items; `notRegistered` is off;
/// `notFound` is a bundle without the agent's plist. `unbundled` is a build outside an `.app` (`tauri dev`) and
/// `unsupported` a macOS before 13: neither can have the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BackgroundStatus {
    Enabled,
    RequiresApproval,
    NotRegistered,
    NotFound,
    Unbundled,
    Unsupported,
}

/// A company board on the watchlist.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WatchBoard {
    /// The board's careers link, as stored.
    pub url: String,
    /// The ATS (`Greenhouse`, `Workday`).
    pub ats: String,
    /// The board's company slug or tenant (`wing`, `nvidia`).
    pub name: String,
}

/// The feed's settings. `None` on a filter is Auto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedSettingsDto {
    /// Pulls run on their own: at launch and every `everyHours`.
    pub enabled: bool,
    /// The master the feed looks for; `None`: every master.
    pub master: Option<String>,
    pub seniority: Option<Vec<String>>,
    pub employment: Option<Vec<String>>,
    pub category: Option<Vec<String>>,
    /// Lowercase ISO codes (`us`).
    pub countries: Option<Vec<String>>,
    pub needs_visa: bool,
    pub include_clearance: bool,
    /// Jobs freehire couldn't place.
    pub include_unknown_location: bool,
    pub daily_checks: u32,
    /// In percent.
    pub threshold: f64,
    pub every_hours: u32,
    /// Search LinkedIn on each pull.
    pub linkedin: bool,
    /// Company careers links polled on each pull (Greenhouse, Lever, Ashby, Workday, SmartRecruiters, Workable,
    /// Recruitee).
    pub watchlist: Vec<String>,
    /// Apify API token for Fantastic.jobs; `None` leaves it off.
    pub apify_token: Option<String>,
    /// Pulls go on while gliide is closed: macOS's launchd runs `gliide --pull-feed` every 3 hours (with `enabled`).
    pub background: bool,
}

/// What Auto works out from the bank and the chosen master (empty without a bank).
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FeedAuto {
    /// Years of experience, overlaps merged.
    pub years: f64,
    pub seniority: Vec<String>,
    pub employment: Vec<String>,
    pub category: Vec<String>,
    pub countries: Vec<String>,
}

// ── Events ──────────────────────────────────────────────────────────────────────────────────────────────────────

/// A model call running, in event `progress` (every call running, whenever one starts or ends) and `running`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Progress {
    /// The posting id the step runs for (what `cancel` takes).
    pub job: String,
    pub stage: Stage,
    /// When it started, ms since the Unix epoch.
    pub started_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Stage {
    Extracting,
    Suggesting,
    Rewriting,
    /// The cover letter, written whole.
    Writing,
    /// One paragraph of the cover letter, rewritten with a note.
    Revising,
    /// A resume file copied for import.
    Importing,
    /// A free-form instruction turned into proposed edits.
    Instructing,
    /// A pasted interview invite read into a round.
    Inviting,
    /// A round's prep written.
    Prepping,
    /// A practiced answer read.
    Practicing,
    /// Nudges for the question you're answering.
    Nudging,
    /// A live interview's next turn: a follow-up on your answer, or none.
    Interviewing,
    /// Dig's questions about an entry written, or your answers read.
    Digging,
    /// A round's debrief read: what to dig into, notes for the next prep.
    Debriefing,
}

/// What a model call was for, as Settings → Usage groups them (`usage.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum Feature {
    /// Extract, for a posting you opened.
    Requirements,
    /// Extract, for a posting the feed checks.
    FeedCheck,
    Suggestions,
    /// A line rewritten per your note.
    Rewrite,
    /// An ask in the review's chat (Instruct).
    Chat,
    /// An ask in the Home workspace agent chat.
    HomeChat,
    /// The whole letter, or a paragraph of it.
    CoverLetter,
    Import,
    Invite,
    Prep,
    /// A practiced answer read, for a round or a story told alone.
    Practice,
    Nudges,
    /// The live interviewer deciding a follow-up on your answer.
    Live,
    Dig,
    Debrief,
}

impl Feature {
    /// Every feature, in declaration order (Settings → Agents sums a role's latency over its features).
    pub const ALL: [Self; 15] = [
        Self::Requirements,
        Self::FeedCheck,
        Self::Suggestions,
        Self::Rewrite,
        Self::Chat,
        Self::HomeChat,
        Self::CoverLetter,
        Self::Import,
        Self::Invite,
        Self::Prep,
        Self::Practice,
        Self::Nudges,
        Self::Live,
        Self::Dig,
        Self::Debrief,
    ];

    /// The role whose route runs it. Feed checks read as opened postings do, so a job's score in the feed and in its
    /// review come from the same extraction.
    pub const fn role(self) -> Role {
        match self {
            Self::Requirements | Self::FeedCheck | Self::Import | Self::Invite => Role::Read,
            Self::Suggestions | Self::Rewrite | Self::Chat | Self::HomeChat => Role::Tailor,
            Self::CoverLetter => Role::Write,
            Self::Prep | Self::Practice | Self::Nudges | Self::Live | Self::Dig | Self::Debrief => {
                Role::Coach
            }
        }
    }
}

/// Settings → Usage: the model calls recorded, a row per day, feature, agent and model.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UsageView {
    /// The first day a call was recorded; `None` before any.
    pub since: Option<String>,
    /// Today, on this Mac's clock (`YYYY-MM-DD`).
    pub today: String,
    /// When the list prices the estimates use were read (`YYYY-MM-DD`).
    pub prices_as_of: String,
    /// Oldest day first.
    pub rows: Vec<UsageDay>,
}

/// One day's calls for one feature on one agent and model.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UsageDay {
    pub day: String,
    pub feature: Feature,
    /// The role whose route runs the feature (`Feature::role`): Settings → Agents counts each role's calls with it.
    pub role: Role,
    pub agent: Agent,
    /// The model id that served the calls, as the agent names it.
    pub model: String,
    #[ts(type = "number")]
    pub calls: u64,
    /// Input read fresh; the cache's writes and reads are apart from it.
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number")]
    pub cache_write_tokens: u64,
    #[ts(type = "number")]
    pub cache_read_tokens: u64,
    /// What the agent said `reported_calls` of them cost at API prices (Claude Code says).
    pub reported_cost: f64,
    #[ts(type = "number")]
    pub reported_calls: u64,
    /// What `estimated_calls` of them would cost at the model's list price (the agent said nothing).
    pub estimated_cost: f64,
    #[ts(type = "number")]
    pub estimated_calls: u64,
    /// Calls with neither: the agent said nothing and the model isn't on the price list.
    #[ts(type = "number")]
    pub unpriced_calls: u64,
    /// The priced cost split by token kind (input, output, cache write, cache read) at list prices, scaled to what
    /// the agent reported when it did; all zero when the model isn't on the price list.
    pub cost_by_kind: [f64; 4],
}

/// How fast a role's route answers on this Mac (Settings → Agents): the median wall time of the calls its agent and
/// model made for the role's features, repair turns included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RouteLatency {
    pub role: Role,
    pub agent: Agent,
    /// The model the role asks for, as Settings names it.
    pub model: String,
    /// The median, in milliseconds; `None` below five timed calls, too few to say.
    #[ts(type = "number | null")]
    pub p50_ms: Option<u64>,
    /// Timed calls (those recorded before latency was kept don't count).
    #[ts(type = "number")]
    pub calls: u64,
}

// ── Benchmark ───────────────────────────────────────────────────────────────────────────────────────────────────
//
// Settings → Benchmark (`benchmark.rs`). Seconds are f64, scores 0–100 f64 unrounded (the UI rounds), shares 0–1.
// `resume-bench` computes every score; nothing here or in the UI does.

/// The pane: each role's routes, ranked, and the run on this Mac.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchmarkView {
    /// Read, Tailor, Write, Coach, in that order.
    pub roles: Vec<BenchRole>,
    /// The day of the newest runs the shipped reference holds (`YYYY-MM-DD`).
    pub reference_date: String,
    /// The run going on this Mac, or the last one; `None` before any.
    pub run: Option<BenchRunStatus>,
    /// What you kept of every Tailoring route's suggestions at export, pooled; `None` before any decision.
    pub kept_average: Option<KeptShare>,
    /// The overview above the roles: one quality number per route, with what a suite costs and a posting takes.
    pub index: BenchIndex,
    /// Each scored role's quality per route at every snapshot: the reference's, then each day this Mac ran it.
    pub history: Vec<BenchHistory>,
}

/// The gliide Index: one quality number per route across the roles `resume-bench` scores (Reading, Tailoring and
/// Coaching, a third each), like Artificial Analysis's Intelligence Index. Each role's component is 0–100, 0 for an
/// empty answer: Reading and Coaching their quality, Tailoring its code checks rebased so an empty suggestion scores 0
/// (`3 × quality − 200`), each × the share of runs that came back valid (a failed run scores 0). A role a route hasn't
/// run is filled with the median of the routes that have (a stand-in until it runs, not an estimate).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchIndex {
    /// The roles it counts, in order: Read, Tailor, Coach.
    pub roles: Vec<Role>,
    /// One posting through those roles with each at its target (8 + 30 + 20 s).
    pub target_s: f64,
    /// The routes that ran every role, best first, then the rest, best first.
    pub routes: Vec<IndexRoute>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IndexRoute {
    pub agent: Agent,
    /// As Settings names it.
    pub model: String,
    /// 0–100: the mean of `parts`.
    pub index: f64,
    /// In [`BenchIndex::roles`]' order.
    pub parts: Vec<IndexPart>,
    /// Every role was measured: no part is a stand-in.
    pub complete: bool,
    /// One full suite (Reading and Tailoring 36 calls each, Coaching 12) at API prices: each role's cost a call × its
    /// calls. A role it hasn't run stands in as the median of the routes that have, scaled by how this route's prices
    /// compare with the medians on the roles it has. `None` when a role it ran has no price.
    pub cost_usd: Option<f64>,
    /// Some role's cost stands in.
    pub cost_estimated: bool,
    /// One posting through every role: the sum of each role's typical (p50) call, a role it hasn't run standing in as
    /// the cost does.
    pub seconds: Option<f64>,
    /// Some role's time stands in.
    pub seconds_estimated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IndexPart {
    pub role: Role,
    /// 0–100.
    pub value: f64,
    /// The median of the routes that ran this role, standing in for one this route hasn't.
    pub placeholder: bool,
}

/// A role's quality (`resume-bench`'s, 0–100; Tailoring's code checks) per route over time.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchHistory {
    pub role: Role,
    /// Oldest first: the reference, then each day this Mac ran the role.
    pub snapshots: Vec<BenchSnapshot>,
    /// Every route with a quality at some snapshot.
    pub routes: Vec<HistoryRoute>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchSnapshot {
    /// The reference's day (`YYYY-MM-DD`), or the newest run of this Mac's day (RFC 3339 UTC).
    pub at: String,
    pub source: BenchSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HistoryRoute {
    pub agent: Agent,
    pub model: String,
    /// One per snapshot, in order; `None` where the route didn't run.
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchRole {
    pub role: Role,
    /// The p50 at which speed starts to drop below 100.
    pub target_s: f64,
    /// Ranked, best first: every route the reference, this Mac's runs or your own calls know, and the current one.
    pub routes: Vec<BenchRoute>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchRoute {
    pub agent: Agent,
    /// The model as Settings names it (the alias asked for: `sonnet`, `gpt-6-luna`).
    pub model: String,
    /// From 1; equal composites share one; `None` without a composite.
    pub rank: Option<u32>,
    /// Where the quality came from: the source with more runs, this Mac on a tie; `None` for Writing (no quality) and
    /// when neither source has runs.
    pub quality_from: Option<BenchSource>,
    /// Where reliability and speed came from: this Mac when it has runs for this role and route, else the reference;
    /// `None` when neither has.
    pub timing_from: Option<BenchSource>,
    pub score: Option<BenchScore>,
    pub reference: Option<BenchResult>,
    pub this_mac: Option<BenchResult>,
    pub yours: Option<YourUse>,
    /// The role runs on this route now.
    pub current: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BenchSource {
    Reference,
    ThisMac,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchScore {
    /// 0.6 × quality + 0.2 × reliability + 0.2 × speed; `None` without a quality (Writing).
    pub composite: Option<f64>,
    /// Tailoring: the composite with the code checks alone, kept edits left out. Equal to `composite` for the other
    /// roles, and for Tailoring before any decision.
    pub composite_without_kept: Option<f64>,
    /// Tailoring: the code checks scaled by kept edits.
    pub quality: Option<f64>,
    /// Tailoring: the code checks before kept edits; `None` for the other roles.
    pub code_checks: Option<f64>,
    /// Tailoring: this route's kept share counted toward your average, over your average (1 at the average); the
    /// quality multiplier is 0.75 + 0.25 × it. `None` for the other roles and before any decision.
    pub kept_factor: Option<f64>,
    pub reliability: f64,
    pub speed: f64,
}

/// One source's runs of a route on a role, summed. `runs` = `valid` + `repaired` + `failed`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchResult {
    pub runs: u32,
    /// Valid on the first turn.
    pub valid: u32,
    /// Valid after the repair turn.
    pub repaired: u32,
    pub failed: u32,
    /// The postings the runs covered ("4 postings × 3").
    pub items: u32,
    /// Nearest-rank, every run's wall time, failed runs included.
    pub p50_s: Option<f64>,
    pub p90_s: Option<f64>,
    /// Mean per call, of the runs whose cost is known.
    pub cost_usd: Option<f64>,
    /// 0–100; Tailoring: the code checks before kept edits; `None` for Writing.
    pub quality: Option<f64>,
    pub parts: Vec<BenchPart>,
    /// When the newest run was: the reference's day (`YYYY-MM-DD`), this Mac's run's time (RFC 3339, UTC).
    pub at: String,
    /// Distinct failure messages (their first line), at most 3.
    pub errors: Vec<String>,
}

/// One part of a quality, as `resume-bench` names it. Read: `recall`, `precision`, `must_recall` (shares 0–1).
/// Tailoring: `grounded`, `fits`, `lift` (shares 0–1), `lift_pts` (mean projected − now, points), and the sums
/// `changes`, `flagged`, `left_fit`. Coaching: `grounded` (share 0–1) and the sums `kept_items`, `dropped_items`.
/// Writing: none.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchPart {
    pub id: String,
    pub value: f64,
}

/// Your own calls on a route for the role's features, and (Tailoring) what you kept of its suggestions.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct YourUse {
    /// Timed calls.
    pub calls: u32,
    /// Nearest-rank; `None` below 5 timed calls, too few to say.
    pub p50_s: Option<f64>,
    pub p90_s: Option<f64>,
    /// Tailoring: its suggestions you decided on at export.
    pub kept: Option<KeptShare>,
    /// Tailoring: its kept share pulled toward your average by 10 decisions' worth of it.
    pub kept_counted: Option<f64>,
}

/// Suggested changes kept (in or forced in) of those decided (in, off or forced in), over `postings` exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeptShare {
    pub kept: u32,
    pub decided: u32,
    pub postings: u32,
}

/// What a run covers: quick (4 postings once) or full (12; Read and Tailoring 3 times each), for these roles on these
/// routes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchPlan {
    pub quick: bool,
    pub roles: Vec<Role>,
    pub routes: Vec<BenchRouteId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchRouteId {
    pub agent: Agent,
    pub model: String,
}

/// What a plan would take.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchEstimate {
    pub calls: u32,
    /// Each route and role's calls × your p50 there (5 timed calls or more), else the reference's, else the role's
    /// target.
    pub seconds: f64,
    /// Calls per agent, in Claude, Codex, Antigravity order; agents with none left out.
    pub per_agent: Vec<(Agent, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BenchState {
    Running,
    /// Stopped by you, or by gliide quitting: `benchmark_resume` goes on from where it was.
    Stopped,
    Done,
    /// Something other than a call failed (the store); `error` says what.
    Failed,
}

/// The run on this Mac: in event `benchmark` after every call and on every change of state.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchRunStatus {
    pub state: BenchState,
    pub plan: BenchPlan,
    /// Runs of the plan recorded (resumed runs count those from before).
    pub done: u32,
    pub total: u32,
    /// When the plan was started (RFC 3339 UTC); resuming keeps it.
    pub started_at: String,
    /// Time spent running, stops left out.
    pub elapsed_s: f64,
    /// The call running now; `None` unless running.
    pub now: Option<BenchStep>,
    pub error: Option<String>,
}

/// The call a run is making.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BenchStep {
    pub role: Role,
    pub agent: Agent,
    pub model: String,
    /// The fixture posting's id.
    pub item: String,
    /// Its company ("Globex").
    pub company: String,
    /// The run number on this posting, from 1, of `runs`.
    pub n: u32,
    pub runs: u32,
    /// RFC 3339 UTC.
    pub started_at: String,
}

// ── GitHub private-repo sync ────────────────────────────────────────────────────────────────────────────────────

/// Classification of a candidate private repository inspected before restoring or linking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SyncRepoKind {
    Empty,
    GliideRepo,
    OtherFiles,
}

/// How a restore handles local records not present in the remote snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SyncRestoreMode {
    Replace,
    Upsert,
}

/// Categories the user can choose to bring onto this device in the Split Connect UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncImportSelection {
    pub experience: bool,
    pub applications: bool,
    pub preferences: bool,
}

/// One accessible private repository returned after GitHub sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncRepoOption {
    pub owner: String,
    pub name: String,
    pub default_branch: String,
    pub html_url: String,
    pub empty: bool,
}

/// Authenticated GitHub account and its accessible private repositories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncAccountView {
    pub login: String,
    pub name: Option<String>,
    pub repos: Vec<SyncRepoOption>,
}

/// Validated backup manifest shown in the right pane of Split Connect before restoring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncBackupManifest {
    pub has_bank: bool,
    pub owner_name: Option<String>,
    pub entries: u32,
    pub bullets: u32,
    pub master_titles: Vec<String>,
    pub stories: u32,
    pub applications: u32,
    pub rounds: u32,
    pub debriefs: u32,
    pub has_preferences: bool,
}

/// Live preview of a private repository for Split Connect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncRepoPreview {
    pub owner: String,
    pub name: String,
    pub branch: String,
    pub html_url: String,
    pub kind: SyncRepoKind,
    pub commit_sha: Option<String>,
    pub commit_message: Option<String>,
    pub commit_at: Option<String>,
    pub manifest: Option<SyncBackupManifest>,
    pub validation_error: Option<String>,
}

/// Live sync lifecycle state for the sidebar indicator and Settings → Sync (`docs/github-sync.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SyncLiveState {
    Disconnected,
    Idle,
    Syncing,
    Pending,
    Offline,
    Attention,
}

/// Current local GitHub sync status (token presence only; never returns the secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncStatusView {
    pub has_token: bool,
    pub login: Option<String>,
    pub device_flow_available: bool,
    pub keychain_label: String,
    pub repo_owner: Option<String>,
    pub repo_name: Option<String>,
    pub branch: Option<String>,
    pub html_url: Option<String>,
    pub last_synced_at: Option<String>,
    pub dirty: bool,
    pub state: SyncLiveState,
    pub pending_files: u32,
    pub conflicts: Vec<SyncConflictView>,
    pub error: Option<String>,
    /// Monotonic counter bumped whenever a pull or merge writes to SQLite so open screens refresh live.
    pub data_rev: u32,
}

/// One-time code returned when starting GitHub OAuth Device Flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncDeviceStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u32,
    pub interval: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SyncDevicePollState {
    Pending,
    Authorized,
}

/// Result of one Device Flow poll.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncDevicePoll {
    pub state: SyncDevicePollState,
    pub next_interval: u32,
    pub account: Option<SyncAccountView>,
}

/// Counts of records hydrated into SQLite by a restore or pull.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncImportReport {
    pub has_bank: bool,
    pub masters: u32,
    pub stories: u32,
    pub applications: u32,
    pub rounds: u32,
    pub debriefs: u32,
}

/// Result of restoring a private repository onto this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncRestoreResult {
    pub status: SyncStatusView,
    pub report: SyncImportReport,
    pub commit_sha: Option<String>,
    pub blobs_downloaded: u32,
    pub message: String,
}

/// Result of creating a backup repo or pushing local changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncActionResult {
    pub status: SyncStatusView,
    pub commit_sha: Option<String>,
    pub message: String,
}

/// Choice for resolving one sync conflict path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SyncConflictChoice {
    KeepLocal,
    KeepRemote,
    KeepBoth,
}

/// One conflicting file surfaced by `sync_now`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncConflictView {
    pub path: String,
    pub detail: String,
    pub can_keep_both: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum SyncNowOutcome {
    UpToDate,
    Pulled,
    Pushed,
    Merged,
    Conflicts,
}

/// Result of a full two-way `sync_now`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncNowResult {
    pub outcome: SyncNowOutcome,
    pub status: SyncStatusView,
    pub message: String,
    pub conflicts: Vec<SyncConflictView>,
    pub auto_merged: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::{Agent, Backdrop, Mode, Role, Routes, Settings};

    #[test]
    fn portable_restore_loads_device_defaults_and_keeps_custom_settings() {
        use resume_store::Store;
        use resume_sync::{ImportMode, export, import};

        let source = Store::open_in_memory().unwrap();
        source
            .put_setting(
                "settings",
                &serde_json::json!({
                    "theme": "dark", "exportDir": "/foreign", "onboarded": true
                }),
            )
            .unwrap();
        let snapshot = export(&source).unwrap();
        let target = Store::open_in_memory().unwrap();
        import(&target, &snapshot, ImportMode::Replace).unwrap();
        let read = || target.setting::<Settings>("settings").unwrap().unwrap();
        let mut restored = read();
        assert_eq!(restored.theme, super::Theme::Dark);
        assert_eq!(
            restored.export_dir,
            crate::state::default_settings().export_dir
        );
        assert!(!restored.onboarded);

        restored.export_dir = "/custom".into();
        restored.onboarded = true;
        target.put_setting("settings", &restored).unwrap();
        import(&target, &snapshot, ImportMode::Replace).unwrap();
        assert_eq!(read().export_dir, "/custom");
        assert!(read().onboarded);

        let sparse: Settings = serde_json::from_str(r#"{"checkUpdates":false}"#).unwrap();
        assert_eq!(sparse.theme, super::Theme::Light);
        assert!(!sparse.check_updates && !sparse.onboarded);
    }

    const SAVED_BEFORE: &str = r#"{"theme":"dark","defaultMode":"master-only","extractModel":"haiku",
        "suggestModel":"opus","exportDir":"/tmp","claudePath":"/opt/claude"}"#;

    #[test]
    fn settings_saved_before_backdrops_load_with_none() {
        let settings: Settings = serde_json::from_str(SAVED_BEFORE).unwrap();
        assert_eq!(settings.backdrop, Backdrop::None);
    }

    #[test]
    fn settings_saved_before_setup_existed_skip_it() {
        let settings: Settings = serde_json::from_str(SAVED_BEFORE).unwrap();
        assert!(settings.onboarded);
    }

    #[test]
    fn settings_saved_with_the_old_master_only_default_draw_on_the_bank() {
        let settings: Settings = serde_json::from_str(SAVED_BEFORE).unwrap();
        assert_eq!(settings.suggestions_from, Mode::BankAware);
        let chosen: Settings = serde_json::from_str(&SAVED_BEFORE.replace(
            r#""defaultMode":"master-only""#,
            r#""suggestionsFrom":"master-only""#,
        ))
        .unwrap();
        assert_eq!(chosen.suggestions_from, Mode::MasterOnly);
    }

    #[test]
    fn settings_saved_before_other_agents_keep_claudes_models_and_path() {
        let settings: Settings = serde_json::from_str(SAVED_BEFORE).unwrap();
        assert_eq!(settings.routes, Routes::all(Agent::Claude));
        let claude = &settings.agents.claude;
        assert_eq!(claude.path.as_deref(), Some("/opt/claude"));
        let models: Vec<&str> = Role::ALL.map(|r| claude.models.get(r)).into();
        assert_eq!(models, ["haiku", "opus", "opus", "opus"]);
        assert_eq!(settings.route(Role::Read).to_string(), "claude:haiku");
        let codex = &settings.agents.codex;
        assert_eq!(codex.path, None);
        assert_eq!(
            codex.models.read,
            resume_llm::AgentKind::Codex.default_model()
        );
    }

    #[test]
    fn agents_saved_before_switches_load_on() {
        let settings: Settings = serde_json::from_str(
            r#"{"theme":"light","exportDir":"/tmp","agent":"codex","agents":{
                "claude":{"path":null,"extractModel":"sonnet","suggestModel":"opus"},
                "codex":{"path":null,"extractModel":"gpt-5.5","suggestModel":"gpt-5.5"}}}"#,
        )
        .unwrap();
        let a = &settings.agents;
        assert!(a.claude.enabled && a.codex.enabled && a.antigravity.enabled);
    }

    #[test]
    fn settings_saved_with_one_agent_run_every_role_on_it_with_its_two_models() {
        let settings: Settings = serde_json::from_str(
            r#"{"theme":"light","exportDir":"/tmp","agent":"codex","agents":{
                "claude":{"enabled":true,"path":null,"extractModel":"sonnet","suggestModel":"opus"},
                "codex":{"enabled":true,"path":"/opt/codex","extractModel":"gpt-6-luna","suggestModel":"gpt-6"}}}"#,
        )
        .unwrap();
        assert_eq!(settings.routes, Routes::all(Agent::Codex));
        let routes: Vec<String> = Role::ALL.map(|r| settings.route(r).to_string()).into();
        assert_eq!(
            routes,
            ["codex:gpt-6-luna", "codex:gpt-6", "codex:gpt-6", "codex:gpt-6"]
        );
        assert_eq!(settings.agents_in_use().collect::<Vec<_>>(), [Agent::Codex]);
        // Claude Code keeps its own, for when a role moves back to it.
        assert_eq!(settings.agents.claude.models.read, "sonnet");
        assert_eq!(settings.agents.claude.models.coach, "opus");
    }

    #[test]
    fn a_route_to_an_agent_this_build_doesnt_know_runs_on_claude() {
        let settings: Settings = serde_json::from_str(
            r#"{"theme":"light","exportDir":"/tmp","routes":{"read":"codex","tailor":"telepathy",
                "write":"claude","coach":"antigravity"}}"#,
        )
        .unwrap();
        assert_eq!(settings.routes.read, Agent::Codex);
        assert_eq!(settings.routes.tailor, Agent::Claude);
        assert_eq!(
            settings.agents_in_use().collect::<Vec<_>>(),
            [Agent::Claude, Agent::Codex, Agent::Antigravity]
        );
    }

    #[test]
    fn settings_round_trip() {
        let mut settings: Settings = serde_json::from_str(SAVED_BEFORE).unwrap();
        settings.routes.set(Role::Write, Agent::Antigravity);
        settings.agents.antigravity.models.write = "gemini-test".to_owned();
        let again: Settings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(again, settings);
        assert_eq!(again.route(Role::Write).to_string(), "antigravity:gemini-test");
    }
}
