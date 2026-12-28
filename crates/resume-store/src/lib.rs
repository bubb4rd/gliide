//! The app's store: one SQLite file holding bank and master revisions, postings, Extract and Suggest output, drafts,
//! cover letters, applications and their interview rounds, preps, practice and debriefs, the notifications sent,
//! stories, Dig's questions and answers, company logos, the job feed, each model call's usage, what became of each
//! exported change, benchmark runs and settings (ARCHITECTURE.md §8).
//!
//! Revisions are immutable and keyed by content hash, so an analysis records exactly the bank and master it ran
//! against. Rows carry UUIDs and RFC 3339 `updated_at` so sync can be added without a migration. JSON columns hold
//! the serde JSON of the `resume-core` types.

mod csv;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use resume_core::change::{Draft, DraftEvent, Mode, Origin};
use resume_core::feed::FeedJob;
use resume_core::posting::text_hash;
use resume_core::salary::{self, Salary};
use resume_core::story::Story;
use resume_core::suggestions::Suggestions;
use resume_core::{Bank, Master, Posting, Requirements};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use csv::{applications_csv, parse_ats_fit_csv};

/// Schema migrations in order; `PRAGMA user_version` counts the ones applied.
const MIGRATIONS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("covers.sql"),
    include_str!("companies.sql"),
    include_str!("salary.sql"),
    include_str!("feed.sql"),
    include_str!("logos.sql"),
    include_str!("places.sql"),
    include_str!("interviews.sql"),
    include_str!("rounds.sql"),
    include_str!("practice.sql"),
    include_str!("stories.sql"),
    include_str!("debriefs.sql"),
    include_str!("links.sql"),
    include_str!("usage.sql"),
    include_str!("latency.sql"),
    include_str!("bench.sql"),
    include_str!("sent_template.sql"),
    include_str!("spoken.sql"),
    include_str!("live.sql"),
    include_str!("chats.sql"),
    include_str!("retired_network.sql"),
    include_str!("profiles.sql"),
];

/// How long after a round ends its debrief is due (Up next, the Applications list); later, it's left be.
pub const DEBRIEF_DAYS: u32 = 14;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("store: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("store JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("store folder: {0}")]
    Io(#[from] std::io::Error),
    #[error("no {what} `{id}` in the store")]
    NotFound { what: &'static str, id: String },
    #[error(
        "the data is from a newer gliide (schema version {found}; this app reads up to {known}): install the latest version"
    )]
    TooNew { found: i64, known: i64 },
}

/// A bank or master revision: the full lowercase hex SHA-256 of its JSON. Displays as its first 12 digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rev(pub String);

impl Rev {
    /// The revision of a document: the hash of its serde JSON (fields in the type's order, so equal documents hash
    /// equal).
    pub fn of<T: Serialize>(doc: &T) -> Result<Self, StoreError> {
        Ok(Self(text_hash(&serde_json::to_string(doc)?)))
    }
}

impl fmt::Display for Rev {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.get(..12).unwrap_or(&self.0))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PostingRow {
    pub id: String,
    pub posting: Posting,
    pub created_at: String,
    /// When it was last read; a re-read of the same text refreshes it.
    pub updated_at: String,
    /// The salary range you set: `None` when you haven't, `Some(None)` when you removed it.
    pub your_salary: Option<Option<Salary>>,
    /// The link you set: `None` when you haven't.
    pub your_url: Option<String>,
}

impl PostingRow {
    /// The posting's salary range: yours once you've set or removed it, else the source's, else the one its text
    /// states.
    pub fn salary(&self) -> Option<Salary> {
        match &self.your_salary {
            Some(yours) => yours.clone(),
            None => self
                .posting
                .salary
                .clone()
                .or_else(|| salary::find(&self.posting.text)),
        }
    }

    /// The posting's link: yours once you've set one, else the one it was read from, else the one you gave.
    pub fn link(&self) -> Option<&str> {
        self.your_url
            .as_deref()
            .or(self.posting.url.as_deref())
            .or(self.posting.source.as_deref())
    }
}

/// One model call's usage as recorded (see `usage.sql`).
#[derive(Debug, Clone, PartialEq)]
pub struct UsageRow {
    /// When it was recorded (RFC 3339 UTC); set by the store.
    pub at: String,
    /// The local day it ran on, `YYYY-MM-DD`.
    pub day: String,
    pub feature: String,
    pub agent: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_write_tokens: u64,
    pub cache_read_tokens: u64,
    /// What the agent said it cost at API prices; `None` when it didn't say.
    pub cost_usd: Option<f64>,
    /// Wall time from spawn to answer, its repair turn included; `None` for calls recorded before it was kept.
    pub latency_ms: Option<u64>,
}

/// How fast a set of calls answered: the median of the timed ones (`None` when there are none), and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Latency {
    pub p50_ms: Option<u64>,
    pub calls: u64,
}

/// A route's timed calls: how many, and their 50th and 90th percentile wall times, nearest-rank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteTimes {
    pub agent: String,
    pub model: String,
    pub calls: u64,
    pub p50_ms: u64,
    pub p90_ms: u64,
}

/// What became of a change at export, after the fit check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeFate {
    In,
    /// You turned it off.
    Off,
    /// You turned it on although the fit check would leave it out.
    Forced,
    /// Left out because the grounding validator flagged it.
    LeftOutValidator,
    /// Left out by the fit check, to keep the resume to its page limit.
    LeftOutFit,
}

impl ChangeFate {
    /// The name stored in `change_outcomes.outcome`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Off => "off",
            Self::Forced => "forced",
            Self::LeftOutValidator => "left_out_validator",
            Self::LeftOutFit => "left_out_fit",
        }
    }
}

/// One change of an exported resume and what became of it (see `bench.sql`).
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeOutcome {
    /// The analysis the change came from; cleared when the analysis goes.
    pub analysis_id: Option<String>,
    /// `Change::key`.
    pub key: String,
    /// The Suggest route that proposed it, as `usage.agent` and `analyses.model` name it.
    pub agent: String,
    pub model: String,
    /// The op's name (`rewrite`, `skill_add`…) as Suggest proposed it, before your wording.
    pub op: String,
    pub origin: Origin,
    pub outcome: ChangeFate,
    /// You decided it yourself (on or off), rather than taking the default.
    pub explicit: bool,
    /// You reworded it.
    pub edited: bool,
}

/// What you kept of a Suggest route's changes at export: `kept` in or forced, out of `decided` (in, off or forced),
/// over `postings` applications. Suggested changes only; the validator's and the fit check's left-outs aren't yours
/// to keep or drop, and your own edits aren't the route's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRow {
    pub agent: String,
    pub model: String,
    pub kept: u64,
    pub decided: u64,
    pub postings: u64,
}

/// One benchmark call's result, as stored. `role` and `outcome` are `resume-bench`'s serde names and `metrics` its
/// `RunMetrics` JSON, so the store needn't know the benchmark's types.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchRunRow {
    pub role: String,
    pub agent: String,
    pub model: String,
    /// The fixture posting it ran on.
    pub item: String,
    /// The run number for this role, route and item.
    pub n: u32,
    pub outcome: String,
    pub error: Option<String>,
    pub latency_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_write_tokens: u64,
    pub cache_read_tokens: u64,
    /// What the agent said it cost at API prices; `None` when it didn't say.
    pub cost_usd: Option<f64>,
    /// The model that served the call, when the agent said.
    pub served: Option<String>,
    pub metrics: Option<String>,
    /// When it was recorded (RFC 3339 UTC); set by the store.
    pub at: String,
}

/// A Suggest result to store as an analysis.
#[derive(Debug, Clone, Copy)]
pub struct NewAnalysis<'a> {
    pub posting_id: &'a str,
    pub bank_rev: &'a Rev,
    pub master_id: &'a str,
    pub master_rev: &'a Rev,
    pub mode: Mode,
    /// `resume_pipeline::suggest_key` of the Suggest input.
    pub key: &'a str,
    pub model: &'a str,
    /// The Suggest route's agent, as `usage.agent` names it.
    pub agent: &'a str,
    pub suggestions: &'a Suggestions,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisRow {
    pub id: String,
    pub posting_id: String,
    pub bank_rev: Rev,
    pub master_id: String,
    pub master_rev: Rev,
    pub mode: Mode,
    pub model: String,
    /// The Suggest route's agent, as `usage.agent` names it; `""` for analyses stored before it was kept.
    pub agent: String,
    pub suggestions: Suggestions,
    /// The projected score, for the posting's fit score; `None` until the review computed it.
    pub projected: Option<f64>,
    pub created_at: String,
    /// When the review was last opened.
    pub opened_at: String,
}

/// A draft as stored: its event log and the undo cursor. `events[..cursor]` are in effect; the rest are redo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DraftLog {
    pub events: Vec<DraftEvent>,
    pub cursor: usize,
}

impl DraftLog {
    /// The draft the events in effect make.
    pub fn draft(&self) -> Draft {
        Draft::replay(&self.events[..self.cursor.min(self.events.len())])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppStatus {
    Saved,
    Applied,
    Interviewing,
    Offer,
    Rejected,
}

impl AppStatus {
    /// The lowercase name, as stored and in `applications.csv`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Applied => "applied",
            Self::Interviewing => "interviewing",
            Self::Offer => "offer",
            Self::Rejected => "rejected",
        }
    }

    /// The status named `name` (lowercase, as [`AppStatus::as_str`] writes it).
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "saved" => Self::Saved,
            "applied" => Self::Applied,
            "interviewing" => Self::Interviewing,
            "offer" => Self::Offer,
            "rejected" => Self::Rejected,
            _ => return None,
        })
    }
}

/// A job applied to (or about to be). Scores are percentages: `now` the master as is, `projected` with the draft,
/// `on_file` read back from the exported PDF.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Application {
    pub id: String,
    /// `None` for rows imported from an existing `applications.csv`, or once the posting is deleted.
    pub posting_id: Option<String>,
    pub analysis_id: Option<String>,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub company: String,
    pub role: String,
    pub url: Option<String>,
    pub status: AppStatus,
    pub now: Option<f64>,
    pub projected: Option<f64>,
    pub on_file: Option<f64>,
    pub resume_path: Option<String>,
    pub cover_path: Option<String>,
    pub notes: String,
    pub updated_at: String,
}

/// An application's status from `at` (RFC 3339) on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusChange {
    pub status: AppStatus,
    pub at: String,
}

/// An application's interview round.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    pub id: String,
    pub application_id: String,
    /// The app's name for its kind (`technical`, `recruiter-screen`, …).
    pub kind: String,
    /// When it starts, RFC 3339 with the offset it was given in; `None` while not scheduled.
    pub starts_at: Option<String>,
    /// Its length; `None` when not known (an hour, where its end matters).
    pub minutes: Option<u32>,
    pub with: String,
    /// A meeting link or an address.
    pub place: String,
    pub notes: String,
    pub state: RoundState,
    /// When its debrief was saved; `None` while it has none. Set by the store (the one given is ignored).
    pub debriefed_at: Option<String>,
    /// Set by the store on every write (the one given is ignored).
    pub updated_at: String,
}

/// A round's state: upcoming (scheduled or not; one whose end has passed is over), or cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoundState {
    Upcoming,
    Cancelled,
}

impl RoundState {
    /// The lowercase name, as stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upcoming => "upcoming",
            Self::Cancelled => "cancelled",
        }
    }

    /// The state named `name` (as [`RoundState::as_str`] writes it).
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "upcoming" => Self::Upcoming,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }
}

/// A round's prep as written: its JSON, the model that wrote it, when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prep {
    /// What it was written from, hashed (the caller's).
    pub key: String,
    pub round_id: String,
    pub json: String,
    pub model: String,
    /// Set by the store when written (the one given is ignored).
    pub at: String,
}

/// A round's debrief as saved: its JSON, what reading it found (JSON, `None` until it's read), when it was saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebriefRow {
    pub round_id: String,
    /// The caller's JSON.
    pub debrief: String,
    /// The caller's JSON; cleared when the debrief changes.
    pub read: Option<String>,
    /// Set by the store when the debrief is saved changed (the one given is ignored).
    pub at: String,
}

/// A banner the app showed for a round, each at most once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Notified {
    /// The day before it starts.
    Day,
    /// An hour before it starts.
    Hour,
    /// An hour after it ended, with no debrief.
    Debrief,
}

impl Notified {
    /// The lowercase name, as stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Hour => "hour",
            Self::Debrief => "debrief",
        }
    }
}

/// One practiced answer and the feedback that came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PracticeRow {
    pub id: String,
    /// The round it was practiced for; `None` for a story told alone.
    pub round_id: Option<String>,
    /// The story it told, if any.
    pub story_id: Option<String>,
    /// The prep question's id (a story told alone: the story's).
    pub question: String,
    /// The question as asked.
    pub asked: String,
    pub answer: String,
    /// The feedback, JSON.
    pub feedback: String,
    /// Said out loud: how long and how many words; `None` when typed.
    pub spoken: Option<Spoken>,
    /// The live run it was read from (the readback); `None` for an answer practiced on its own.
    pub live_id: Option<String>,
    /// Set by the store when added (the one given is ignored).
    pub at: String,
}

/// A live interview of a round: the prep's questions asked in order, with follow-ups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveRunRow {
    pub id: String,
    pub round_id: String,
    pub started_at: String,
    /// `None` while live.
    pub ended_at: Option<String>,
    /// The session's clock as the app kept it (waits excluded), set at its end.
    pub active_ms: Option<u32>,
    /// The prep's question count when it started.
    pub questions: u32,
    /// Its ask turns (questions asked), counted by the store.
    pub asked: u32,
    /// Its follow-up turns, counted by the store.
    pub follows: u32,
}

/// What a live turn asked: a prep question verbatim, or a follow-up on the answer before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveKind {
    Ask,
    Follow,
}

impl LiveKind {
    /// The lowercase name, as stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Follow => "follow",
        }
    }

    /// The kind named `name` (as [`LiveKind::as_str`] writes it).
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "ask" => Self::Ask,
            "follow" => Self::Follow,
            _ => return None,
        })
    }
}

/// One turn of a live run: what was asked and your answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveTurnRow {
    /// Its place in the run, from 0. Set by the store when added (the one given is ignored).
    pub seq: u32,
    /// The prep question's id.
    pub question: String,
    pub kind: LiveKind,
    pub asked: String,
    /// A follow-up's phrase of the answer it took up.
    pub picked: Option<String>,
    /// `None` while unanswered, or skipped.
    pub answer: Option<String>,
    pub skipped: bool,
    pub spoken: Option<Spoken>,
    /// When it was asked. Set by the store when added (the one given is ignored).
    pub at: String,
}

/// An answer said out loud: how long you spoke, from the microphone opening to its closing (pauses included), and
/// how many words were heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spoken {
    pub ms: u32,
    pub words: u32,
}

/// An entry's Dig questions as written: keyed by what they were written from (the caller's hash).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dig {
    pub key: String,
    pub entry: String,
    pub json: String,
    pub model: String,
    /// Set by the store when written (the one given is ignored).
    pub at: String,
}

/// The answers one Dig capture read, kept so what it proposes stays grounded in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigAnswers {
    pub id: String,
    pub entry: String,
    /// The caller's JSON.
    pub json: String,
    /// Set by the store when added (the one given is ignored).
    pub at: String,
}

/// The resume an application sent: the tailored `Resume` as JSON, as exported, and the template it was exported in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub resume: String,
    pub template: String,
}

/// An analysis's cover letter: its parts as last written or edited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover {
    pub id: String,
    pub analysis_id: String,
    pub greeting: String,
    pub paragraphs: Vec<String>,
    pub closing: String,
    pub updated_at: String,
}

/// A company's key for logo lookup and sync: lowercase, runs of anything but letters and digits as one `_`, trimmed of
/// `_`, so `Northwind Traders, Inc.` and `northwind traders inc` share one logo.
pub fn company_key(company: &str) -> String {
    let mut out = String::with_capacity(company.len());
    for c in company.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_owned()
}

/// A company's logo as stored, by company key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    pub bytes: Vec<u8>,
    /// `image/png` or `image/svg+xml`.
    pub media_type: String,
    /// When it was set; every new image gets a new one.
    pub updated_at: String,
    pub source: LogoSource,
}

/// Where a stored logo came from: you, or a fetch (freehire's logo for the name, or the company's own site).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogoSource {
    Yours,
    Freehire,
    Site,
}

impl LogoSource {
    /// The lowercase name, as stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yours => "yours",
            Self::Freehire => "freehire",
            Self::Site => "site",
        }
    }
}

/// What a company's last logo fetch found; `Removed`: you removed the logo it fetched, so it isn't fetched again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogoFound {
    Freehire,
    Site,
    #[serde(rename = "none")]
    Nothing,
    Removed,
}

impl LogoFound {
    /// The lowercase name, as stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Freehire => "freehire",
            Self::Site => "site",
            Self::Nothing => "none",
            Self::Removed => "removed",
        }
    }
}

/// A company's last logo fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoLookup {
    pub found: LogoFound,
    /// RFC 3339.
    pub tried_at: String,
}

/// A geocoding query's last lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceLookup {
    /// The place found, as JSON; `None` when nothing was.
    pub json: Option<String>,
    /// RFC 3339.
    pub tried_at: String,
}

/// Where a feed job is: found and waiting for its check, left out by the local check or a failed read, over the day's
/// cap, checked, or dismissed by you.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeedState {
    New,
    Skipped,
    Waiting,
    Checked,
    Dismissed,
}

impl FeedState {
    /// The lowercase name, as stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Skipped => "skipped",
            Self::Waiting => "waiting",
            Self::Checked => "checked",
            Self::Dismissed => "dismissed",
        }
    }
}

/// A Home chat thread as stored (see `chats.sql`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatThreadRow {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub turn_count: u32,
    pub created_at: String,
    pub updated_at: String,
}

/// One turn in a Home chat thread as stored (see `chats.sql`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTurnRow {
    pub id: String,
    pub thread_id: String,
    pub seq: u32,
    pub ask: String,
    pub mentions_json: String,
    pub agent: String,
    pub model: String,
    pub latency_ms: u64,
    pub reply: String,
    pub actions_json: String,
    pub skipped_json: String,
    pub questions_json: String,
    pub preview_master_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// One captured page belonging to a clipped external profile (e.g. `"main"` or `"details/skills"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClippedPage {
    pub section_key: String,
    pub url: String,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub truncations: Vec<String>,
    pub captured_at: String,
}

/// An external profile (LinkedIn, GitHub, portfolio, social bio) clipped via the browser extension and remembered for
/// Home chat (`profiles.sql`). Sub-pages of the same profile merge under one `canonical_url`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClippedProfileRow {
    pub id: String,
    pub platform: String,
    pub label: String,
    pub canonical_url: String,
    pub pages: Vec<ClippedPage>,
    pub captured_at: String,
    pub updated_at: String,
}

/// A feed job as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct FeedRow {
    pub job: FeedJob,
    pub state: FeedState,
    /// The local check's order (higher first).
    pub overlap: f64,
    pub posting_id: Option<String>,
    /// Best master's score now, once checked.
    pub score: Option<f64>,
    pub master_id: Option<String>,
    pub checked_at: Option<String>,
    /// You opened its posting: from then on it's in Recent jobs and Applications.
    pub opened_at: Option<String>,
    /// Why it was skipped, or why its check failed.
    pub reason: Option<String>,
    pub created_at: String,
}

/// A job a pull or a search found, with the local check's verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct NewFeedJob {
    pub job: FeedJob,
    pub state: FeedState,
    pub overlap: f64,
    pub reason: Option<String>,
}

/// The store: one SQLite connection. Not `Sync`; share it behind a mutex.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens (or creates) the store at `path`, creating its folders, and migrates it to the current schema.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    /// An empty store in memory, for tests.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    /// Underlying SQLite connection, for workspace crates (such as `resume-sync`) that project or restore tables
    /// transactionally without duplicating schema setup.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Registers a SQLite update hook invoked with the modified table name on every `INSERT`, `UPDATE`, or `DELETE`
    /// committed through this connection. Used by automatic GitHub Sync to detect durable writes to synced tables.
    pub fn on_table_write(&self, mut f: impl FnMut(&str) + Send + 'static) {
        let _ = self
            .conn
            .update_hook(Some(move |_action, _db: &str, table: &str, _rowid| {
                f(table);
            }));
    }

    fn init(conn: Connection) -> Result<Self, StoreError> {
        conn.busy_timeout(Duration::from_secs(5))?;
        // In memory, journal_mode stays `memory`; the answer doesn't matter.
        conn.pragma_update_and_check(None, "journal_mode", "wal", |r| r.get::<_, String>(0))?;
        conn.pragma_update(None, "synchronous", "normal")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<(), StoreError> {
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        let known = MIGRATIONS.len() as i64;
        if version > known {
            return Err(StoreError::TooNew {
                found: version,
                known,
            });
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i as i64 + 1)?;
            tx.commit()?;
        }
        Ok(())
    }

    // Bank and masters.

    /// Stores `bank` as the current bank. An identical document returns its existing revision.
    pub fn put_bank(&self, bank: &Bank) -> Result<Rev, StoreError> {
        let rev = Rev::of(bank)?;
        let tx = self.conn.unchecked_transaction()?;
        let current: Option<String> = tx
            .query_row("SELECT hash FROM bank_revs WHERE current = 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        if current.as_deref() != Some(&rev.0) {
            let now = now();
            tx.execute("UPDATE bank_revs SET current = 0 WHERE current = 1", [])?;
            tx.execute(
                "INSERT INTO bank_revs (id, hash, json, current, created_at, updated_at) VALUES (?1, ?2, ?3, 1, ?4, ?4)
                 ON CONFLICT (hash) DO UPDATE SET current = 1, updated_at = excluded.updated_at",
                params![new_id(), rev.0, serde_json::to_string(bank)?, now],
            )?;
        }
        tx.commit()?;
        Ok(rev)
    }

    /// The current bank.
    pub fn bank(&self) -> Result<Option<(Rev, Bank)>, StoreError> {
        let row: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT hash, json FROM bank_revs WHERE current = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(hash, json)| Ok((Rev(hash), from_json(&json)?)))
            .transpose()
    }

    /// The bank at revision `rev`, current or not.
    pub fn bank_at(&self, rev: &Rev) -> Result<Option<Bank>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM bank_revs WHERE hash = ?1",
                [&rev.0],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|j| from_json(&j)).transpose()
    }

    /// When the current bank became current (RFC 3339).
    pub fn bank_updated_at(&self) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT updated_at FROM bank_revs WHERE current = 1",
                [],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Stores `master` as the current revision of `master.id`. An identical document returns its existing revision.
    pub fn put_master(&self, master: &Master) -> Result<Rev, StoreError> {
        let rev = Rev::of(master)?;
        let now = now();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO masters (id, title, rev, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT (id) DO UPDATE SET title = excluded.title, rev = excluded.rev, updated_at = excluded.updated_at
             WHERE masters.rev <> excluded.rev",
            params![master.id, master.title, rev.0, now],
        )?;
        tx.execute(
            "INSERT INTO master_revs (id, master_id, hash, json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT (master_id, hash) DO NOTHING",
            params![new_id(), master.id, rev.0, serde_json::to_string(master)?, now],
        )?;
        tx.commit()?;
        Ok(rev)
    }

    /// The current revision of every master, by title.
    pub fn masters(&self) -> Result<Vec<(Rev, Master)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT m.rev, r.json FROM masters m JOIN master_revs r ON r.master_id = m.id AND r.hash = m.rev
             ORDER BY m.title, m.id",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(hash, json)| Ok((Rev(hash), from_json(&json)?)))
            .collect()
    }

    /// The current revision of master `id`.
    pub fn master(&self, id: &str) -> Result<Option<(Rev, Master)>, StoreError> {
        let row: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT m.rev, r.json FROM masters m JOIN master_revs r ON r.master_id = m.id AND r.hash = m.rev
                 WHERE m.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(hash, json)| Ok((Rev(hash), from_json(&json)?)))
            .transpose()
    }

    /// Master `id` at revision `rev`, current or not.
    pub fn master_at(&self, id: &str, rev: &Rev) -> Result<Option<Master>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM master_revs WHERE master_id = ?1 AND hash = ?2",
                params![id, rev.0],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|j| from_json(&j)).transpose()
    }

    /// Removes master `id` and its revisions when no analysis references it (used to undo a freshly created master).
    pub fn delete_master(&self, id: &str) -> Result<bool, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM master_revs WHERE master_id = ?1", [id])?;
        let n = tx.execute("DELETE FROM masters WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(n > 0)
    }

    /// When master `id`'s current revision became current (RFC 3339).
    pub fn master_updated_at(&self, id: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT updated_at FROM masters WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    // Postings.

    /// Stores `posting` and returns its id. The same text (by `posting.hash`) is the same posting: a re-read keeps
    /// its id and refreshes its metadata and `updated_at`.
    pub fn put_posting(&self, posting: &Posting) -> Result<String, StoreError> {
        Ok(self.conn.query_row(
            "INSERT INTO postings (id, hash, json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT (hash) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at
             RETURNING id",
            params![new_id(), posting.hash, serde_json::to_string(posting)?, now()],
            |r| r.get(0),
        )?)
    }

    pub fn posting(&self, id: &str) -> Result<Option<PostingRow>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, json, created_at, updated_at, salary, url FROM postings WHERE id = ?1",
                [id],
                RawPosting::from_row,
            )
            .optional()?;
        row.map(RawPosting::parse).transpose()
    }

    pub fn posting_by_hash(&self, hash: &str) -> Result<Option<PostingRow>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, json, created_at, updated_at, salary, url FROM postings WHERE hash = ?1",
                [hash],
                RawPosting::from_row,
            )
            .optional()?;
        row.map(RawPosting::parse).transpose()
    }

    /// Every posting, most recently read first.
    pub fn postings(&self) -> Result<Vec<PostingRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, json, created_at, updated_at, salary, url FROM postings ORDER BY updated_at DESC, rowid DESC",
        )?;
        let rows = stmt
            .query_map([], RawPosting::from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(RawPosting::parse).collect()
    }

    /// Sets the posting's salary range as yours (`None`: removed). Its place in the lists stays: `updated_at` is
    /// when it was read.
    pub fn set_posting_salary(&self, id: &str, salary: Option<&Salary>) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE postings SET salary = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(&salary)?],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                what: "posting",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Sets the posting's link as yours (`None`: back to the one it was read from). Its place in the lists stays.
    pub fn set_posting_url(&self, id: &str, url: Option<&str>) -> Result<(), StoreError> {
        let changed = self
            .conn
            .execute("UPDATE postings SET url = ?2 WHERE id = ?1", params![id, url])?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                what: "posting",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Deletes a posting with its requirements, analyses and drafts. Its application stays, without the links.
    pub fn delete_posting(&self, id: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM postings WHERE id = ?1", [id])?;
        Ok(())
    }

    // Requirements.

    /// Extract output by `resume_pipeline::extract_key` and model.
    pub fn requirements(&self, key: &str, model: &str) -> Result<Option<Requirements>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM requirements WHERE key = ?1 AND model = ?2",
                [key, model],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|j| from_json(&j)).transpose()
    }

    /// Stores Extract output; replaces any under the same key and model.
    pub fn put_requirements(
        &self,
        posting_id: &str,
        key: &str,
        model: &str,
        req: &Requirements,
        latency_ms: u64,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO requirements (id, posting_id, key, model, json, latency_ms, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT (key, model) DO UPDATE SET posting_id = excluded.posting_id, json = excluded.json,
                 latency_ms = excluded.latency_ms, updated_at = excluded.updated_at",
            params![
                new_id(),
                posting_id,
                key,
                model,
                serde_json::to_string(req)?,
                to_i64(latency_ms),
                now()
            ],
        )?;
        Ok(())
    }

    /// The newest Extract output stored under `resume_pipeline::extract_key`, regardless of which model produced it.
    /// Lets another device or route reuse an already-extracted posting (and keep `suggest_key` stable) instead of
    /// paying for another Extract call.
    pub fn requirements_for_key(&self, key: &str) -> Result<Option<Requirements>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM requirements WHERE key = ?1 ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|j| from_json(&j)).transpose()
    }

    /// The posting's most recently stored requirements, whatever their key and model.
    pub fn latest_requirements(
        &self,
        posting_id: &str,
    ) -> Result<Option<Requirements>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT json FROM requirements WHERE posting_id = ?1 ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                [posting_id],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|j| from_json(&j)).transpose()
    }

    // Analyses.

    /// The newest analysis stored under `resume_pipeline::suggest_key` and model.
    pub fn analysis(&self, key: &str, model: &str) -> Result<Option<AnalysisRow>, StoreError> {
        self.analysis_where(
            "key = ?1 AND model = ?2 ORDER BY created_at DESC, rowid DESC",
            &[key, model],
        )
    }

    /// The newest analysis stored under `resume_pipeline::suggest_key`, regardless of which model produced it.
    pub fn analysis_for_key(&self, key: &str) -> Result<Option<AnalysisRow>, StoreError> {
        self.analysis_where("key = ?1 ORDER BY created_at DESC, rowid DESC", &[key])
    }

    /// The newest analysis stored for this exact posting, bank revision, master revision, and mode, regardless of
    /// `suggest_key` or model. Covers synced analyses whose requirements were re-extracted on another device.
    pub fn analysis_for_revs(
        &self,
        posting_id: &str,
        bank_rev: &Rev,
        master_id: &str,
        master_rev: &Rev,
        mode: Mode,
    ) -> Result<Option<AnalysisRow>, StoreError> {
        self.analysis_where(
            "posting_id = ?1 AND bank_rev = ?2 AND master_id = ?3 AND master_rev = ?4 AND mode = ?5
             ORDER BY opened_at DESC, created_at DESC, rowid DESC",
            &[
                posting_id,
                &bank_rev.0,
                master_id,
                &master_rev.0,
                mode_name(mode),
            ],
        )
    }

    /// Stores Suggest output as a new analysis, opened now, with an empty draft. Another analysis under the same key
    /// and model may exist (a fresh re-run); [`Store::analysis`] returns the newest.
    pub fn put_analysis(&self, new: &NewAnalysis) -> Result<AnalysisRow, StoreError> {
        let row = AnalysisRow {
            id: new_id(),
            posting_id: new.posting_id.to_owned(),
            bank_rev: new.bank_rev.clone(),
            master_id: new.master_id.to_owned(),
            master_rev: new.master_rev.clone(),
            mode: new.mode,
            model: new.model.to_owned(),
            agent: new.agent.to_owned(),
            suggestions: new.suggestions.clone(),
            projected: None,
            created_at: now(),
            opened_at: String::new(),
        };
        self.conn.execute(
            "INSERT INTO analyses (id, posting_id, bank_rev, master_id, master_rev, mode, key, model, agent,
                 suggestions, latency_ms, created_at, opened_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, ?12)",
            params![
                row.id,
                row.posting_id,
                row.bank_rev.0,
                row.master_id,
                row.master_rev.0,
                mode_name(row.mode),
                new.key,
                row.model,
                row.agent,
                serde_json::to_string(new.suggestions)?,
                to_i64(new.latency_ms),
                row.created_at,
            ],
        )?;
        Ok(AnalysisRow {
            opened_at: row.created_at.clone(),
            ..row
        })
    }

    pub fn analysis_by_id(&self, id: &str) -> Result<Option<AnalysisRow>, StoreError> {
        self.analysis_where("id = ?1", &[id])
    }

    /// The posting's most recently opened analysis.
    pub fn latest_analysis(&self, posting_id: &str) -> Result<Option<AnalysisRow>, StoreError> {
        self.analysis_where(
            "posting_id = ?1 ORDER BY opened_at DESC, rowid DESC",
            &[posting_id],
        )
    }

    /// Every analysis of the posting, most recently opened first.
    pub fn analyses(&self, posting_id: &str) -> Result<Vec<AnalysisRow>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {ANALYSIS_COLUMNS} FROM analyses WHERE posting_id = ?1 ORDER BY opened_at DESC, rowid DESC"
        ))?;
        let rows = stmt
            .query_map([posting_id], RawAnalysis::from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(RawAnalysis::parse).collect()
    }

    /// Marks the analysis opened now, so [`Store::latest_analysis`] returns it.
    pub fn touch_analysis(&self, id: &str) -> Result<(), StoreError> {
        let now = now();
        self.update_analysis(
            id,
            "UPDATE analyses SET opened_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )
    }

    /// Records the analysis's projected score, for the posting's fit score.
    pub fn set_projected(&self, id: &str, projected: f64) -> Result<(), StoreError> {
        self.update_analysis(
            id,
            "UPDATE analyses SET projected = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, projected, now()],
        )
    }

    /// Replaces the analysis's suggestions with `suggestions` as fitted to its master at `master_rev` (the master's
    /// template changed since they were measured).
    pub fn refit_analysis(
        &self,
        id: &str,
        master_rev: &Rev,
        suggestions: &Suggestions,
    ) -> Result<(), StoreError> {
        self.update_analysis(
            id,
            "UPDATE analyses SET master_rev = ?2, suggestions = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, master_rev.0, serde_json::to_string(suggestions)?, now()],
        )
    }

    fn update_analysis(
        &self,
        id: &str,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<(), StoreError> {
        if self.conn.execute(sql, params)? == 0 {
            return Err(not_found("analysis", id));
        }
        Ok(())
    }

    fn analysis_where(
        &self,
        clause: &str,
        args: &[&str],
    ) -> Result<Option<AnalysisRow>, StoreError> {
        let row = self
            .conn
            .query_row(
                &format!("SELECT {ANALYSIS_COLUMNS} FROM analyses WHERE {clause} LIMIT 1"),
                rusqlite::params_from_iter(args),
                RawAnalysis::from_row,
            )
            .optional()?;
        row.map(RawAnalysis::parse).transpose()
    }

    // Drafts.

    /// The analysis's draft log: empty with cursor 0 until something is pushed.
    pub fn draft(&self, analysis_id: &str) -> Result<DraftLog, StoreError> {
        read_draft(&self.conn, analysis_id)
    }

    /// Appends `event` at the cursor: events at or past it (the redo tail) are dropped first.
    pub fn push_draft_event(
        &self,
        analysis_id: &str,
        event: &DraftEvent,
    ) -> Result<DraftLog, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let cursor = draft_cursor(&tx, analysis_id)?;
        let now = now();
        tx.execute(
            "DELETE FROM draft_events WHERE analysis_id = ?1 AND seq >= ?2",
            params![analysis_id, cursor],
        )?;
        tx.execute(
            "INSERT INTO draft_events (id, analysis_id, seq, json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![
                new_id(),
                analysis_id,
                cursor,
                serde_json::to_string(event)?,
                now
            ],
        )?;
        tx.execute(
            "UPDATE analyses SET cursor = ?2, updated_at = ?3 WHERE id = ?1",
            params![analysis_id, cursor + 1, now],
        )?;
        let log = read_draft(&tx, analysis_id)?;
        tx.commit()?;
        Ok(log)
    }

    /// Moves the cursor (undo/redo), clamped to the log's length.
    pub fn set_draft_cursor(
        &self,
        analysis_id: &str,
        cursor: usize,
    ) -> Result<DraftLog, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        draft_cursor(&tx, analysis_id)?;
        let len: i64 = tx.query_row(
            "SELECT count(*) FROM draft_events WHERE analysis_id = ?1",
            [analysis_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE analyses SET cursor = ?2, updated_at = ?3 WHERE id = ?1",
            params![analysis_id, to_i64(cursor as u64).min(len), now()],
        )?;
        let log = read_draft(&tx, analysis_id)?;
        tx.commit()?;
        Ok(log)
    }

    // Cover letters.

    /// The analysis's cover letter, `None` until one is written.
    pub fn cover(&self, analysis_id: &str) -> Result<Option<Cover>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, analysis_id, greeting, paragraphs, closing, updated_at FROM covers
                 WHERE analysis_id = ?1",
                [analysis_id],
                |r| {
                    Ok((
                        Cover {
                            id: r.get(0)?,
                            analysis_id: r.get(1)?,
                            greeting: r.get(2)?,
                            paragraphs: Vec::new(),
                            closing: r.get(4)?,
                            updated_at: r.get(5)?,
                        },
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(c, paragraphs)| {
            Ok(Cover {
                paragraphs: from_json(&paragraphs)?,
                ..c
            })
        })
        .transpose()
    }

    /// Sets the analysis's cover letter (written, rewritten or edited): one per analysis, keeping its id.
    pub fn put_cover(
        &self,
        analysis_id: &str,
        greeting: &str,
        paragraphs: &[String],
        closing: &str,
    ) -> Result<Cover, StoreError> {
        let now = now();
        self.conn.execute(
            "INSERT INTO covers (id, analysis_id, greeting, paragraphs, closing, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT (analysis_id) DO UPDATE SET greeting = excluded.greeting,
                 paragraphs = excluded.paragraphs, closing = excluded.closing, updated_at = excluded.updated_at",
            params![
                new_id(),
                analysis_id,
                greeting,
                serde_json::to_string(paragraphs)?,
                closing,
                now
            ],
        )?;
        self.cover(analysis_id)?
            .ok_or_else(|| not_found("cover", analysis_id))
    }

    // Company logos.

    /// Every company with a logo: its key and when the logo was set.
    pub fn logos(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, updated_at FROM companies ORDER BY key")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn logo(&self, key: &str) -> Result<Option<Logo>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT logo, logo_type, updated_at, source FROM companies WHERE key = ?1",
                [key],
                |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(bytes, media_type, updated_at, source)| {
            Ok(Logo {
                bytes,
                media_type,
                updated_at,
                source: serde_json::from_value(serde_json::Value::String(source))?,
            })
        })
        .transpose()
    }

    /// Sets the company's logo as yours, replacing any; returns when it was set.
    pub fn put_logo(&self, key: &str, bytes: &[u8], media_type: &str) -> Result<String, StoreError> {
        let now = now();
        self.conn.execute(
            "INSERT INTO companies (id, key, logo, logo_type, source, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'yours', ?5, ?5)
             ON CONFLICT (key) DO UPDATE SET logo = excluded.logo, logo_type = excluded.logo_type,
                 source = 'yours', updated_at = excluded.updated_at",
            params![new_id(), key, bytes, media_type, now],
        )?;
        Ok(now)
    }

    /// Stores a fetched logo (`source` freehire or site), replacing a fetched one but never yours; whether it was
    /// stored.
    pub fn put_fetched_logo(
        &self,
        key: &str,
        bytes: &[u8],
        media_type: &str,
        source: LogoSource,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "INSERT INTO companies (id, key, logo, logo_type, source, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT (key) DO UPDATE SET logo = excluded.logo, logo_type = excluded.logo_type,
                 source = excluded.source, updated_at = excluded.updated_at
             WHERE companies.source <> 'yours'",
            params![new_id(), key, bytes, media_type, source.as_str(), now()],
        )?;
        Ok(changed > 0)
    }

    /// Removes the company's logo; nothing when it has none.
    pub fn remove_logo(&self, key: &str) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM companies WHERE key = ?1", [key])?;
        Ok(())
    }

    /// The company's last logo fetch, if any.
    pub fn logo_lookup(&self, key: &str) -> Result<Option<LogoLookup>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT found, tried_at FROM logo_lookups WHERE key = ?1",
                [key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        row.map(|(found, tried_at)| {
            Ok(LogoLookup {
                found: serde_json::from_value(serde_json::Value::String(found))?,
                tried_at,
            })
        })
        .transpose()
    }

    /// Records a logo fetch for the company (now), replacing the last.
    pub fn put_logo_lookup(&self, key: &str, found: LogoFound) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO logo_lookups (key, found, tried_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (key) DO UPDATE SET found = excluded.found, tried_at = excluded.tried_at",
            params![key, found.as_str(), now()],
        )?;
        Ok(())
    }

    // Geocoded places.

    /// The geocoding query's last lookup, if any; `key` as [`put_place_lookup`](Self::put_place_lookup) stored it.
    pub fn place_lookup(&self, key: &str) -> Result<Option<PlaceLookup>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT json, tried_at FROM places WHERE key = ?1",
                [key],
                |r| {
                    Ok(PlaceLookup {
                        json: r.get(0)?,
                        tried_at: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Records a geocoding lookup (now): the place found as JSON, or `None`; replaces the last.
    pub fn put_place_lookup(&self, key: &str, json: Option<&str>) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO places (key, json, tried_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (key) DO UPDATE SET json = excluded.json, tried_at = excluded.tried_at",
            params![key, json, now()],
        )?;
        Ok(())
    }

    // Applications.

    /// Every application, newest first (by date, then the most recently added).
    pub fn applications(&self) -> Result<Vec<Application>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {APPLICATION_COLUMNS} FROM applications ORDER BY date DESC, rowid DESC"
        ))?;
        let rows = stmt
            .query_map([], RawApplication::from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(RawApplication::parse).collect()
    }

    pub fn application_for_posting(
        &self,
        posting_id: &str,
    ) -> Result<Option<Application>, StoreError> {
        self.application_where("posting_id = ?1", posting_id)
    }

    /// Inserts or updates the application by `a.id`; sets its `updated_at` (the one given is ignored) and logs its
    /// status when new or changed. A posting has at most one application.
    pub fn put_application(&self, a: &Application) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        insert_application(&tx, a)?;
        tx.commit()?;
        Ok(())
    }

    /// Stores applications listed newest first (as [`parse_ats_fit_csv`] returns them), so [`Store::applications`]
    /// lists same-day rows in the same order. Their statuses are logged as of the import.
    pub fn import_applications(&self, apps: &[Application]) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        for a in apps.iter().rev() {
            insert_application(&tx, a)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Sets every application in `ids` to `status`, in one transaction: an unknown id changes none of them. Logs the
    /// change for each whose status differed. Returns the applications as saved, in `ids`' order.
    pub fn set_application_status(
        &self,
        ids: &[&str],
        status: AppStatus,
    ) -> Result<Vec<Application>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let at = now();
        for id in ids {
            let was = stored_status(&tx, id)?.ok_or_else(|| not_found("application", id))?;
            tx.execute(
                "UPDATE applications SET status = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, status.as_str(), at],
            )?;
            if was != status.as_str() {
                log_status(&tx, id, status, &at)?;
            }
        }
        tx.commit()?;
        ids.iter()
            .map(|id| {
                self.application_where("id = ?1", id)?
                    .ok_or_else(|| not_found("application", id))
            })
            .collect()
    }

    /// The application's status changes, oldest first: the status it was first stored with, then each change.
    pub fn status_history(&self, application_id: &str) -> Result<Vec<StatusChange>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT status, at FROM status_changes WHERE application_id = ?1 ORDER BY at, rowid",
        )?;
        let rows = stmt
            .query_map([application_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(status, at)| {
                let status = serde_json::from_value(serde_json::Value::String(status))?;
                Ok(StatusChange { status, at })
            })
            .collect()
    }

    /// Stores the tailored resume JSON as exported for the application and the template it was exported in, replacing
    /// any earlier one.
    pub fn put_sent(
        &self,
        application_id: &str,
        resume_json: &str,
        template: &str,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE applications SET sent = ?2, sent_template = ?3 WHERE id = ?1",
            params![application_id, resume_json, template],
        )?;
        if changed == 0 {
            return Err(not_found("application", application_id));
        }
        Ok(())
    }

    /// The tailored resume as last exported for the application; `None` when it was never exported since schema
    /// version 8 (or was imported from `applications.csv`).
    pub fn sent(&self, application_id: &str) -> Result<Option<Sent>, StoreError> {
        let row: Option<(Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT sent, sent_template FROM applications WHERE id = ?1",
                [application_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        // Version 17 named the template of every resume sent before it, and `put_sent` always does.
        Ok(row.and_then(|(resume, template)| {
            Some(Sent {
                resume: resume?,
                template: template?,
            })
        }))
    }

    // Rounds.

    /// The application's rounds: scheduled ones by when they start, then the unscheduled by when they were added.
    pub fn rounds(&self, application_id: &str) -> Result<Vec<Round>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {ROUND_COLUMNS} FROM rounds WHERE application_id = ?1
             ORDER BY starts_at IS NULL, julianday(starts_at), created_at, rowid"
        ))?;
        let rows = stmt
            .query_map([application_id], RawRound::from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(RawRound::parse).collect()
    }

    pub fn round(&self, id: &str) -> Result<Option<Round>, StoreError> {
        round_by_id(&self.conn, id)
    }

    /// Inserts or updates the round by `r.id` (an id not stored is inserted, as when Undo brings back one removed);
    /// sets its `updated_at`. Returns it as saved; errors when its application doesn't exist.
    pub fn put_round(&self, r: &Round) -> Result<Round, StoreError> {
        if stored_status(&self.conn, &r.application_id)?.is_none() {
            return Err(not_found("application", &r.application_id));
        }
        self.conn.execute(
            "INSERT INTO rounds (id, application_id, kind, starts_at, minutes, with_whom, place, notes, state,
                 created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)
             ON CONFLICT (id) DO UPDATE SET application_id = excluded.application_id, kind = excluded.kind,
                 starts_at = excluded.starts_at, minutes = excluded.minutes, with_whom = excluded.with_whom,
                 place = excluded.place, notes = excluded.notes, state = excluded.state,
                 updated_at = excluded.updated_at",
            params![
                r.id,
                r.application_id,
                r.kind,
                r.starts_at,
                r.minutes,
                r.with,
                r.place,
                r.notes,
                r.state.as_str(),
                now()
            ],
        )?;
        round_by_id(&self.conn, &r.id)?.ok_or_else(|| not_found("round", &r.id))
    }

    /// Deletes the round; returns it as it was, `None` when there was none.
    pub fn delete_round(&self, id: &str) -> Result<Option<Round>, StoreError> {
        let round = round_by_id(&self.conn, id)?;
        if round.is_some() {
            self.conn
                .execute("DELETE FROM rounds WHERE id = ?1", [id])?;
        }
        Ok(round)
    }

    /// Sets every round in `ids` to `state`, in one transaction: an unknown id changes none of them. Returns the rounds
    /// as saved, in `ids`' order.
    pub fn set_round_state(
        &self,
        ids: &[&str],
        state: RoundState,
    ) -> Result<Vec<Round>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let at = now();
        for id in ids {
            let changed = tx.execute(
                "UPDATE rounds SET state = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, state.as_str(), at],
            )?;
            if changed == 0 {
                return Err(not_found("round", id));
            }
        }
        tx.commit()?;
        ids.iter()
            .map(|id| round_by_id(&self.conn, id)?.ok_or_else(|| not_found("round", id)))
            .collect()
    }

    /// Cancels the applications' upcoming rounds that haven't ended (the unscheduled too; one that's over stays as it
    /// is). Returns the ids cancelled.
    pub fn cancel_upcoming_rounds(
        &self,
        application_ids: &[&str],
    ) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let at = now();
        let mut cancelled = Vec::new();
        {
            let mut stmt = tx.prepare(&format!(
                "UPDATE rounds SET state = 'cancelled', updated_at = ?2
                 WHERE application_id = ?1 AND state = 'upcoming' AND {NOT_ENDED} RETURNING id"
            ))?;
            for id in application_ids {
                let ids = stmt
                    .query_map(params![id, at], |r| r.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                cancelled.extend(ids);
            }
        }
        tx.commit()?;
        Ok(cancelled)
    }

    /// Each application's next round, by application id: the soonest upcoming one that is scheduled and hasn't ended
    /// (its start plus its length, an hour when unknown, is after now).
    pub fn next_rounds(&self) -> Result<HashMap<String, Round>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {ROUND_COLUMNS} FROM (
                 SELECT *, ROW_NUMBER() OVER (
                     PARTITION BY application_id ORDER BY julianday(starts_at), created_at, rowid
                 ) AS n
                 FROM rounds WHERE state = 'upcoming' AND starts_at IS NOT NULL AND {NOT_ENDED}
             ) WHERE n = 1"
        ))?;
        let rows = stmt
            .query_map([], RawRound::from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|raw| {
                let r = raw.parse()?;
                Ok((r.application_id.clone(), r))
            })
            .collect()
    }

    /// One application's next round, as [`Store::next_rounds`] finds it.
    pub fn next_round(&self, application_id: &str) -> Result<Option<Round>, StoreError> {
        let row = self
            .conn
            .query_row(
                &format!(
                    "SELECT {ROUND_COLUMNS} FROM rounds
                     WHERE application_id = ?1 AND state = 'upcoming' AND starts_at IS NOT NULL AND {NOT_ENDED}
                     ORDER BY julianday(starts_at), created_at, rowid LIMIT 1"
                ),
                [application_id],
                RawRound::from_row,
            )
            .optional()?;
        row.map(RawRound::parse).transpose()
    }

    /// Each application's debrief due, by application id: its latest round awaiting a debrief (upcoming, scheduled,
    /// ended, none saved) that ended within the last [`DEBRIEF_DAYS`] days.
    pub fn debriefs_due(&self) -> Result<HashMap<String, Round>, StoreError> {
        self.due(None)?
            .into_iter()
            .map(|r| Ok((r.application_id.clone(), r)))
            .collect()
    }

    /// One application's debrief due, as [`Store::debriefs_due`] finds it.
    pub fn debrief_due(&self, application_id: &str) -> Result<Option<Round>, StoreError> {
        Ok(self.due(Some(application_id))?.pop())
    }

    fn due(&self, application_id: Option<&str>) -> Result<Vec<Round>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {ROUND_COLUMNS} FROM (
                 SELECT *, ROW_NUMBER() OVER (
                     PARTITION BY application_id ORDER BY {ROUND_END} DESC, created_at DESC, rowid DESC
                 ) AS n
                 FROM rounds
                 WHERE (?1 IS NULL OR application_id = ?1) AND {AWAITING_DEBRIEF}
                     AND {ROUND_END} > julianday('now') - {DEBRIEF_DAYS}
             ) WHERE n = 1"
        ))?;
        let rows = stmt
            .query_map([application_id], RawRound::from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(RawRound::parse).collect()
    }

    /// Each application's latest activity, by application id (RFC 3339 UTC, to the second): the latest of its status
    /// changes, the ends of its rounds that have passed (cancelled ones aside) and its debriefs saved.
    pub fn last_activity(&self) -> Result<HashMap<String, String>, StoreError> {
        self.activity(None)
    }

    /// One application's latest activity, as [`Store::last_activity`] finds it.
    pub fn application_activity(&self, application_id: &str) -> Result<Option<String>, StoreError> {
        Ok(self.activity(Some(application_id))?.remove(application_id))
    }

    fn activity(
        &self,
        application_id: Option<&str>,
    ) -> Result<HashMap<String, String>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT application_id, strftime('%Y-%m-%dT%H:%M:%SZ', MAX(day)) FROM (
                 SELECT application_id, julianday(at) AS day FROM status_changes
                 UNION ALL
                 SELECT application_id, {ROUND_END} FROM rounds
                     WHERE state = 'upcoming' AND starts_at IS NOT NULL AND {ROUND_END} <= julianday('now')
                 UNION ALL
                 SELECT r.application_id, julianday(d.at) FROM debriefs d JOIN rounds r ON r.id = d.round_id
             ) WHERE (?1 IS NULL OR application_id = ?1) AND day IS NOT NULL GROUP BY application_id"
        ))?;
        let rows = stmt
            .query_map([application_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<HashMap<_, _>, _>>()?;
        Ok(rows)
    }

    // Debriefs and notifications.

    /// The round's debrief, `None` while it has none.
    pub fn debrief(&self, round_id: &str) -> Result<Option<DebriefRow>, StoreError> {
        Ok(self.debriefs_where("d.round_id = ?1", round_id)?.pop())
    }

    /// The debriefs of the application's rounds: scheduled rounds by when they start, then the unscheduled.
    pub fn application_debriefs(
        &self,
        application_id: &str,
    ) -> Result<Vec<DebriefRow>, StoreError> {
        self.debriefs_where(
            "r.application_id = ?1 ORDER BY r.starts_at IS NULL, julianday(r.starts_at), r.created_at, r.rowid",
            application_id,
        )
    }

    fn debriefs_where(&self, clause: &str, arg: &str) -> Result<Vec<DebriefRow>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT d.round_id, d.debrief, d.read, d.at FROM debriefs d JOIN rounds r ON r.id = d.round_id
             WHERE {clause}"
        ))?;
        let rows = stmt
            .query_map([arg], |r| {
                Ok(DebriefRow {
                    round_id: r.get(0)?,
                    debrief: r.get(1)?,
                    read: r.get(2)?,
                    at: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Saves the round's debrief (`debrief`, the caller's JSON). The same JSON as stored changes nothing; a different
    /// one replaces it, saved now, and clears what reading the old one found. Errors when the round doesn't exist.
    pub fn put_debrief(&self, round_id: &str, debrief: &str) -> Result<DebriefRow, StoreError> {
        if round_by_id(&self.conn, round_id)?.is_none() {
            return Err(not_found("round", round_id));
        }
        if let Some(d) = self.debrief(round_id)?
            && d.debrief == debrief
        {
            return Ok(d);
        }
        let at = now();
        self.conn.execute(
            "INSERT INTO debriefs (round_id, debrief, read, at) VALUES (?1, ?2, NULL, ?3)
             ON CONFLICT (round_id) DO UPDATE SET debrief = excluded.debrief, read = NULL, at = excluded.at",
            params![round_id, debrief, at],
        )?;
        Ok(DebriefRow {
            round_id: round_id.to_owned(),
            debrief: debrief.to_owned(),
            read: None,
            at,
        })
    }

    /// Keeps `read` (the caller's JSON) with the round's debrief saved at `at`, the one it read. `None`, keeping
    /// nothing, when the debrief has changed since (or is gone).
    pub fn put_debrief_read(
        &self,
        round_id: &str,
        at: &str,
        read: &str,
    ) -> Result<Option<DebriefRow>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE debriefs SET read = ?3 WHERE round_id = ?1 AND at = ?2",
            params![round_id, at, read],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.debrief(round_id)
    }

    /// Whether the banner `kind` was shown for the round.
    pub fn was_notified(&self, round_id: &str, kind: Notified) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM notified WHERE round_id = ?1 AND kind = ?2",
                params![round_id, kind.as_str()],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Records the banner `kind` as shown for the round, now; once shown, it stays recorded as first shown.
    pub fn mark_notified(&self, round_id: &str, kind: Notified) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO notified (round_id, kind, at) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
            params![round_id, kind.as_str(), now()],
        )?;
        Ok(())
    }

    // Usage.

    /// Records a model call's usage, now (`u.at` is ignored).
    pub fn record_usage(&self, u: &UsageRow) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO usage (at, day, feature, agent, model, input_tokens, output_tokens, cache_write_tokens, \
             cache_read_tokens, cost_usd, latency_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                now(),
                u.day,
                u.feature,
                u.agent,
                u.model,
                to_i64(u.input_tokens),
                to_i64(u.output_tokens),
                to_i64(u.cache_write_tokens),
                to_i64(u.cache_read_tokens),
                u.cost_usd,
                u.latency_ms.map(to_i64),
            ],
        )?;
        Ok(())
    }

    /// Every model call's usage, oldest first.
    pub fn usage(&self) -> Result<Vec<UsageRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT at, day, feature, agent, model, input_tokens, output_tokens, cache_write_tokens, \
             cache_read_tokens, cost_usd, latency_ms FROM usage ORDER BY at, id",
        )?;
        let tokens = |r: &Row, i| r.get::<_, i64>(i).map(|n| u64::try_from(n).unwrap_or(0));
        let rows = stmt
            .query_map([], |r| {
                Ok(UsageRow {
                    at: r.get(0)?,
                    day: r.get(1)?,
                    feature: r.get(2)?,
                    agent: r.get(3)?,
                    model: r.get(4)?,
                    input_tokens: tokens(r, 5)?,
                    output_tokens: tokens(r, 6)?,
                    cache_write_tokens: tokens(r, 7)?,
                    cache_read_tokens: tokens(r, 8)?,
                    cost_usd: r.get(9)?,
                    latency_ms: r
                        .get::<_, Option<i64>>(10)?
                        .map(|n| u64::try_from(n).unwrap_or(0)),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The timed calls `agent` made for any of `features`, served as any of `models` (an alias and the model id that
    /// served it name the same calls): their median wall time and how many.
    pub fn latency(
        &self,
        agent: &str,
        models: &[&str],
        features: &[&str],
    ) -> Result<Latency, StoreError> {
        let marks = |n: usize| vec!["?"; n].join(", ");
        let sql = format!(
            "SELECT latency_ms FROM usage WHERE latency_ms IS NOT NULL AND agent = ? AND model IN ({}) \
             AND feature IN ({}) ORDER BY latency_ms",
            marks(models.len()),
            marks(features.len()),
        );
        let args = std::iter::once(agent)
            .chain(models.iter().copied())
            .chain(features.iter().copied());
        let mut stmt = self.conn.prepare(&sql)?;
        let times = stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get::<_, i64>(0))?
            .map(|t| t.map(|n| u64::try_from(n).unwrap_or(0)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Latency {
            // The lower middle when the count is even, so the median is a call that was made.
            p50_ms: times.get(times.len().saturating_sub(1) / 2).copied(),
            calls: times.len() as u64,
        })
    }

    /// Every route's timed calls for any of `features`, by agent and model (the model that served each, as recorded),
    /// sorted by agent then model: how many, and their 50th and 90th percentile wall times. Both are nearest-rank, the
    /// call at rank ⌈p·n⌉, so each is a call that was made; the 50th is the lower middle [`Store::latency`] takes.
    pub fn latencies_by_route(&self, features: &[&str]) -> Result<Vec<RouteTimes>, StoreError> {
        let sql = format!(
            "SELECT agent, model, latency_ms FROM usage WHERE latency_ms IS NOT NULL AND feature IN ({}) \
             ORDER BY agent, model, latency_ms",
            vec!["?"; features.len()].join(", "),
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(features), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .chunk_by(|a, b| (&a.0, &a.1) == (&b.0, &b.1))
            .map(|calls| {
                let times: Vec<u64> = calls.iter().map(|c| c.2).collect();
                RouteTimes {
                    agent: calls[0].0.clone(),
                    model: calls[0].1.clone(),
                    calls: times.len() as u64,
                    p50_ms: nearest_rank(&times, 50),
                    p90_ms: nearest_rank(&times, 90),
                }
            })
            .collect())
    }

    // Change outcomes.

    /// Sets what became of the application's exported changes, replacing what its last export recorded, in one
    /// transaction. Empty clears them (an export whose route isn't known). Keys must be unique.
    pub fn put_change_outcomes(
        &self,
        application_id: &str,
        outcomes: &[ChangeOutcome],
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM change_outcomes WHERE application_id = ?1",
            [application_id],
        )?;
        let at = now();
        {
            let mut insert = tx.prepare(
                "INSERT INTO change_outcomes (application_id, analysis_id, key, agent, model, op, origin, outcome,
                     explicit, edited, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for o in outcomes {
                insert.execute(params![
                    application_id,
                    o.analysis_id,
                    o.key,
                    o.agent,
                    o.model,
                    o.op,
                    origin_name(o.origin),
                    o.outcome.as_str(),
                    o.explicit,
                    o.edited,
                    at,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// What you kept of each Suggest route's changes over every exported application, by agent and model, sorted
    /// by agent then model. A route none of whose suggestions you could keep or drop isn't listed.
    pub fn kept_by_route(&self) -> Result<Vec<KeptRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT agent, model, sum(outcome IN ('in', 'forced')), count(*), count(DISTINCT application_id)
             FROM change_outcomes WHERE origin = 'suggested' AND outcome IN ('in', 'off', 'forced')
             GROUP BY agent, model ORDER BY agent, model",
        )?;
        let count = |r: &Row, i| r.get::<_, i64>(i).map(|n| u64::try_from(n).unwrap_or(0));
        let rows = stmt
            .query_map([], |r| {
                Ok(KeptRow {
                    agent: r.get(0)?,
                    model: r.get(1)?,
                    kept: count(r, 2)?,
                    decided: count(r, 3)?,
                    postings: count(r, 4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // Benchmark runs.

    /// Records a benchmark run, now (`run.at` is ignored), replacing the one with the same role, route, item and
    /// run number.
    pub fn put_bench_run(&self, run: &BenchRunRow) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO bench_runs (role, agent, model, item, n, outcome, error, latency_ms, input_tokens,
                 output_tokens, cache_write_tokens, cache_read_tokens, cost_usd, served, metrics, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                run.role,
                run.agent,
                run.model,
                run.item,
                run.n,
                run.outcome,
                run.error,
                to_i64(run.latency_ms),
                to_i64(run.input_tokens),
                to_i64(run.output_tokens),
                to_i64(run.cache_write_tokens),
                to_i64(run.cache_read_tokens),
                run.cost_usd,
                run.served,
                run.metrics,
                now(),
            ],
        )?;
        Ok(())
    }

    /// Every benchmark run, by role, agent, model, item and run number.
    pub fn bench_runs(&self) -> Result<Vec<BenchRunRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT role, agent, model, item, n, outcome, error, latency_ms, input_tokens, output_tokens,
                 cache_write_tokens, cache_read_tokens, cost_usd, served, metrics, at
             FROM bench_runs ORDER BY role, agent, model, item, n",
        )?;
        let count = |r: &Row, i| r.get::<_, i64>(i).map(|n| u64::try_from(n).unwrap_or(0));
        let rows = stmt
            .query_map([], |r| {
                Ok(BenchRunRow {
                    role: r.get(0)?,
                    agent: r.get(1)?,
                    model: r.get(2)?,
                    item: r.get(3)?,
                    n: r.get(4)?,
                    outcome: r.get(5)?,
                    error: r.get(6)?,
                    latency_ms: count(r, 7)?,
                    input_tokens: count(r, 8)?,
                    output_tokens: count(r, 9)?,
                    cache_write_tokens: count(r, 10)?,
                    cache_read_tokens: count(r, 11)?,
                    cost_usd: r.get(12)?,
                    served: r.get(13)?,
                    metrics: r.get(14)?,
                    at: r.get(15)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Removes a route's benchmark runs for `role`, so a fresh run starts from none.
    pub fn delete_bench_runs(
        &self,
        role: &str,
        agent: &str,
        model: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM bench_runs WHERE role = ?1 AND agent = ?2 AND model = ?3",
            params![role, agent, model],
        )?;
        Ok(())
    }

    // Preps and practice.

    /// The prep stored under `key`.
    pub fn prep(&self, key: &str) -> Result<Option<Prep>, StoreError> {
        self.prep_where("key = ?1", key)
    }

    /// The round's prep written last, whatever it was written from.
    pub fn latest_prep(&self, round_id: &str) -> Result<Option<Prep>, StoreError> {
        self.prep_where("round_id = ?1 ORDER BY at DESC, rowid DESC LIMIT 1", round_id)
    }

    fn prep_where(&self, clause: &str, arg: &str) -> Result<Option<Prep>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT key, round_id, json, model, at FROM preps WHERE {clause}"),
                [arg],
                |r| {
                    Ok(Prep {
                        key: r.get(0)?,
                        round_id: r.get(1)?,
                        json: r.get(2)?,
                        model: r.get(3)?,
                        at: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// Stores `p` under its key, written now; replaces any prep under the same key. Returns it as stored; errors
    /// when its round doesn't exist.
    pub fn put_prep(&self, p: &Prep) -> Result<Prep, StoreError> {
        if round_by_id(&self.conn, &p.round_id)?.is_none() {
            return Err(not_found("round", &p.round_id));
        }
        let at = now();
        self.conn.execute(
            "INSERT INTO preps (key, round_id, json, model, at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (key) DO UPDATE SET round_id = excluded.round_id, json = excluded.json,
                 model = excluded.model, at = excluded.at",
            params![p.key, p.round_id, p.json, p.model, at],
        )?;
        Ok(Prep { at, ..p.clone() })
    }

    /// Adds a practiced answer, at now; returns it as stored. Errors when it names a round, or a live run, that
    /// doesn't exist.
    pub fn add_practice(&self, p: &PracticeRow) -> Result<PracticeRow, StoreError> {
        if let Some(round) = &p.round_id
            && round_by_id(&self.conn, round)?.is_none()
        {
            return Err(not_found("round", round));
        }
        if let Some(run) = &p.live_id
            && self.live_run_row(run)?.is_none()
        {
            return Err(not_found("live run", run));
        }
        let at = now();
        self.conn.execute(
            "INSERT INTO practice (id, round_id, story_id, question, asked, answer, feedback, spoken_ms, spoken_words,
                 live_id, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                p.id,
                p.round_id,
                p.story_id,
                p.question,
                p.asked,
                p.answer,
                p.feedback,
                p.spoken.map(|s| s.ms),
                p.spoken.map(|s| s.words),
                p.live_id,
                at
            ],
        )?;
        Ok(PracticeRow { at, ..p.clone() })
    }

    /// The round's practiced answers, oldest first (a live run's readback included).
    pub fn practice(&self, round_id: &str) -> Result<Vec<PracticeRow>, StoreError> {
        self.practice_where("round_id = ?1 ORDER BY at, rowid", Some(round_id))
    }

    /// The answers read from live run `run_id` (its readback), oldest first.
    pub fn live_practice(&self, run_id: &str) -> Result<Vec<PracticeRow>, StoreError> {
        self.practice_where("live_id = ?1 ORDER BY at, rowid", Some(run_id))
    }

    /// Every telling of the story (alone or answering a prep question), oldest first.
    pub fn story_practice(&self, story_id: &str) -> Result<Vec<PracticeRow>, StoreError> {
        self.practice_where("story_id = ?1 ORDER BY at, rowid", Some(story_id))
    }

    /// Every practiced answer that told a story, newest first.
    pub fn told_practice(&self) -> Result<Vec<PracticeRow>, StoreError> {
        self.practice_where("story_id IS NOT NULL ORDER BY at DESC, rowid DESC", None)
    }

    /// The practiced answer `id`.
    pub fn practice_row(&self, id: &str) -> Result<Option<PracticeRow>, StoreError> {
        Ok(self.practice_where("id = ?1", Some(id))?.pop())
    }

    fn practice_where(
        &self,
        clause: &str,
        arg: Option<&str>,
    ) -> Result<Vec<PracticeRow>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, round_id, story_id, question, asked, answer, feedback, spoken_ms, spoken_words, at, live_id
             FROM practice WHERE {clause}"
        ))?;
        let row = |r: &Row| {
            let (ms, words): (Option<u32>, Option<u32>) = (r.get(7)?, r.get(8)?);
            Ok(PracticeRow {
                id: r.get(0)?,
                round_id: r.get(1)?,
                story_id: r.get(2)?,
                question: r.get(3)?,
                asked: r.get(4)?,
                answer: r.get(5)?,
                feedback: r.get(6)?,
                spoken: ms.zip(words).map(|(ms, words)| Spoken { ms, words }),
                at: r.get(9)?,
                live_id: r.get(10)?,
            })
        };
        let rows = match arg {
            Some(a) => stmt.query_map([a], row)?.collect::<Result<Vec<_>, _>>()?,
            None => stmt.query_map([], row)?.collect::<Result<Vec<_>, _>>()?,
        };
        Ok(rows)
    }

    // Live interviews.

    /// Starts a live run of the round, now, with no turns yet; `questions`: the prep's question count. Errors when the
    /// round doesn't exist.
    pub fn add_live_run(&self, round_id: &str, questions: u32) -> Result<LiveRunRow, StoreError> {
        if round_by_id(&self.conn, round_id)?.is_none() {
            return Err(not_found("round", round_id));
        }
        let id = new_id();
        self.conn.execute(
            "INSERT INTO live_runs (id, round_id, started_at, questions) VALUES (?1, ?2, ?3, ?4)",
            params![id, round_id, now(), questions],
        )?;
        self.live_run_row(&id)?.ok_or_else(|| not_found("live run", &id))
    }

    /// Adds `t` as the run's next turn (its `seq` after the last), asked now; returns it as stored. Errors when the
    /// run doesn't exist.
    pub fn add_live_turn(&self, run_id: &str, t: &LiveTurnRow) -> Result<LiveTurnRow, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let seq: Option<u32> = tx
            .query_row(
                "SELECT (SELECT COALESCE(MAX(seq) + 1, 0) FROM live_turns WHERE run_id = ?1)
                 FROM live_runs WHERE id = ?1",
                [run_id],
                |r| r.get(0),
            )
            .optional()?;
        let seq = seq.ok_or_else(|| not_found("live run", run_id))?;
        let at = now();
        tx.execute(
            "INSERT INTO live_turns (run_id, seq, question, kind, asked, picked, answer, skipped, spoken_ms,
                 spoken_words, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                run_id,
                seq,
                t.question,
                t.kind.as_str(),
                t.asked,
                t.picked,
                t.answer,
                t.skipped,
                t.spoken.map(|s| s.ms),
                t.spoken.map(|s| s.words),
                at
            ],
        )?;
        tx.commit()?;
        Ok(LiveTurnRow { seq, at, ..t.clone() })
    }

    /// Sets `answer` on the run's turn `seq`. Errors when there's no such turn unanswered and not skipped.
    pub fn answer_live_turn(
        &self,
        run_id: &str,
        seq: u32,
        answer: &str,
        spoken: Option<Spoken>,
    ) -> Result<(), StoreError> {
        let n = self.conn.execute(
            "UPDATE live_turns SET answer = ?3, spoken_ms = ?4, spoken_words = ?5
             WHERE run_id = ?1 AND seq = ?2 AND answer IS NULL AND skipped = 0",
            params![
                run_id,
                seq,
                answer,
                spoken.map(|s| s.ms),
                spoken.map(|s| s.words)
            ],
        )?;
        if n == 0 {
            return Err(not_found("live turn", &format!("{run_id}#{seq}")));
        }
        Ok(())
    }

    /// Takes back the run's last answer: that turn unanswered again and any turn asked after it removed, in one
    /// transaction. Returns the answer's text; `None` (nothing changed) when no turn has an answer, or a turn after
    /// the last answered one was skipped.
    pub fn unanswer_live_turn(&self, run_id: &str) -> Result<Option<String>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let last: Option<(u32, String)> = tx
            .query_row(
                "SELECT seq, answer FROM live_turns WHERE run_id = ?1 AND answer IS NOT NULL
                 ORDER BY seq DESC LIMIT 1",
                [run_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((seq, answer)) = last else {
            return Ok(None);
        };
        let skipped_after: i64 = tx.query_row(
            "SELECT COUNT(*) FROM live_turns WHERE run_id = ?1 AND seq > ?2 AND skipped = 1",
            params![run_id, seq],
            |r| r.get(0),
        )?;
        if skipped_after > 0 {
            return Ok(None);
        }
        tx.execute(
            "DELETE FROM live_turns WHERE run_id = ?1 AND seq > ?2",
            params![run_id, seq],
        )?;
        tx.execute(
            "UPDATE live_turns SET answer = NULL, spoken_ms = NULL, spoken_words = NULL
             WHERE run_id = ?1 AND seq = ?2",
            params![run_id, seq],
        )?;
        tx.commit()?;
        Ok(Some(answer))
    }

    /// Marks the run's turn `seq` skipped. Errors when there's no such turn unanswered and not skipped.
    pub fn skip_live_turn(&self, run_id: &str, seq: u32) -> Result<(), StoreError> {
        let n = self.conn.execute(
            "UPDATE live_turns SET skipped = 1
             WHERE run_id = ?1 AND seq = ?2 AND answer IS NULL AND skipped = 0",
            params![run_id, seq],
        )?;
        if n == 0 {
            return Err(not_found("live turn", &format!("{run_id}#{seq}")));
        }
        Ok(())
    }

    /// Ends the run, in one transaction: a turn unanswered and not skipped is removed; `ended_at` set to now unless it
    /// has one; `active_ms` set when given. Errors when the run doesn't exist.
    pub fn end_live_run(&self, run_id: &str, active_ms: Option<u32>) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let n = tx.execute(
            "UPDATE live_runs SET ended_at = COALESCE(ended_at, ?2), active_ms = COALESCE(?3, active_ms)
             WHERE id = ?1",
            params![run_id, now(), active_ms],
        )?;
        if n == 0 {
            return Err(not_found("live run", run_id));
        }
        tx.execute(
            "DELETE FROM live_turns WHERE run_id = ?1 AND answer IS NULL AND skipped = 0",
            [run_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The round's live runs, the newest first.
    pub fn live_runs(&self, round_id: &str) -> Result<Vec<LiveRunRow>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {LIVE_RUN_COLUMNS} FROM live_runs r WHERE r.round_id = ?1
             ORDER BY r.started_at DESC, r.rowid DESC"
        ))?;
        let rows = stmt
            .query_map([round_id], live_run_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Live run `id` and its turns in order.
    pub fn live_run(&self, id: &str) -> Result<Option<(LiveRunRow, Vec<LiveTurnRow>)>, StoreError> {
        let Some(run) = self.live_run_row(id)? else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare(
            "SELECT seq, question, kind, asked, picked, answer, skipped, spoken_ms, spoken_words, at
             FROM live_turns WHERE run_id = ?1 ORDER BY seq",
        )?;
        let turns = stmt
            .query_map([id], |r| {
                let kind: String = r.get(2)?;
                let (ms, words): (Option<u32>, Option<u32>) = (r.get(7)?, r.get(8)?);
                Ok(LiveTurnRow {
                    seq: r.get(0)?,
                    question: r.get(1)?,
                    kind: LiveKind::parse(&kind).ok_or_else(|| {
                        rusqlite::Error::FromSqlConversionFailure(
                            2,
                            rusqlite::types::Type::Text,
                            format!("live turn kind `{kind}`").into(),
                        )
                    })?,
                    asked: r.get(3)?,
                    picked: r.get(4)?,
                    answer: r.get(5)?,
                    skipped: r.get(6)?,
                    spoken: ms.zip(words).map(|(ms, words)| Spoken { ms, words }),
                    at: r.get(9)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some((run, turns)))
    }

    fn live_run_row(&self, id: &str) -> Result<Option<LiveRunRow>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {LIVE_RUN_COLUMNS} FROM live_runs r WHERE r.id = ?1"),
                [id],
                live_run_from_row,
            )
            .optional()?)
    }

    // Stories.

    /// Every story, the one changed last first.
    pub fn stories(&self) -> Result<Vec<Story>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM stories ORDER BY updated_at DESC, rowid DESC")?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.iter().map(|j| from_json(j)).collect()
    }

    pub fn story(&self, id: &str) -> Result<Option<Story>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT json FROM stories WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        json.map(|j| from_json(&j)).transpose()
    }

    /// Stores `story` under its id, inserting it or replacing the one there; its `updated_at` is the caller's.
    pub fn put_story(&self, story: &Story) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO stories (id, json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at",
            params![story.id, serde_json::to_string(story)?, story.updated_at],
        )?;
        Ok(())
    }

    /// Removes story `id`, returning it (for Undo, which puts it back by its id); its tellings stay and find it again.
    pub fn delete_story(&self, id: &str) -> Result<Option<Story>, StoreError> {
        let story = self.story(id)?;
        self.conn
            .execute("DELETE FROM stories WHERE id = ?1", [id])?;
        Ok(story)
    }

    // Dig.

    /// The Dig questions stored under `key`.
    pub fn dig(&self, key: &str) -> Result<Option<Dig>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT key, entry, json, model, at FROM digs WHERE key = ?1",
                [key],
                |r| {
                    Ok(Dig {
                        key: r.get(0)?,
                        entry: r.get(1)?,
                        json: r.get(2)?,
                        model: r.get(3)?,
                        at: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// Stores `d` under its key, written now, replacing any there; returns it as stored.
    pub fn put_dig(&self, d: &Dig) -> Result<Dig, StoreError> {
        let at = now();
        self.conn.execute(
            "INSERT INTO digs (key, entry, json, model, at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (key) DO UPDATE SET entry = excluded.entry, json = excluded.json,
                 model = excluded.model, at = excluded.at",
            params![d.key, d.entry, d.json, d.model, at],
        )?;
        Ok(Dig { at, ..d.clone() })
    }

    /// Adds the answers a Dig capture read, at now; returns them as stored.
    pub fn add_dig_answers(&self, a: &DigAnswers) -> Result<DigAnswers, StoreError> {
        let at = now();
        self.conn.execute(
            "INSERT INTO dig_answers (id, entry, json, at) VALUES (?1, ?2, ?3, ?4)",
            params![a.id, a.entry, a.json, at],
        )?;
        Ok(DigAnswers { at, ..a.clone() })
    }

    pub fn dig_answers(&self, id: &str) -> Result<Option<DigAnswers>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, entry, json, at FROM dig_answers WHERE id = ?1",
                [id],
                |r| {
                    Ok(DigAnswers {
                        id: r.get(0)?,
                        entry: r.get(1)?,
                        json: r.get(2)?,
                        at: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// The application the round belongs to.
    pub fn application(&self, id: &str) -> Result<Option<Application>, StoreError> {
        self.application_where("id = ?1", id)
    }

    fn application_where(
        &self,
        clause: &str,
        arg: &str,
    ) -> Result<Option<Application>, StoreError> {
        let row = self
            .conn
            .query_row(
                &format!("SELECT {APPLICATION_COLUMNS} FROM applications WHERE {clause}"),
                [arg],
                RawApplication::from_row,
            )
            .optional()?;
        row.map(RawApplication::parse).transpose()
    }

    // Feed.

    /// Adds jobs whose slug the feed doesn't have; existing rows are left as they are. Returns how many were added.
    pub fn add_feed_jobs(&self, jobs: &[NewFeedJob]) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let mut added = 0;
        for j in jobs {
            added += tx.execute(
                "INSERT INTO feed (id, slug, json, found_at, posted_at, state, overlap, reason, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
                 ON CONFLICT (slug) DO NOTHING",
                params![
                    new_id(),
                    j.job.slug,
                    serde_json::to_string(&j.job)?,
                    j.job.found_at,
                    j.job.posted_at,
                    j.state.as_str(),
                    j.overlap,
                    j.reason,
                    now()
                ],
            )?;
        }
        tx.commit()?;
        Ok(added)
    }

    /// Every row, most recently found first.
    pub fn feed(&self) -> Result<Vec<FeedRow>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {FEED_COLUMNS} FROM feed ORDER BY found_at DESC, rowid DESC"
        ))?;
        let rows = stmt
            .query_map([], RawFeed::from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(RawFeed::parse).collect()
    }

    pub fn feed_row(&self, slug: &str) -> Result<Option<FeedRow>, StoreError> {
        let row = self
            .conn
            .query_row(
                &format!("SELECT {FEED_COLUMNS} FROM feed WHERE slug = ?1"),
                [slug],
                RawFeed::from_row,
            )
            .optional()?;
        row.map(RawFeed::parse).transpose()
    }

    pub fn set_feed_state(
        &self,
        slug: &str,
        state: FeedState,
        reason: Option<&str>,
    ) -> Result<(), StoreError> {
        self.update_feed(
            slug,
            "state = ?2, reason = ?3",
            params![slug, state.as_str(), reason, now()],
        )
    }

    pub fn set_feed_posting(&self, slug: &str, posting_id: &str) -> Result<(), StoreError> {
        self.update_feed(slug, "posting_id = ?2", params![slug, posting_id, now()])
    }

    /// State `checked`, `checked_at` now.
    pub fn set_feed_checked(
        &self,
        slug: &str,
        score: Option<f64>,
        master_id: Option<&str>,
    ) -> Result<(), StoreError> {
        self.update_feed(
            slug,
            "state = 'checked', score = ?2, master_id = ?3, reason = NULL, checked_at = ?4",
            params![slug, score, master_id, now()],
        )
    }

    /// Marks the feed row holding this posting opened (nothing when none does).
    pub fn set_feed_opened(&self, posting_id: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE feed SET opened_at = ?2, updated_at = ?2 WHERE posting_id = ?1 AND opened_at IS NULL",
            params![posting_id, now()],
        )?;
        Ok(())
    }

    /// Postings the feed read that you haven't opened: Recent jobs and Applications leave them out.
    pub fn feed_unopened_postings(&self) -> Result<HashSet<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT posting_id FROM feed WHERE posting_id IS NOT NULL AND opened_at IS NULL",
        )?;
        let ids = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<HashSet<String>, _>>()?;
        Ok(ids)
    }

    /// Checks since `since` (RFC 3339, any offset), for the daily cap.
    pub fn feed_checked_since(&self, since: &str) -> Result<u32, StoreError> {
        let n: i64 = self.conn.query_row(
            "SELECT count(*) FROM feed WHERE checked_at IS NOT NULL AND julianday(checked_at) >= julianday(?1)",
            [since],
            |r| r.get(0),
        )?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    /// Sets `columns` (from `?2`; the last parameter is `updated_at`) on the row `slug` (`?1`).
    fn update_feed(
        &self,
        slug: &str,
        columns: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> Result<(), StoreError> {
        let sql = format!(
            "UPDATE feed SET {columns}, updated_at = ?{} WHERE slug = ?1",
            params.len()
        );
        if self.conn.execute(&sql, params)? == 0 {
            return Err(not_found("feed job", slug));
        }
        Ok(())
    }

    // Home chat threads and turns.

    /// Every Home chat thread, pinned first, then newest updated first.
    pub fn chat_threads(&self) -> Result<Vec<ChatThreadRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.title, t.pinned,
                    (SELECT COUNT(*) FROM chat_turns c WHERE c.thread_id = t.id),
                    t.created_at, t.updated_at
             FROM chat_threads t
             ORDER BY t.pinned DESC, t.updated_at DESC",
        )?;
        let rows = stmt
            .query_map([], chat_thread_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// One Home chat thread by id.
    pub fn chat_thread(&self, id: &str) -> Result<Option<ChatThreadRow>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT t.id, t.title, t.pinned,
                        (SELECT COUNT(*) FROM chat_turns c WHERE c.thread_id = t.id),
                        t.created_at, t.updated_at
                 FROM chat_threads t
                 WHERE t.id = ?1",
                [id],
                chat_thread_from_row,
            )
            .optional()?)
    }

    /// Creates a new Home chat thread (with `id` if non-empty, else a new UUID) and returns it.
    pub fn create_chat_thread(
        &self,
        id: Option<&str>,
        title: &str,
    ) -> Result<ChatThreadRow, StoreError> {
        let id = id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(new_id);
        let at = now();
        self.conn.execute(
            "INSERT INTO chat_threads (id, title, pinned, created_at, updated_at)
             VALUES (?1, ?2, 0, ?3, ?3)",
            params![id, title, at],
        )?;
        Ok(ChatThreadRow {
            id,
            title: title.to_owned(),
            pinned: false,
            turn_count: 0,
            created_at: at.clone(),
            updated_at: at,
        })
    }

    /// Renames a Home chat thread, refreshing `updated_at`.
    pub fn rename_chat_thread(&self, id: &str, title: &str) -> Result<ChatThreadRow, StoreError> {
        let n = self.conn.execute(
            "UPDATE chat_threads SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, title, now()],
        )?;
        if n == 0 {
            return Err(not_found("chat thread", id));
        }
        self.chat_thread(id)?
            .ok_or_else(|| not_found("chat thread", id))
    }

    /// Sets whether a Home chat thread is pinned.
    pub fn pin_chat_thread(&self, id: &str, pinned: bool) -> Result<ChatThreadRow, StoreError> {
        let n = self.conn.execute(
            "UPDATE chat_threads SET pinned = ?2 WHERE id = ?1",
            params![id, i64::from(pinned)],
        )?;
        if n == 0 {
            return Err(not_found("chat thread", id));
        }
        self.chat_thread(id)?
            .ok_or_else(|| not_found("chat thread", id))
    }

    /// Deletes a Home chat thread and all of its turns (`ON DELETE CASCADE`).
    pub fn delete_chat_thread(&self, id: &str) -> Result<bool, StoreError> {
        let n = self
            .conn
            .execute("DELETE FROM chat_threads WHERE id = ?1", [id])?;
        Ok(n > 0)
    }

    /// Threads whose title or any turn's ask/reply matches `query` (case-insensitive substring), newest updated first.
    pub fn search_chat_threads(&self, query: &str) -> Result<Vec<ChatThreadRow>, StoreError> {
        let q = query.trim();
        if q.is_empty() {
            return self.chat_threads();
        }
        let pattern = format!("%{}%", q.to_lowercase());
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.title, t.pinned,
                    (SELECT COUNT(*) FROM chat_turns c WHERE c.thread_id = t.id),
                    t.created_at, t.updated_at
             FROM chat_threads t
             WHERE lower(t.title) LIKE ?1
                OR EXISTS (
                    SELECT 1 FROM chat_turns c
                    WHERE c.thread_id = t.id
                      AND (lower(c.ask) LIKE ?1 OR lower(c.reply) LIKE ?1)
                )
             ORDER BY t.pinned DESC, t.updated_at DESC",
        )?;
        let rows = stmt
            .query_map([pattern], chat_thread_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Every turn of `thread_id`, oldest first (`seq` ascending).
    pub fn chat_turns(&self, thread_id: &str) -> Result<Vec<ChatTurnRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, thread_id, seq, ask, mentions_json, agent, model, latency_ms, reply,
                    actions_json, skipped_json, questions_json, preview_master_id, created_at, updated_at
             FROM chat_turns
             WHERE thread_id = ?1
             ORDER BY seq ASC",
        )?;
        let rows = stmt
            .query_map([thread_id], chat_turn_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// One turn by id.
    pub fn chat_turn(&self, turn_id: &str) -> Result<Option<ChatTurnRow>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, thread_id, seq, ask, mentions_json, agent, model, latency_ms, reply,
                        actions_json, skipped_json, questions_json, preview_master_id, created_at, updated_at
                 FROM chat_turns
                 WHERE id = ?1",
                [turn_id],
                chat_turn_from_row,
            )
            .optional()?)
    }

    /// Appends a turn to `thread_id`, assigning the next `seq` and updating the thread's `updated_at` (and `title`
    /// when `new_title` is `Some`).
    #[allow(clippy::too_many_arguments)]
    pub fn append_chat_turn(
        &self,
        thread_id: &str,
        ask: &str,
        mentions_json: &str,
        agent: &str,
        model: &str,
        latency_ms: u64,
        reply: &str,
        actions_json: &str,
        skipped_json: &str,
        questions_json: &str,
        preview_master_id: Option<&str>,
        new_title: Option<&str>,
    ) -> Result<ChatTurnRow, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let exists: bool = tx
            .query_row(
                "SELECT 1 FROM chat_threads WHERE id = ?1",
                [thread_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !exists {
            return Err(not_found("chat thread", thread_id));
        }
        let seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq) + 1, 0) FROM chat_turns WHERE thread_id = ?1",
            [thread_id],
            |r| r.get(0),
        )?;
        let id = new_id();
        let at = now();
        tx.execute(
            "INSERT INTO chat_turns
                (id, thread_id, seq, ask, mentions_json, agent, model, latency_ms, reply,
                 actions_json, skipped_json, questions_json, preview_master_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
            params![
                id,
                thread_id,
                seq,
                ask,
                mentions_json,
                agent,
                model,
                to_i64(latency_ms),
                reply,
                actions_json,
                skipped_json,
                questions_json,
                preview_master_id,
                at,
            ],
        )?;
        if let Some(title) = new_title.map(str::trim).filter(|t| !t.is_empty()) {
            tx.execute(
                "UPDATE chat_threads SET title = ?2, updated_at = ?3 WHERE id = ?1",
                params![thread_id, title, at],
            )?;
        } else {
            tx.execute(
                "UPDATE chat_threads SET updated_at = ?2 WHERE id = ?1",
                params![thread_id, at],
            )?;
        }
        tx.commit()?;
        Ok(ChatTurnRow {
            id,
            thread_id: thread_id.to_owned(),
            seq: u32::try_from(seq).unwrap_or(0),
            ask: ask.to_owned(),
            mentions_json: mentions_json.to_owned(),
            agent: agent.to_owned(),
            model: model.to_owned(),
            latency_ms,
            reply: reply.to_owned(),
            actions_json: actions_json.to_owned(),
            skipped_json: skipped_json.to_owned(),
            questions_json: questions_json.to_owned(),
            preview_master_id: preview_master_id.map(str::to_owned),
            created_at: at.clone(),
            updated_at: at,
        })
    }

    /// Updates a turn's `actions_json` (and optionally `preview_master_id`), bumping `updated_at` on turn and thread.
    pub fn update_chat_turn_actions(
        &self,
        turn_id: &str,
        actions_json: &str,
        preview_master_id: Option<&str>,
    ) -> Result<ChatTurnRow, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let thread_id: String = tx
            .query_row(
                "SELECT thread_id FROM chat_turns WHERE id = ?1",
                [turn_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| not_found("chat turn", turn_id))?;
        let at = now();
        tx.execute(
            "UPDATE chat_turns
             SET actions_json = ?2, preview_master_id = ?3, updated_at = ?4
             WHERE id = ?1",
            params![turn_id, actions_json, preview_master_id, at],
        )?;
        tx.execute(
            "UPDATE chat_threads SET updated_at = ?2 WHERE id = ?1",
            params![thread_id, at],
        )?;
        tx.commit()?;
        self.chat_turn(turn_id)?
            .ok_or_else(|| not_found("chat turn", turn_id))
    }

    // Clipped profiles remembered for Home chat.

    /// Lists remembered clipped profiles, newest updated first.
    pub fn clipped_profiles(&self) -> Result<Vec<ClippedProfileRow>, StoreError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, platform, label, canonical_url, pages_json, captured_at, updated_at
             FROM clipped_profiles
             ORDER BY updated_at DESC, id ASC",
        )?;
        let raw = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(raw.len());
        for (id, platform, label, canonical_url, pages_json, captured_at, updated_at) in raw {
            let pages: Vec<ClippedPage> = from_json(&pages_json)?;
            out.push(ClippedProfileRow {
                id,
                platform,
                label,
                canonical_url,
                pages,
                captured_at,
                updated_at,
            });
        }
        Ok(out)
    }

    /// Reads one remembered clipped profile by id.
    pub fn clipped_profile(&self, id: &str) -> Result<Option<ClippedProfileRow>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, platform, label, canonical_url, pages_json, captured_at, updated_at
                 FROM clipped_profiles
                 WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some((id, platform, label, canonical_url, pages_json, captured_at, updated_at)) => {
                Ok(Some(ClippedProfileRow {
                    id,
                    platform,
                    label,
                    canonical_url,
                    pages: from_json(&pages_json)?,
                    captured_at,
                    updated_at,
                }))
            }
            None => Ok(None),
        }
    }

    /// Inserts or updates a clipped profile keyed by `canonical_url`.
    ///
    /// When a profile with `canonical_url` already exists, replaces any existing page with the same `section_key` or
    /// appends the new sub-page (keeping `"main"` first, capped at 12 pages). Refreshes `label` when capturing `"main"`
    /// (or when the previous label was generic). Returns `(row, updated)` where `updated` is `true` if merged into an
    /// existing remembered profile.
    pub fn upsert_clipped_profile(
        &self,
        platform: &str,
        label: &str,
        canonical_url: &str,
        mut page: ClippedPage,
    ) -> Result<(ClippedProfileRow, bool), StoreError> {
        const MAX_PAGES: usize = 12;

        let tx = self.conn.unchecked_transaction()?;
        let at = now();
        if page.captured_at.trim().is_empty() {
            page.captured_at = at.clone();
        }
        let existing = tx
            .query_row(
                "SELECT id, platform, label, pages_json FROM clipped_profiles WHERE canonical_url = ?1",
                [canonical_url],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;

        let (id, final_platform, final_label, pages, updated) = match existing {
            Some((id, prev_platform, prev_label, pages_json)) => {
                let mut pages: Vec<ClippedPage> = from_json(&pages_json)?;
                if let Some(pos) = pages.iter().position(|p| p.section_key == page.section_key) {
                    pages[pos] = page.clone();
                } else {
                    pages.push(page.clone());
                }
                // Keep `"main"` first, then newest sub-pages, capped at MAX_PAGES.
                pages.sort_by(|a, b| {
                    let a_main = a.section_key == "main";
                    let b_main = b.section_key == "main";
                    b_main
                        .cmp(&a_main)
                        .then_with(|| b.captured_at.cmp(&a.captured_at))
                });
                if pages.len() > MAX_PAGES {
                    pages.truncate(MAX_PAGES);
                }
                let next_label = if !label.trim().is_empty()
                    && (page.section_key == "main" || prev_label.trim().is_empty())
                {
                    label.trim().to_owned()
                } else {
                    prev_label
                };
                let next_platform = if !platform.trim().is_empty() {
                    platform.trim().to_owned()
                } else {
                    prev_platform
                };
                let json = serde_json::to_string(&pages)?;
                tx.execute(
                    "UPDATE clipped_profiles
                     SET platform = ?2, label = ?3, pages_json = ?4, captured_at = ?5, updated_at = ?5
                     WHERE id = ?1",
                    params![id, next_platform, next_label, json, at],
                )?;
                (id, next_platform, next_label, pages, true)
            }
            None => {
                let id = new_id();
                let pages = vec![page];
                let json = serde_json::to_string(&pages)?;
                let final_platform = platform.trim().to_owned();
                let final_label = label.trim().to_owned();
                tx.execute(
                    "INSERT INTO clipped_profiles
                        (id, platform, label, canonical_url, pages_json, captured_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                    params![
                        id,
                        final_platform,
                        final_label,
                        canonical_url,
                        json,
                        at,
                    ],
                )?;
                (id, final_platform, final_label, pages, false)
            }
        };
        tx.commit()?;
        Ok((
            ClippedProfileRow {
                id,
                platform: final_platform,
                label: final_label,
                canonical_url: canonical_url.to_owned(),
                pages,
                captured_at: at.clone(),
                updated_at: at,
            },
            updated,
        ))
    }

    /// Removes a remembered clipped profile. Returns `true` if a row existed.
    pub fn delete_clipped_profile(&self, id: &str) -> Result<bool, StoreError> {
        let n = self
            .conn
            .execute("DELETE FROM clipped_profiles WHERE id = ?1", [id])?;
        Ok(n > 0)
    }

    // Settings.

    /// The setting under `key`, `None` when unset.
    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, StoreError> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT json FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        json.map(|j| from_json(&j)).transpose()
    }

    pub fn put_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO settings (key, json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (key) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at",
            params![key, serde_json::to_string(value)?, now()],
        )?;
        Ok(())
    }
}

const FEED_COLUMNS: &str = "json, state, overlap, posting_id, score, master_id, checked_at, opened_at, reason, \
                            created_at";

const ANALYSIS_COLUMNS: &str = "id, posting_id, bank_rev, master_id, master_rev, mode, model, suggestions, projected, \
                                created_at, opened_at, agent";

const APPLICATION_COLUMNS: &str = "id, posting_id, analysis_id, date, company, role, url, status, now, projected, \
                                   on_file, resume_path, cover_path, notes, updated_at";

const ROUND_COLUMNS: &str = "id, application_id, kind, starts_at, minutes, with_whom, place, notes, state, updated_at, \
                             (SELECT debriefs.at FROM debriefs WHERE debriefs.round_id = id)";
/// A round that hasn't ended: unscheduled, or its end (start plus its length, an hour when unknown) after now.
const NOT_ENDED: &str = "(starts_at IS NULL OR julianday(starts_at) + COALESCE(minutes, 60) / 1440.0 > julianday('now'))";
/// A scheduled round's end as a Julian day: its start plus its length, an hour when unknown.
const ROUND_END: &str = "(julianday(starts_at) + COALESCE(minutes, 60) / 1440.0)";
/// A round awaiting its debrief: upcoming, scheduled, ended, and no debrief saved.
const AWAITING_DEBRIEF: &str = "(state = 'upcoming' AND starts_at IS NOT NULL \
     AND julianday(starts_at) + COALESCE(minutes, 60) / 1440.0 <= julianday('now') \
     AND NOT EXISTS (SELECT 1 FROM debriefs WHERE debriefs.round_id = id))";

struct RawPosting {
    id: String,
    json: String,
    created_at: String,
    updated_at: String,
    salary: Option<String>,
    url: Option<String>,
}

impl RawPosting {
    fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            json: r.get(1)?,
            created_at: r.get(2)?,
            updated_at: r.get(3)?,
            salary: r.get(4)?,
            url: r.get(5)?,
        })
    }

    fn parse(self) -> Result<PostingRow, StoreError> {
        Ok(PostingRow {
            id: self.id,
            posting: from_json(&self.json)?,
            created_at: self.created_at,
            updated_at: self.updated_at,
            your_salary: self.salary.as_deref().map(from_json).transpose()?,
            your_url: self.url,
        })
    }
}

struct RawAnalysis {
    id: String,
    posting_id: String,
    bank_rev: String,
    master_id: String,
    master_rev: String,
    mode: String,
    model: String,
    suggestions: String,
    projected: Option<f64>,
    created_at: String,
    opened_at: String,
    agent: String,
}

impl RawAnalysis {
    fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            posting_id: r.get(1)?,
            bank_rev: r.get(2)?,
            master_id: r.get(3)?,
            master_rev: r.get(4)?,
            mode: r.get(5)?,
            model: r.get(6)?,
            suggestions: r.get(7)?,
            projected: r.get(8)?,
            created_at: r.get(9)?,
            opened_at: r.get(10)?,
            agent: r.get(11)?,
        })
    }

    fn parse(self) -> Result<AnalysisRow, StoreError> {
        Ok(AnalysisRow {
            id: self.id,
            posting_id: self.posting_id,
            bank_rev: Rev(self.bank_rev),
            master_id: self.master_id,
            master_rev: Rev(self.master_rev),
            mode: serde_json::from_value(serde_json::Value::String(self.mode))?,
            model: self.model,
            agent: self.agent,
            suggestions: from_json(&self.suggestions)?,
            projected: self.projected,
            created_at: self.created_at,
            opened_at: self.opened_at,
        })
    }
}

struct RawFeed {
    json: String,
    state: String,
    overlap: f64,
    posting_id: Option<String>,
    score: Option<f64>,
    master_id: Option<String>,
    checked_at: Option<String>,
    opened_at: Option<String>,
    reason: Option<String>,
    created_at: String,
}

impl RawFeed {
    fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            json: r.get(0)?,
            state: r.get(1)?,
            overlap: r.get(2)?,
            posting_id: r.get(3)?,
            score: r.get(4)?,
            master_id: r.get(5)?,
            checked_at: r.get(6)?,
            opened_at: r.get(7)?,
            reason: r.get(8)?,
            created_at: r.get(9)?,
        })
    }

    fn parse(self) -> Result<FeedRow, StoreError> {
        Ok(FeedRow {
            job: from_json(&self.json)?,
            state: serde_json::from_value(serde_json::Value::String(self.state))?,
            overlap: self.overlap,
            posting_id: self.posting_id,
            score: self.score,
            master_id: self.master_id,
            checked_at: self.checked_at,
            opened_at: self.opened_at,
            reason: self.reason,
            created_at: self.created_at,
        })
    }
}

struct RawRound {
    r: Round,
    state: String,
}

impl RawRound {
    fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            r: Round {
                id: r.get(0)?,
                application_id: r.get(1)?,
                kind: r.get(2)?,
                starts_at: r.get(3)?,
                minutes: r.get(4)?,
                with: r.get(5)?,
                place: r.get(6)?,
                notes: r.get(7)?,
                state: RoundState::Upcoming,
                updated_at: r.get(9)?,
                debriefed_at: r.get(10)?,
            },
            state: r.get(8)?,
        })
    }

    fn parse(self) -> Result<Round, StoreError> {
        let state = serde_json::from_value(serde_json::Value::String(self.state))?;
        Ok(Round { state, ..self.r })
    }
}

/// A live run's columns, with its ask and follow-up turns counted (the table aliased `r`).
const LIVE_RUN_COLUMNS: &str = "r.id, r.round_id, r.started_at, r.ended_at, r.active_ms, r.questions,
    (SELECT COUNT(*) FROM live_turns t WHERE t.run_id = r.id AND t.kind = 'ask'),
    (SELECT COUNT(*) FROM live_turns t WHERE t.run_id = r.id AND t.kind = 'follow')";

fn live_run_from_row(r: &Row) -> rusqlite::Result<LiveRunRow> {
    Ok(LiveRunRow {
        id: r.get(0)?,
        round_id: r.get(1)?,
        started_at: r.get(2)?,
        ended_at: r.get(3)?,
        active_ms: r.get(4)?,
        questions: r.get(5)?,
        asked: r.get(6)?,
        follows: r.get(7)?,
    })
}

fn chat_thread_from_row(r: &Row) -> rusqlite::Result<ChatThreadRow> {
    let pinned: i64 = r.get(2)?;
    let turns: i64 = r.get(3)?;
    Ok(ChatThreadRow {
        id: r.get(0)?,
        title: r.get(1)?,
        pinned: pinned != 0,
        turn_count: u32::try_from(turns).unwrap_or(0),
        created_at: r.get(4)?,
        updated_at: r.get(5)?,
    })
}

fn chat_turn_from_row(r: &Row) -> rusqlite::Result<ChatTurnRow> {
    let seq: i64 = r.get(2)?;
    let latency_ms: i64 = r.get(7)?;
    Ok(ChatTurnRow {
        id: r.get(0)?,
        thread_id: r.get(1)?,
        seq: u32::try_from(seq).unwrap_or(0),
        ask: r.get(3)?,
        mentions_json: r.get(4)?,
        agent: r.get(5)?,
        model: r.get(6)?,
        latency_ms: u64::try_from(latency_ms).unwrap_or(0),
        reply: r.get(8)?,
        actions_json: r.get(9)?,
        skipped_json: r.get(10)?,
        questions_json: r.get(11)?,
        preview_master_id: r.get(12)?,
        created_at: r.get(13)?,
        updated_at: r.get(14)?,
    })
}

fn round_by_id(conn: &Connection, id: &str) -> Result<Option<Round>, StoreError> {
    let row = conn
        .query_row(
            &format!("SELECT {ROUND_COLUMNS} FROM rounds WHERE id = ?1"),
            [id],
            RawRound::from_row,
        )
        .optional()?;
    row.map(RawRound::parse).transpose()
}

struct RawApplication {
    a: Application,
    status: String,
}

impl RawApplication {
    fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            a: Application {
                id: r.get(0)?,
                posting_id: r.get(1)?,
                analysis_id: r.get(2)?,
                date: r.get(3)?,
                company: r.get(4)?,
                role: r.get(5)?,
                url: r.get(6)?,
                status: AppStatus::Saved,
                now: r.get(8)?,
                projected: r.get(9)?,
                on_file: r.get(10)?,
                resume_path: r.get(11)?,
                cover_path: r.get(12)?,
                notes: r.get(13)?,
                updated_at: r.get(14)?,
            },
            status: r.get(7)?,
        })
    }

    fn parse(self) -> Result<Application, StoreError> {
        let status = serde_json::from_value(serde_json::Value::String(self.status))?;
        Ok(Application { status, ..self.a })
    }
}

/// Upserts the application and logs its status when the row is new or its status changed. Run it in a transaction.
fn insert_application(conn: &Connection, a: &Application) -> Result<(), StoreError> {
    let at = now();
    let was = stored_status(conn, &a.id)?;
    conn.execute(
        "INSERT INTO applications (id, posting_id, analysis_id, date, company, role, url, status, now, projected,
             on_file, resume_path, cover_path, notes, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15)
         ON CONFLICT (id) DO UPDATE SET posting_id = excluded.posting_id, analysis_id = excluded.analysis_id,
             date = excluded.date, company = excluded.company, role = excluded.role, url = excluded.url,
             status = excluded.status, now = excluded.now, projected = excluded.projected,
             on_file = excluded.on_file, resume_path = excluded.resume_path, cover_path = excluded.cover_path,
             notes = excluded.notes, updated_at = excluded.updated_at",
        params![
            a.id,
            a.posting_id,
            a.analysis_id,
            a.date,
            a.company,
            a.role,
            a.url,
            a.status.as_str(),
            a.now,
            a.projected,
            a.on_file,
            a.resume_path,
            a.cover_path,
            a.notes,
            at
        ],
    )?;
    if was.as_deref() != Some(a.status.as_str()) {
        log_status(conn, &a.id, a.status, &at)?;
    }
    Ok(())
}

/// The application's stored status name; `None` when there is no such application.
fn stored_status(conn: &Connection, id: &str) -> Result<Option<String>, StoreError> {
    Ok(conn
        .query_row("SELECT status FROM applications WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?)
}

fn log_status(conn: &Connection, id: &str, status: AppStatus, at: &str) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO status_changes (application_id, status, at) VALUES (?1, ?2, ?3)",
        params![id, status.as_str(), at],
    )?;
    Ok(())
}

/// The analysis's draft cursor; errors when there is no such analysis.
fn draft_cursor(conn: &Connection, analysis_id: &str) -> Result<i64, StoreError> {
    conn.query_row(
        "SELECT cursor FROM analyses WHERE id = ?1",
        [analysis_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| not_found("analysis", analysis_id))
}

fn read_draft(conn: &Connection, analysis_id: &str) -> Result<DraftLog, StoreError> {
    let cursor: i64 = conn
        .query_row(
            "SELECT cursor FROM analyses WHERE id = ?1",
            [analysis_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    let mut stmt =
        conn.prepare_cached("SELECT json FROM draft_events WHERE analysis_id = ?1 ORDER BY seq")?;
    let jsons = stmt
        .query_map([analysis_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let events = jsons
        .iter()
        .map(|j| from_json(j))
        .collect::<Result<Vec<DraftEvent>, _>>()?;
    let cursor = usize::try_from(cursor).unwrap_or(0).min(events.len());
    Ok(DraftLog { events, cursor })
}

fn origin_name(origin: Origin) -> &'static str {
    match origin {
        Origin::Suggested => "suggested",
        Origin::Yours => "yours",
    }
}

/// The `pct`th percentile of `sorted` (ascending, not empty), nearest-rank: the value at rank ⌈pct·n/100⌉.
fn nearest_rank(sorted: &[u64], pct: usize) -> u64 {
    let rank = (pct * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::MasterOnly => "master-only",
        Mode::BankAware => "bank-aware",
    }
}

fn from_json<T: DeserializeOwned>(json: &str) -> Result<T, StoreError> {
    Ok(serde_json::from_str(json)?)
}

fn not_found(what: &'static str, id: &str) -> StoreError {
    StoreError::NotFound {
        what,
        id: id.to_owned(),
    }
}

fn to_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn new_id() -> String {
    Uuid::new_v4().to_string()
}

/// Now as RFC 3339 UTC with microseconds (`2026-10-12T14:03:05.123456Z`): fixed width, so the text sorts by time.
/// Strictly increasing within the process, so "most recent" orderings never tie.
fn now() -> String {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as u64);
    let prev = LAST
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            Some(clock.max(last + 1))
        })
        .unwrap_or(0);
    let micros = clock.max(prev + 1);
    rfc3339(micros)
}

/// RFC 3339 UTC for microseconds since the Unix epoch.
fn rfc3339(micros: u64) -> String {
    let secs = (micros / 1_000_000) as i64;
    let (days, day_secs) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}Z",
        day_secs / 3600,
        day_secs / 60 % 60,
        day_secs % 60,
        micros % 1_000_000
    )
}
