//! Deterministic JSON projection (`Store -> RepoSnapshot`), validation (including direct human edits), and
//! transactional ingestion (`RepoSnapshot -> Store`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use resume_core::bank::BANK_SCHEMA;
use resume_core::salary::Salary;
use resume_core::story::Story;
use resume_core::{Bank, Master, Posting, Requirements, Resume, resolve};
use resume_store::{LogoSource, Rev, Store, company_key};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{RepoSnapshot, SyncError};

/// Current repository snapshot format version (`gliide.json`).
pub const FORMAT_VERSION: u32 = 1;

/// Largest company logo synced to GitHub (matches `MAX_SVG` / `MAX_LOGO_BYTES`).
const MAX_SYNCED_LOGO_BYTES: usize = 512 * 1024;

const REPO_README: &str = r#"# gliide data

This private repository stores your synced [gliide](https://github.com/bubb4rd/gliide) career data.

> **Keep this repository private.** It holds your resume content, contact details, applications, and interview notes.

## Layout

- `bank.json` — Your experience bank (safe to edit by hand; validated on pull).
- `masters/<id>.json` — Master resume selections referencing `bank.json` (safe to edit by hand).
- `stories/<id>.json` — Interview stories (safe to edit by hand).
- `applications/<id>.json` — Applications, status history, interview rounds, preps, debriefs, and sent resume snapshots.
- `postings/<id>.json` — Saved job postings (and their extracted requirements) referenced by applications or drafts.
- `analyses/<id>.json` — Tailoring analyses, draft decision logs, and cover letters.
- `logos/` — Referenced company logos (`logos/<key>.png` or `.svg`) and `logos/index.json` metadata.
- `practice/<id>.json` — Standalone story practice tellings.
- `digs/<id>.json` — Dig interview answers backing your stories.
- `revisions/` — Immutable historical bank and master revisions referenced by analyses.
- `settings.json` — Portable preferences only (machine paths, local folders, and API tokens stay local).
"#;

/// Controls how [`import`] handles local synced records not present in the incoming snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Insert or update all records from the snapshot, leaving unreferenced local records intact.
    Upsert,
    /// Replace all synced tables with the snapshot while preserving local-only tables (`feed`, unreferenced feed
    /// logos, `places`, `notified`, `usage`, `bench_runs`, `change_outcomes`, `digs`, chats) and machine-local
    /// fields (`applications.resume_path`, `applications.cover_path`, local settings).
    Replace,
}

/// Which categories of a remote snapshot to bring onto this device during selective restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSelection {
    /// Experience bank, master resumes, interview stories, dig answers, and standalone story practice.
    pub experience: bool,
    /// Applications, status history, rounds, debriefs, live runs, round practice, saved postings, and analyses.
    pub applications: bool,
    /// Portable preferences (theme, backdrop, routes, suggestions mode, feed filters, and watchlist).
    pub preferences: bool,
}

impl ImportSelection {
    pub const fn all() -> Self {
        Self {
            experience: true,
            applications: true,
            preferences: true,
        }
    }

    pub const fn is_all(&self) -> bool {
        self.experience && self.applications && self.preferences
    }

    pub const fn is_empty(&self) -> bool {
        !self.experience && !self.applications && !self.preferences
    }
}

impl Default for ImportSelection {
    fn default() -> Self {
        Self::all()
    }
}

/// Human-friendly preview of a validated remote backup snapshot (for the Split Connect manifest pane).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub has_bank: bool,
    pub owner_name: Option<String>,
    pub entries: usize,
    pub bullets: usize,
    pub master_titles: Vec<String>,
    pub stories: usize,
    pub applications: usize,
    pub rounds: usize,
    pub debriefs: usize,
    pub has_preferences: bool,
}

/// Summary of records imported into a [`Store`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    pub has_bank: bool,
    pub masters: usize,
    pub stories: usize,
    pub applications: usize,
    pub rounds: usize,
    pub debriefs: usize,
    pub preps: usize,
    pub postings: usize,
    pub requirements: usize,
    pub analyses: usize,
    pub practice: usize,
    pub dig_answers: usize,
    pub historical_revisions: usize,
    pub logos: usize,
}

/// Synced logo metadata stored at `logos/index.json` alongside raw image blobs (`logos/<key>.png` or `.svg`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoIndex {
    /// Synced company logos keyed by company key (all user-set logos plus fetched logos for synced companies).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub logos: BTreeMap<String, LogoMeta>,
    /// Companies whose fetched logo the user explicitly removed (`key -> removed_at`), so other devices never
    /// re-fetch the wrong logo.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<String, String>,
}

/// Metadata for one synced logo file inside `logos/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoMeta {
    pub file: String,
    pub media_type: String,
    pub source: LogoSource,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
struct SyncedLogo {
    meta: LogoMeta,
    bytes: Vec<u8>,
}

/// Repository manifest stored at `gliide.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
}

/// Portable allowlisted settings stored at `settings.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PortableSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_templates: Option<Value>,
}

/// Explicit representation of `postings.salary` so SQL `NULL` (unset) and JSON `null` (removed) round-trip distinctly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum SalaryOverride {
    Removed,
    Set { value: Salary },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct RequirementsBundle {
    id: String,
    key: String,
    model: String,
    requirements: Requirements,
    latency_ms: i64,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct PostingBundle {
    id: String,
    hash: String,
    posting: Posting,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    your_salary: Option<SalaryOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    your_url: Option<String>,
    created_at: String,
    updated_at: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    requirements: Vec<RequirementsBundle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DraftEventBundle {
    id: String,
    seq: i64,
    event: Value,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CoverBundle {
    id: String,
    greeting: String,
    paragraphs: Vec<String>,
    closing: String,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct AnalysisBundle {
    id: String,
    posting_id: String,
    bank_rev: String,
    master_id: String,
    master_rev: String,
    mode: String,
    key: String,
    model: String,
    agent: String,
    suggestions: Value,
    latency_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projected: Option<f64>,
    cursor: i64,
    created_at: String,
    opened_at: String,
    updated_at: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    draft_events: Vec<DraftEventBundle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cover: Option<CoverBundle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct StatusChangeBundle {
    status: String,
    at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DebriefBundle {
    debrief: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    read: Option<Value>,
    at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct PracticeBundle {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    round_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    story_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    live_id: Option<String>,
    question: String,
    asked: String,
    answer: String,
    feedback: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spoken_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spoken_words: Option<i64>,
    at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LiveTurnBundle {
    seq: i64,
    question: String,
    kind: String,
    asked: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answer: Option<String>,
    skipped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spoken_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spoken_words: Option<i64>,
    at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct LiveRunBundle {
    id: String,
    started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_ms: Option<i64>,
    questions: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    turns: Vec<LiveTurnBundle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct PrepBundle {
    key: String,
    prep: Value,
    model: String,
    at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct RoundBundle {
    id: String,
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    starts_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    minutes: Option<i64>,
    with_whom: String,
    place: String,
    notes: String,
    state: String,
    created_at: String,
    updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    debrief: Option<DebriefBundle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    preps: Vec<PrepBundle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    live_runs: Vec<LiveRunBundle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    practice: Vec<PracticeBundle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ApplicationBundle {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    posting_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    analysis_id: Option<String>,
    date: String,
    company: String,
    role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    now: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projected: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    on_file: Option<f64>,
    notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sent: Option<Resume>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sent_template: Option<String>,
    created_at: String,
    updated_at: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    status_changes: Vec<StatusChangeBundle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rounds: Vec<RoundBundle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DigAnswersBundle {
    id: String,
    entry: String,
    answers: Value,
    at: String,
}

/// A fully parsed and validated repository snapshot ready to ingest into SQLite.
#[derive(Debug, Clone)]
pub struct ParsedSnapshot {
    pub manifest: Manifest,
    pub bank: Option<Bank>,
    pub masters: BTreeMap<String, Master>,
    pub bank_revs: BTreeMap<String, Bank>,
    pub master_revs: BTreeMap<(String, String), Master>,
    pub stories: BTreeMap<String, Story>,
    postings: BTreeMap<String, PostingBundle>,
    analyses: BTreeMap<String, AnalysisBundle>,
    applications: BTreeMap<String, ApplicationBundle>,
    standalone_practice: BTreeMap<String, PracticeBundle>,
    dig_answers: BTreeMap<String, DigAnswersBundle>,
    has_logo_index: bool,
    logos: BTreeMap<String, SyncedLogo>,
    removed_logos: BTreeMap<String, String>,
    pub settings: Option<PortableSettings>,
}

impl ParsedSnapshot {
    /// Summarizes the validated snapshot for preview before hydrating a device.
    pub fn manifest_summary(&self) -> BackupManifest {
        let (has_bank, owner_name, entries, bullets) = match &self.bank {
            Some(bank) => {
                let entries = bank.sections.iter().map(|s| s.entries.len()).sum();
                let bullets = bank
                    .sections
                    .iter()
                    .flat_map(|s| &s.entries)
                    .map(|e| e.bullets.len())
                    .sum();
                let name = bank.name.trim();
                (
                    true,
                    (!name.is_empty()).then(|| name.to_owned()),
                    entries,
                    bullets,
                )
            }
            None => (false, None, 0, 0),
        };
        let master_titles = self
            .masters
            .values()
            .map(|m| m.title.clone())
            .collect();
        let rounds: usize = self.applications.values().map(|a| a.rounds.len()).sum();
        let debriefs: usize = self
            .applications
            .values()
            .flat_map(|a| &a.rounds)
            .filter(|r| r.debrief.is_some())
            .count();
        let has_preferences = self
            .settings
            .as_ref()
            .is_some_and(|s| s.settings.is_some() || s.feed.is_some() || s.custom_templates.is_some());
        BackupManifest {
            has_bank,
            owner_name,
            entries,
            bullets,
            master_titles,
            stories: self.stories.len(),
            applications: self.applications.len(),
            rounds,
            debriefs,
            has_preferences,
        }
    }
}

/// Lowercase hex SHA-256 of `bytes`.
pub fn content_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Serializes `value` as deterministic, pretty-printed UTF-8 JSON with recursively sorted object keys and a trailing
/// newline.
pub fn to_canonical_json<T: Serialize>(value: &T) -> Result<Vec<u8>, SyncError> {
    let val = serde_json::to_value(value)?;
    let sorted = sort_value(val);
    let mut text = serde_json::to_string_pretty(&sorted)?;
    text.push('\n');
    Ok(text.into_bytes())
}

fn sort_value(v: Value) -> Value {
    match v {
        Value::Object(map) => {
            let sorted: BTreeMap<String, Value> =
                map.into_iter().map(|(k, v)| (k, sort_value(v))).collect();
            let mut out = Map::with_capacity(sorted.len());
            for (k, v) in sorted {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(sort_value).collect()),
        other => other,
    }
}

/// Projects all canonical, portable data from `store` into a deterministic [`RepoSnapshot`].
pub fn export(store: &Store) -> Result<RepoSnapshot, SyncError> {
    let conn = store.conn();
    let mut snap = RepoSnapshot::new();

    snap.insert("README.md".to_owned(), REPO_README.as_bytes().to_vec());
    snap.insert(
        "gliide.json".to_owned(),
        to_canonical_json(&Manifest {
            format: FORMAT_VERSION,
        })?,
    );

    // 1. Current bank.
    let mut current_bank_hash: Option<String> = None;
    if let Some((rev, bank)) = store.bank()? {
        current_bank_hash = Some(rev.0);
        snap.insert("bank.json".to_owned(), to_canonical_json(&bank)?);
    }

    // 2. Current masters.
    let mut current_master_hashes: HashMap<String, String> = HashMap::new();
    for (rev, master) in store.masters()? {
        current_master_hashes.insert(master.id.clone(), rev.0);
        snap.insert(
            format!("masters/{}.json", master.id),
            to_canonical_json(&master)?,
        );
    }

    // 3. Stories.
    for story in store.stories()? {
        snap.insert(
            format!("stories/{}.json", story.id),
            to_canonical_json(&story)?,
        );
    }

    // 4. Applications (with status_changes, rounds, preps, debriefs, live_runs/turns, round practice).
    let mut referenced_postings: BTreeSet<String> = BTreeSet::new();
    let mut referenced_analyses: BTreeSet<String> = BTreeSet::new();
    let mut referenced_companies: BTreeSet<String> = BTreeSet::new();

    for app in read_applications(conn)? {
        if let Some(pid) = &app.posting_id {
            referenced_postings.insert(pid.clone());
        }
        if let Some(aid) = &app.analysis_id {
            referenced_analyses.insert(aid.clone());
        }
        let ck = company_key(&app.company);
        if !ck.is_empty() {
            referenced_companies.insert(ck);
        }
        snap.insert(
            format!("applications/{}.json", app.id),
            to_canonical_json(&app)?,
        );
    }

    // 5. Postings (with extracted requirements): export everything except untouched feed postings (unless referenced
    // by an application).
    let unopened_feed = store.feed_unopened_postings()?;
    let mut synced_postings: BTreeSet<String> = BTreeSet::new();
    for posting in read_postings(conn)? {
        if unopened_feed.contains(&posting.id) && !referenced_postings.contains(&posting.id) {
            continue;
        }
        if let Some(company) = posting.posting.company.as_deref() {
            let ck = company_key(company);
            if !ck.is_empty() {
                referenced_companies.insert(ck);
            }
        }
        for req in &posting.requirements {
            let ck = company_key(&req.requirements.company);
            if !ck.is_empty() {
                referenced_companies.insert(ck);
            }
        }
        synced_postings.insert(posting.id.clone());
        snap.insert(
            format!("postings/{}.json", posting.id),
            to_canonical_json(&posting)?,
        );
    }

    // 6. Analyses (with draft_events & covers) for synced postings or referenced by applications.
    let mut needed_bank_revs: BTreeSet<String> = BTreeSet::new();
    let mut needed_master_revs: BTreeSet<(String, String)> = BTreeSet::new();

    for analysis in read_analyses(conn)? {
        if !synced_postings.contains(&analysis.posting_id)
            && !referenced_analyses.contains(&analysis.id)
        {
            continue;
        }
        if current_bank_hash.as_deref() != Some(analysis.bank_rev.as_str()) {
            needed_bank_revs.insert(analysis.bank_rev.clone());
        }
        if current_master_hashes
            .get(&analysis.master_id)
            .map(String::as_str)
            != Some(analysis.master_rev.as_str())
        {
            needed_master_revs.insert((analysis.master_id.clone(), analysis.master_rev.clone()));
        }
        snap.insert(
            format!("analyses/{}.json", analysis.id),
            to_canonical_json(&analysis)?,
        );
    }

    // 7. Historical bank and master revisions referenced by synced analyses.
    for hash in needed_bank_revs {
        if let Some(bank) = store.bank_at(&Rev(hash.clone()))? {
            snap.insert(
                format!("revisions/bank/{hash}.json"),
                to_canonical_json(&bank)?,
            );
        }
    }
    for (master_id, hash) in needed_master_revs {
        if let Some(master) = store.master_at(&master_id, &Rev(hash.clone()))? {
            snap.insert(
                format!("revisions/masters/{master_id}/{hash}.json"),
                to_canonical_json(&master)?,
            );
        }
    }

    // 8. Standalone story practice (`round_id IS NULL`).
    for practice in read_standalone_practice(conn)? {
        snap.insert(
            format!("practice/{}.json", practice.id),
            to_canonical_json(&practice)?,
        );
    }

    // 9. Dig answers (grounding sources for stories).
    for dig in read_dig_answers(conn)? {
        snap.insert(format!("digs/{}.json", dig.id), to_canonical_json(&dig)?);
    }

    // 10. Portable settings (explicit allowlist only).
    let portable = export_portable_settings(conn)?;
    if portable.settings.is_some() || portable.feed.is_some() || portable.custom_templates.is_some() {
        snap.insert("settings.json".to_owned(), to_canonical_json(&portable)?);
    }

    // 11. Company logos: all user-set logos (`yours`) plus fetched logos referenced by synced postings/applications,
    // plus `removed` tombstones so deleted bad logos stay suppressed across devices.
    let mut logo_index = LogoIndex::default();
    for (key, bytes, media_type, source, updated_at) in read_companies(conn)? {
        let should_sync = source == LogoSource::Yours || referenced_companies.contains(&key);
        if !should_sync
            || !is_valid_company_key(&key)
            || bytes.is_empty()
            || bytes.len() > MAX_SYNCED_LOGO_BYTES
        {
            continue;
        }
        let Some(ext) = logo_extension(&media_type) else {
            continue;
        };
        let file = format!("{key}.{ext}");
        snap.insert(format!("logos/{file}"), bytes);
        logo_index.logos.insert(
            key,
            LogoMeta {
                file,
                media_type,
                source,
                updated_at,
            },
        );
    }
    for (key, tried_at) in read_removed_logo_lookups(conn)? {
        if is_valid_company_key(&key) && !logo_index.logos.contains_key(&key) {
            logo_index.removed.insert(key, tried_at);
        }
    }
    snap.insert(
        "logos/index.json".to_owned(),
        to_canonical_json(&logo_index)?,
    );

    Ok(snap)
}

/// Parses and validates every synced file in `snapshot` before any SQLite write occurs.
pub fn validate_snapshot(snapshot: &RepoSnapshot) -> Result<ParsedSnapshot, SyncError> {
    let manifest: Manifest = match snapshot.get("gliide.json") {
        Some(bytes) => parse_json("gliide.json", bytes)?,
        None => Manifest {
            format: FORMAT_VERSION,
        },
    };
    if manifest.format == 0 || manifest.format > FORMAT_VERSION {
        return Err(SyncError::UnsupportedFormat {
            found: manifest.format,
            supported: FORMAT_VERSION,
        });
    }

    let bank: Option<Bank> = match snapshot.get("bank.json") {
        Some(bytes) => {
            let b: Bank = parse_json("bank.json", bytes)?;
            validate_bank("bank.json", &b)?;
            Some(b)
        }
        None => None,
    };

    let mut masters = BTreeMap::new();
    let mut bank_revs = BTreeMap::new();
    let mut master_revs = BTreeMap::new();
    let mut stories = BTreeMap::new();
    let mut postings = BTreeMap::new();
    let mut analyses = BTreeMap::new();
    let mut applications = BTreeMap::new();
    let mut standalone_practice = BTreeMap::new();
    let mut dig_answers = BTreeMap::new();
    let mut has_logo_index = false;
    let mut logos = BTreeMap::new();
    let mut removed_logos = BTreeMap::new();
    let mut settings = None;

    if let Some(bytes) = snapshot.get("logos/index.json") {
        has_logo_index = true;
        let index: LogoIndex = parse_json("logos/index.json", bytes)?;
        for (key, meta) in index.logos {
            if !is_valid_company_key(&key) {
                return Err(validation(
                    "logos/index.json",
                    format!("invalid company logo key `{key}`"),
                ));
            }
            let Some(ext) = logo_extension(&meta.media_type) else {
                return Err(validation(
                    "logos/index.json",
                    format!(
                        "unsupported media type `{}` for logo `{key}`",
                        meta.media_type
                    ),
                ));
            };
            let expected_file = format!("{key}.{ext}");
            if meta.file != expected_file {
                return Err(validation(
                    "logos/index.json",
                    format!(
                        "logo `{key}` file `{}` must be `{expected_file}`",
                        meta.file
                    ),
                ));
            }
            let blob_path = format!("logos/{}", meta.file);
            let Some(blob) = snapshot.get(&blob_path) else {
                return Err(validation(
                    &blob_path,
                    "logo file referenced by `logos/index.json` is missing",
                ));
            };
            if blob.is_empty() {
                return Err(validation(&blob_path, "logo file is empty"));
            }
            if blob.len() > MAX_SYNCED_LOGO_BYTES {
                return Err(validation(
                    &blob_path,
                    format!(
                        "logo file is {} bytes (max {MAX_SYNCED_LOGO_BYTES})",
                        blob.len()
                    ),
                ));
            }
            logos.insert(
                key,
                SyncedLogo {
                    meta,
                    bytes: blob.clone(),
                },
            );
        }
        for (key, tried_at) in index.removed {
            if !is_valid_company_key(&key) {
                return Err(validation(
                    "logos/index.json",
                    format!("invalid removed logo key `{key}`"),
                ));
            }
            removed_logos.insert(key, tried_at);
        }
    }

    for (path, bytes) in snapshot {
        if path == "README.md"
            || path == "gliide.json"
            || path == "bank.json"
            || path.starts_with("logos/")
        {
            continue;
        }
        if path == "settings.json" {
            let parsed: PortableSettings = parse_json(path, bytes)?;
            settings = Some(PortableSettings {
                settings: parsed.settings.and_then(|v| filter_app_settings(&v)),
                feed: parsed.feed.and_then(|v| filter_feed_settings(&v)),
                custom_templates: parsed.custom_templates.filter(Value::is_array),
            });
            continue;
        }
        if let Some(stem) = strip_dir_json(path, "masters/") {
            let master: Master = parse_json(path, bytes)?;
            validate_master(path, stem, &master, bank.as_ref())?;
            masters.insert(master.id.clone(), master);
            continue;
        }
        if let Some(stem) = strip_dir_json(path, "stories/") {
            let story: Story = parse_json(path, bytes)?;
            if story.id != stem {
                return Err(validation(
                    path,
                    format!("story id `{}` does not match filename `{stem}`", story.id),
                ));
            }
            stories.insert(story.id.clone(), story);
            continue;
        }
        if let Some(stem) = strip_dir_json(path, "postings/") {
            let bundle: PostingBundle = parse_json(path, bytes)?;
            if bundle.id != stem {
                return Err(validation(
                    path,
                    format!(
                        "posting id `{}` does not match filename `{stem}`",
                        bundle.id
                    ),
                ));
            }
            postings.insert(bundle.id.clone(), bundle);
            continue;
        }
        if let Some(stem) = strip_dir_json(path, "analyses/") {
            let bundle: AnalysisBundle = parse_json(path, bytes)?;
            if bundle.id != stem {
                return Err(validation(
                    path,
                    format!(
                        "analysis id `{}` does not match filename `{stem}`",
                        bundle.id
                    ),
                ));
            }
            analyses.insert(bundle.id.clone(), bundle);
            continue;
        }
        if let Some(stem) = strip_dir_json(path, "applications/") {
            let bundle: ApplicationBundle = parse_json(path, bytes)?;
            if bundle.id != stem {
                return Err(validation(
                    path,
                    format!(
                        "application id `{}` does not match filename `{stem}`",
                        bundle.id
                    ),
                ));
            }
            applications.insert(bundle.id.clone(), bundle);
            continue;
        }
        if let Some(stem) = strip_dir_json(path, "practice/") {
            let bundle: PracticeBundle = parse_json(path, bytes)?;
            if bundle.id != stem {
                return Err(validation(
                    path,
                    format!(
                        "practice id `{}` does not match filename `{stem}`",
                        bundle.id
                    ),
                ));
            }
            standalone_practice.insert(bundle.id.clone(), bundle);
            continue;
        }
        if let Some(stem) = strip_dir_json(path, "digs/") {
            let bundle: DigAnswersBundle = parse_json(path, bytes)?;
            if bundle.id != stem {
                return Err(validation(
                    path,
                    format!(
                        "dig_answers id `{}` does not match filename `{stem}`",
                        bundle.id
                    ),
                ));
            }
            dig_answers.insert(bundle.id.clone(), bundle);
            continue;
        }
        if let Some(hash) = strip_dir_json(path, "revisions/bank/") {
            let b: Bank = parse_json(path, bytes)?;
            validate_bank(path, &b)?;
            let actual = Rev::of(&b)?.0;
            if actual != hash {
                return Err(validation(
                    path,
                    format!("bank revision hash `{actual}` does not match filename `{hash}`"),
                ));
            }
            bank_revs.insert(actual, b);
            continue;
        }
        if let Some(rest) = path.strip_prefix("revisions/masters/")
            && let Some((master_id, file)) = rest.split_once('/')
            && let Some(hash) = file.strip_suffix(".json")
            && !file.contains('/')
        {
            let m: Master = parse_json(path, bytes)?;
            if m.id != master_id {
                return Err(validation(
                    path,
                    format!("master id `{}` does not match folder `{master_id}`", m.id),
                ));
            }
            let actual = Rev::of(&m)?.0;
            if actual != hash {
                return Err(validation(
                    path,
                    format!("master revision hash `{actual}` does not match filename `{hash}`"),
                ));
            }
            master_revs.insert((master_id.to_owned(), actual), m);
            continue;
        }
    }

    Ok(ParsedSnapshot {
        manifest,
        bank,
        masters,
        bank_revs,
        master_revs,
        stories,
        postings,
        analyses,
        applications,
        standalone_practice,
        dig_answers,
        has_logo_index,
        logos,
        removed_logos,
        settings,
    })
}

/// Validates `snapshot` and imports it into `store` in a single SQLite transaction.
pub fn import(
    store: &Store,
    snapshot: &RepoSnapshot,
    mode: ImportMode,
) -> Result<ImportReport, SyncError> {
    import_selected(store, snapshot, mode, ImportSelection::all())
}

/// Validates `snapshot` and imports only the categories enabled in `selection` in a single SQLite transaction.
pub fn import_selected(
    store: &Store,
    snapshot: &RepoSnapshot,
    mode: ImportMode,
    selection: ImportSelection,
) -> Result<ImportReport, SyncError> {
    let parsed = validate_snapshot(snapshot)?;
    if selection.is_empty() {
        return Ok(ImportReport::default());
    }
    let conn = store.conn();
    let now = now_rfc3339();
    let tx = conn.unchecked_transaction()?;

    // Snapshot existing local-only file paths on applications so they survive both Upsert and Replace.
    let local_app_paths = read_local_app_paths(&tx)?;

    if mode == ImportMode::Replace {
        if selection.experience && selection.applications {
            clear_synced_tables(&tx)?;
        } else {
            if selection.applications {
                clear_application_tables(&tx)?;
            }
            if selection.experience {
                clear_experience_tables(&tx)?;
            }
        }
    }

    let mut report = ImportReport::default();

    if selection.experience {
        // 1. Historical bank revisions (non-current).
        for (hash, bank) in &parsed.bank_revs {
            insert_bank_rev(&tx, hash, bank, false, &now)?;
            report.historical_revisions += 1;
        }

        // 2. Current bank.
        if let Some(bank) = &parsed.bank {
            let hash = Rev::of(bank)?.0;
            insert_bank_rev(&tx, &hash, bank, true, &now)?;
            report.has_bank = true;
        }

        // 3. Current masters.
        for master in parsed.masters.values() {
            let hash = Rev::of(master)?.0;
            upsert_master(&tx, master, &hash, &now)?;
            report.masters += 1;
        }

        // 4. Historical master revisions.
        for ((master_id, hash), master) in &parsed.master_revs {
            // Ensure a master row exists so the FK `master_revs.master_id -> masters.id` holds even if the current
            // master was omitted or renamed.
            let exists: bool = tx
                .query_row(
                    "SELECT 1 FROM masters WHERE id = ?1",
                    params![master_id],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if !exists {
                upsert_master(&tx, master, hash, &now)?;
            }
            insert_master_rev(&tx, master_id, hash, master, &now)?;
            report.historical_revisions += 1;
        }
    }

    if selection.applications {
        // 5. Postings (and their extracted requirements).
        let mut referenced_companies: HashSet<String> = HashSet::new();
        for p in parsed.postings.values() {
            upsert_posting(&tx, p)?;
            report.postings += 1;
            report.requirements += p.requirements.len();
            if let Some(company) = p.posting.company.as_deref() {
                let ck = company_key(company);
                if !ck.is_empty() {
                    referenced_companies.insert(ck);
                }
            }
            for r in &p.requirements {
                let ck = company_key(&r.requirements.company);
                if !ck.is_empty() {
                    referenced_companies.insert(ck);
                }
            }
        }

        // 6. Analyses + draft_events + covers (only when referenced bank_rev & master_rev exist in SQLite).
        let mut imported_analyses: HashSet<String> = HashSet::new();
        for a in parsed.analyses.values() {
            if !analysis_revs_present(&tx, &a.bank_rev, &a.master_id, &a.master_rev)? {
                continue;
            }
            upsert_analysis(&tx, a)?;
            imported_analyses.insert(a.id.clone());
            report.analyses += 1;
        }

        // 7. Applications + status_changes + rounds + preps + debriefs + live_runs/turns + round practice.
        for app in parsed.applications.values() {
            let local_paths = local_app_paths.get(&app.id);
            let mut app_to_save = app.clone();
            if let Some(aid) = &app_to_save.analysis_id
                && !imported_analyses.contains(aid)
                && !analysis_exists(&tx, aid)?
            {
                app_to_save.analysis_id = None;
            }
            let ck = company_key(&app_to_save.company);
            if !ck.is_empty() {
                referenced_companies.insert(ck);
            }
            upsert_application(&tx, &app_to_save, local_paths)?;
            report.applications += 1;
            report.rounds += app_to_save.rounds.len();
            for r in &app_to_save.rounds {
                if r.debrief.is_some() {
                    report.debriefs += 1;
                }
                report.preps += r.preps.len();
                report.practice += r.practice.len();
            }
        }

        // 7b. Synced company logos and `removed` tombstones (preserving unrelated local feed logos).
        if parsed.has_logo_index {
            if mode == ImportMode::Replace {
                prune_synced_logos(&tx, &referenced_companies, &parsed.logos, &parsed.removed_logos)?;
            }
            for (key, synced) in &parsed.logos {
                upsert_synced_logo(&tx, key, synced, mode)?;
                report.logos += 1;
            }
            for (key, tried_at) in &parsed.removed_logos {
                apply_removed_logo(&tx, key, tried_at)?;
            }
        }
    }

    if selection.experience {
        // 8. Standalone story practice (`round_id IS NULL`).
        for p in parsed.standalone_practice.values() {
            upsert_practice(&tx, p)?;
            report.practice += 1;
        }

        // 9. Stories.
        for story in parsed.stories.values() {
            let json = serde_json::to_string(story)?;
            tx.execute(
                "INSERT INTO stories (id, json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at",
                params![story.id, json, story.updated_at],
            )?;
            report.stories += 1;
        }

        // 10. Dig answers.
        for dig in parsed.dig_answers.values() {
            let json = serde_json::to_string(&dig.answers)?;
            tx.execute(
                "INSERT INTO dig_answers (id, entry, json, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET entry = excluded.entry, json = excluded.json, at = excluded.at",
                params![dig.id, dig.entry, json, dig.at],
            )?;
            report.dig_answers += 1;
        }
    }

    // 11. Portable settings merged onto any existing local settings so local paths/tokens stay untouched.
    if selection.preferences
        && let Some(portable) = &parsed.settings
    {
        import_portable_settings(&tx, portable, &now)?;
    }

    tx.commit()?;
    Ok(report)
}

// --- Validation helpers ---

fn validation(path: &str, message: impl Into<String>) -> SyncError {
    SyncError::Validation {
        path: path.to_owned(),
        message: message.into(),
    }
}

fn parse_json<T: for<'de> Deserialize<'de>>(path: &str, bytes: &[u8]) -> Result<T, SyncError> {
    serde_json::from_slice(bytes).map_err(|e| validation(path, format!("invalid JSON: {e}")))
}

fn strip_dir_json<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(prefix)?;
    if rest.contains('/') {
        return None;
    }
    rest.strip_suffix(".json")
}

pub(crate) fn is_valid_company_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 200
        && !key.contains('/')
        && !key.contains('\\')
        && !key.contains("..")
        && key
            .chars()
            .all(|c| (c.is_alphanumeric() && !c.is_uppercase()) || c == '_')
}

pub(crate) fn logo_extension(media_type: &str) -> Option<&'static str> {
    match media_type {
        "image/png" => Some("png"),
        "image/svg+xml" => Some("svg"),
        "image/webp" => Some("webp"),
        "image/jpeg" => Some("jpg"),
        _ => None,
    }
}

fn validate_bank(path: &str, bank: &Bank) -> Result<(), SyncError> {
    if bank.schema != BANK_SCHEMA {
        return Err(validation(
            path,
            format!(
                "unsupported bank schema {} (expected {BANK_SCHEMA})",
                bank.schema
            ),
        ));
    }
    let mut section_ids = HashSet::new();
    let mut entry_ids = HashSet::new();
    let mut bullet_ids = HashSet::new();
    let mut fact_ids = HashSet::new();

    for section in &bank.sections {
        if section.id.trim().is_empty() {
            return Err(validation(path, "section has empty id"));
        }
        if !section_ids.insert(section.id.as_str()) {
            return Err(validation(
                path,
                format!("duplicate section id `{}`", section.id),
            ));
        }
        let mut group_ids = HashSet::new();
        for group in &section.groups {
            if group.id.trim().is_empty() {
                return Err(validation(
                    path,
                    format!("skills group in section `{}` has empty id", section.id),
                ));
            }
            if !group_ids.insert(group.id.as_str()) {
                return Err(validation(
                    path,
                    format!(
                        "duplicate skills group id `{}` in section `{}`",
                        group.id, section.id
                    ),
                ));
            }
        }
        for entry in &section.entries {
            if entry.id.trim().is_empty() {
                return Err(validation(
                    path,
                    format!("entry in section `{}` has empty id", section.id),
                ));
            }
            if !entry_ids.insert(entry.id.as_str()) {
                return Err(validation(
                    path,
                    format!("duplicate entry id `{}`", entry.id),
                ));
            }
            for bullet in &entry.bullets {
                if bullet.id.trim().is_empty() {
                    return Err(validation(
                        path,
                        format!("bullet in entry `{}` has empty id", entry.id),
                    ));
                }
                if !bullet_ids.insert(bullet.id.as_str()) {
                    return Err(validation(
                        path,
                        format!("duplicate bullet id `{}`", bullet.id),
                    ));
                }
            }
            for fact in &entry.facts {
                if fact.id.trim().is_empty() {
                    return Err(validation(
                        path,
                        format!("fact in entry `{}` has empty id", entry.id),
                    ));
                }
                if !fact_ids.insert(fact.id.as_str()) {
                    return Err(validation(
                        path,
                        format!("duplicate fact id `{}`", fact.id),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn validate_master(
    path: &str,
    stem: &str,
    master: &Master,
    bank: Option<&Bank>,
) -> Result<(), SyncError> {
    if master.id != stem {
        return Err(validation(
            path,
            format!("master id `{}` does not match filename `{stem}`", master.id),
        ));
    }
    if master.page_limit == 0 {
        return Err(validation(path, "master `pageLimit` must be at least 1"));
    }
    if let Some(bank) = bank {
        resolve(bank, master).map_err(|e| validation(path, e.to_string()))?;
    }
    Ok(())
}

// --- Settings allowlist ---

const APP_SETTINGS_ALLOWLIST: &[&str] = &["theme", "backdrop", "suggestionsFrom", "routes"];
const AGENT_SETTINGS_ALLOWLIST: &[&str] = &["enabled", "models"];
const FEED_SETTINGS_ALLOWLIST: &[&str] = &[
    "enabled",
    "master",
    "seniority",
    "employment",
    "category",
    "countries",
    "needsVisa",
    "includeClearance",
    "includeUnknownLocation",
    "dailyChecks",
    "threshold",
    "everyHours",
    "linkedin",
    "watchlist",
];

fn export_portable_settings(conn: &Connection) -> Result<PortableSettings, SyncError> {
    let raw_app = read_setting_value(conn, "settings")?;
    let raw_feed = read_setting_value(conn, "feed")?;
    let raw_templates = read_setting_value(conn, "custom_templates")?;
    Ok(PortableSettings {
        settings: raw_app.as_ref().and_then(filter_app_settings),
        feed: raw_feed.as_ref().and_then(filter_feed_settings),
        custom_templates: raw_templates.filter(|v| v.as_array().is_some_and(|a| !a.is_empty())),
    })
}

fn filter_app_settings(v: &Value) -> Option<Value> {
    let obj = v.as_object()?;
    let mut out = Map::new();
    for &key in APP_SETTINGS_ALLOWLIST {
        if let Some(val) = obj.get(key) {
            out.insert(key.to_owned(), val.clone());
        }
    }
    if let Some(agents) = obj.get("agents").and_then(Value::as_object) {
        let mut filtered_agents = Map::new();
        for (agent_name, agent_val) in agents {
            if let Some(agent_obj) = agent_val.as_object() {
                let mut filtered = Map::new();
                for &key in AGENT_SETTINGS_ALLOWLIST {
                    if let Some(val) = agent_obj.get(key) {
                        filtered.insert(key.to_owned(), val.clone());
                    }
                }
                if !filtered.is_empty() {
                    filtered_agents.insert(agent_name.clone(), Value::Object(filtered));
                }
            }
        }
        if !filtered_agents.is_empty() {
            out.insert("agents".to_owned(), Value::Object(filtered_agents));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

fn filter_feed_settings(v: &Value) -> Option<Value> {
    let obj = v.as_object()?;
    let mut out = Map::new();
    for &key in FEED_SETTINGS_ALLOWLIST {
        if let Some(val) = obj.get(key) {
            out.insert(key.to_owned(), val.clone());
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

fn import_portable_settings(
    conn: &Connection,
    portable: &PortableSettings,
    now: &str,
) -> Result<(), SyncError> {
    if let Some(incoming) = &portable.settings {
        let existing = read_setting_value(conn, "settings")?;
        let merged = merge_app_settings(existing, incoming);
        write_setting_value(conn, "settings", &merged, now)?;
    }
    if let Some(incoming) = &portable.feed {
        let existing = read_setting_value(conn, "feed")?;
        let merged = merge_shallow_object(existing, incoming);
        write_setting_value(conn, "feed", &merged, now)?;
    }
    if let Some(incoming) = &portable.custom_templates
        && incoming.is_array()
    {
        write_setting_value(conn, "custom_templates", incoming, now)?;
    }
    Ok(())
}

fn merge_app_settings(existing: Option<Value>, incoming: &Value) -> Value {
    let mut base = match existing {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    if let Some(inc) = incoming.as_object() {
        for &key in APP_SETTINGS_ALLOWLIST {
            if let Some(val) = inc.get(key) {
                base.insert(key.to_owned(), val.clone());
            }
        }
        if let Some(inc_agents) = inc.get("agents").and_then(Value::as_object) {
            let mut base_agents = match base.remove("agents") {
                Some(Value::Object(m)) => m,
                _ => Map::new(),
            };
            for (agent_name, inc_agent) in inc_agents {
                if let Some(inc_obj) = inc_agent.as_object() {
                    let mut agent_map = match base_agents.remove(agent_name) {
                        Some(Value::Object(m)) => m,
                        _ => Map::new(),
                    };
                    for &key in AGENT_SETTINGS_ALLOWLIST {
                        if let Some(val) = inc_obj.get(key) {
                            agent_map.insert(key.to_owned(), val.clone());
                        }
                    }
                    base_agents.insert(agent_name.clone(), Value::Object(agent_map));
                }
            }
            base.insert("agents".to_owned(), Value::Object(base_agents));
        }
    }
    Value::Object(base)
}

fn merge_shallow_object(existing: Option<Value>, incoming: &Value) -> Value {
    let mut base = match existing {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    if let Some(inc) = incoming.as_object() {
        for (k, v) in inc {
            base.insert(k.clone(), v.clone());
        }
    }
    Value::Object(base)
}

fn read_setting_value(conn: &Connection, key: &str) -> Result<Option<Value>, SyncError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT json FROM settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    raw.map(|s| serde_json::from_str(&s).map_err(SyncError::from))
        .transpose()
}

fn write_setting_value(
    conn: &Connection,
    key: &str,
    val: &Value,
    now: &str,
) -> Result<(), SyncError> {
    let json = serde_json::to_string(val)?;
    conn.execute(
        "INSERT INTO settings (key, json, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET json = excluded.json, updated_at = excluded.updated_at",
        params![key, json, now],
    )?;
    Ok(())
}

// --- SQLite read helpers (export) ---

fn read_postings(conn: &Connection) -> Result<Vec<PostingBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, hash, json, salary, url, created_at, updated_at FROM postings ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, hash, json, salary_raw, your_url, created_at, updated_at) = row?;
        let posting: Posting = serde_json::from_str(&json)?;
        let your_salary = match salary_raw {
            None => None,
            Some(s) => match serde_json::from_str::<Option<Salary>>(&s)? {
                None => Some(SalaryOverride::Removed),
                Some(value) => Some(SalaryOverride::Set { value }),
            },
        };
        let requirements = read_posting_requirements(conn, &id)?;
        out.push(PostingBundle {
            id,
            hash,
            posting,
            your_salary,
            your_url,
            created_at,
            updated_at,
            requirements,
        });
    }
    Ok(out)
}

fn read_posting_requirements(
    conn: &Connection,
    posting_id: &str,
) -> Result<Vec<RequirementsBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, key, model, json, latency_ms, created_at, updated_at
         FROM requirements WHERE posting_id = ?1 ORDER BY key, model, id",
    )?;
    let rows = stmt.query_map(params![posting_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, key, model, raw, latency_ms, created_at, updated_at) = row?;
        let requirements: Requirements = serde_json::from_str(&raw)?;
        out.push(RequirementsBundle {
            id,
            key,
            model,
            requirements,
            latency_ms,
            created_at,
            updated_at,
        });
    }
    Ok(out)
}

fn read_analyses(conn: &Connection) -> Result<Vec<AnalysisBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, posting_id, bank_rev, master_id, master_rev, mode, key, model, agent,
                suggestions, latency_ms, projected, cursor, created_at, opened_at, updated_at
         FROM analyses ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, i64>(10)?,
            r.get::<_, Option<f64>>(11)?,
            r.get::<_, i64>(12)?,
            r.get::<_, String>(13)?,
            r.get::<_, String>(14)?,
            r.get::<_, String>(15)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (
            id,
            posting_id,
            bank_rev,
            master_id,
            master_rev,
            mode,
            key,
            model,
            agent,
            suggestions_raw,
            latency_ms,
            projected,
            cursor,
            created_at,
            opened_at,
            updated_at,
        ) = row?;
        let suggestions: Value = serde_json::from_str(&suggestions_raw)?;
        let draft_events = read_draft_events(conn, &id)?;
        let cover = read_cover(conn, &id)?;
        out.push(AnalysisBundle {
            id,
            posting_id,
            bank_rev,
            master_id,
            master_rev,
            mode,
            key,
            model,
            agent,
            suggestions,
            latency_ms,
            projected,
            cursor,
            created_at,
            opened_at,
            updated_at,
            draft_events,
            cover,
        });
    }
    Ok(out)
}

fn read_draft_events(conn: &Connection, analysis_id: &str) -> Result<Vec<DraftEventBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, seq, json, created_at, updated_at FROM draft_events WHERE analysis_id = ?1 ORDER BY seq",
    )?;
    let rows = stmt.query_map(params![analysis_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, seq, raw, created_at, updated_at) = row?;
        out.push(DraftEventBundle {
            id,
            seq,
            event: serde_json::from_str(&raw)?,
            created_at,
            updated_at,
        });
    }
    Ok(out)
}

fn read_cover(conn: &Connection, analysis_id: &str) -> Result<Option<CoverBundle>, SyncError> {
    let row = conn
        .query_row(
            "SELECT id, greeting, paragraphs, closing, created_at, updated_at FROM covers WHERE analysis_id = ?1",
            params![analysis_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some((id, greeting, paragraphs_raw, closing, created_at, updated_at)) => {
            Ok(Some(CoverBundle {
                id,
                greeting,
                paragraphs: serde_json::from_str(&paragraphs_raw)?,
                closing,
                created_at,
                updated_at,
            }))
        }
    }
}

fn read_applications(conn: &Connection) -> Result<Vec<ApplicationBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, posting_id, analysis_id, date, company, role, url, status, now, projected, on_file,
                notes, sent, sent_template, created_at, updated_at
         FROM applications ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, Option<f64>>(8)?,
            r.get::<_, Option<f64>>(9)?,
            r.get::<_, Option<f64>>(10)?,
            r.get::<_, String>(11)?,
            r.get::<_, Option<String>>(12)?,
            r.get::<_, Option<String>>(13)?,
            r.get::<_, String>(14)?,
            r.get::<_, String>(15)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (
            id,
            posting_id,
            analysis_id,
            date,
            company,
            role,
            url,
            status,
            now,
            projected,
            on_file,
            notes,
            sent_raw,
            sent_template,
            created_at,
            updated_at,
        ) = row?;
        let sent = sent_raw
            .map(|s| serde_json::from_str::<Resume>(&s))
            .transpose()?;
        let status_changes = read_status_changes(conn, &id)?;
        let rounds = read_rounds(conn, &id)?;
        out.push(ApplicationBundle {
            id,
            posting_id,
            analysis_id,
            date,
            company,
            role,
            url,
            status,
            now,
            projected,
            on_file,
            notes,
            sent,
            sent_template,
            created_at,
            updated_at,
            status_changes,
            rounds,
        });
    }
    Ok(out)
}

fn read_status_changes(
    conn: &Connection,
    application_id: &str,
) -> Result<Vec<StatusChangeBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT status, at FROM status_changes WHERE application_id = ?1 ORDER BY at, status",
    )?;
    let rows = stmt.query_map(params![application_id], |r| {
        Ok(StatusChangeBundle {
            status: r.get(0)?,
            at: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn read_rounds(conn: &Connection, application_id: &str) -> Result<Vec<RoundBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, starts_at, minutes, with_whom, place, notes, state, created_at, updated_at
         FROM rounds WHERE application_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map(params![application_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, kind, starts_at, minutes, with_whom, place, notes, state, created_at, updated_at) =
            row?;
        let debrief = read_debrief(conn, &id)?;
        let preps = read_round_preps(conn, &id)?;
        let live_runs = read_live_runs(conn, &id)?;
        let practice = read_round_practice(conn, &id)?;
        out.push(RoundBundle {
            id,
            kind,
            starts_at,
            minutes,
            with_whom,
            place,
            notes,
            state,
            created_at,
            updated_at,
            debrief,
            preps,
            live_runs,
            practice,
        });
    }
    Ok(out)
}

fn read_round_preps(conn: &Connection, round_id: &str) -> Result<Vec<PrepBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT key, json, model, at FROM preps WHERE round_id = ?1 ORDER BY key",
    )?;
    let rows = stmt.query_map(params![round_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (key, raw, model, at) = row?;
        out.push(PrepBundle {
            key,
            prep: serde_json::from_str(&raw)?,
            model,
            at,
        });
    }
    Ok(out)
}

fn read_debrief(conn: &Connection, round_id: &str) -> Result<Option<DebriefBundle>, SyncError> {
    let row = conn
        .query_row(
            "SELECT debrief, read, at FROM debriefs WHERE round_id = ?1",
            params![round_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some((debrief_raw, read_raw, at)) => Ok(Some(DebriefBundle {
            debrief: serde_json::from_str(&debrief_raw)?,
            read: read_raw.map(|s| serde_json::from_str(&s)).transpose()?,
            at,
        })),
    }
}

fn read_live_runs(conn: &Connection, round_id: &str) -> Result<Vec<LiveRunBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, started_at, ended_at, active_ms, questions FROM live_runs WHERE round_id = ?1 ORDER BY started_at, id",
    )?;
    let rows = stmt.query_map(params![round_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, started_at, ended_at, active_ms, questions) = row?;
        let turns = read_live_turns(conn, &id)?;
        out.push(LiveRunBundle {
            id,
            started_at,
            ended_at,
            active_ms,
            questions,
            turns,
        });
    }
    Ok(out)
}

fn read_live_turns(conn: &Connection, run_id: &str) -> Result<Vec<LiveTurnBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT seq, question, kind, asked, picked, answer, skipped, spoken_ms, spoken_words, at
         FROM live_turns WHERE run_id = ?1 ORDER BY seq",
    )?;
    let rows = stmt.query_map(params![run_id], |r| {
        Ok(LiveTurnBundle {
            seq: r.get(0)?,
            question: r.get(1)?,
            kind: r.get(2)?,
            asked: r.get(3)?,
            picked: r.get(4)?,
            answer: r.get(5)?,
            skipped: r.get::<_, i64>(6)? != 0,
            spoken_ms: r.get(7)?,
            spoken_words: r.get(8)?,
            at: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn read_round_practice(conn: &Connection, round_id: &str) -> Result<Vec<PracticeBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, round_id, story_id, live_id, question, asked, answer, feedback, spoken_ms, spoken_words, at
         FROM practice WHERE round_id = ?1 ORDER BY at, id",
    )?;
    collect_practice(stmt.query_map(params![round_id], map_practice_row)?)
}

fn read_standalone_practice(conn: &Connection) -> Result<Vec<PracticeBundle>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT id, round_id, story_id, live_id, question, asked, answer, feedback, spoken_ms, spoken_words, at
         FROM practice WHERE round_id IS NULL ORDER BY id",
    )?;
    collect_practice(stmt.query_map([], map_practice_row)?)
}

type RawPracticeRow = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    String,
    String,
    String,
    Option<i64>,
    Option<i64>,
    String,
);

fn map_practice_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawPracticeRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
        r.get(9)?,
        r.get(10)?,
    ))
}

fn collect_practice(
    rows: impl Iterator<Item = rusqlite::Result<RawPracticeRow>>,
) -> Result<Vec<PracticeBundle>, SyncError> {
    let mut out = Vec::new();
    for row in rows {
        let (
            id,
            round_id,
            story_id,
            live_id,
            question,
            asked,
            answer,
            feedback_raw,
            spoken_ms,
            spoken_words,
            at,
        ) = row?;
        out.push(PracticeBundle {
            id,
            round_id,
            story_id,
            live_id,
            question,
            asked,
            answer,
            feedback: serde_json::from_str(&feedback_raw)?,
            spoken_ms,
            spoken_words,
            at,
        });
    }
    Ok(out)
}

fn read_dig_answers(conn: &Connection) -> Result<Vec<DigAnswersBundle>, SyncError> {
    let mut stmt = conn.prepare("SELECT id, entry, json, at FROM dig_answers ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, entry, raw, at) = row?;
        out.push(DigAnswersBundle {
            id,
            entry,
            answers: serde_json::from_str(&raw)?,
            at,
        });
    }
    Ok(out)
}

type CompanyRow = (String, Vec<u8>, String, LogoSource, String);

fn read_companies(conn: &Connection) -> Result<Vec<CompanyRow>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT key, logo, logo_type, source, updated_at FROM companies ORDER BY key",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (key, bytes, media_type, source_raw, updated_at) = row?;
        let source: LogoSource = serde_json::from_value(Value::String(source_raw))?;
        out.push((key, bytes, media_type, source, updated_at));
    }
    Ok(out)
}

fn read_removed_logo_lookups(conn: &Connection) -> Result<Vec<(String, String)>, SyncError> {
    let mut stmt = conn.prepare(
        "SELECT key, tried_at FROM logo_lookups WHERE found = 'removed' ORDER BY key",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// --- SQLite write helpers (import) ---

type LocalAppPaths = HashMap<String, (Option<String>, Option<String>)>;

fn read_local_app_paths(conn: &Connection) -> Result<LocalAppPaths, SyncError> {
    let mut stmt = conn.prepare("SELECT id, resume_path, cover_path FROM applications")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            (r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?),
        ))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (id, paths) = row?;
        map.insert(id, paths);
    }
    Ok(map)
}

fn clear_synced_tables(conn: &Connection) -> Result<(), SyncError> {
    // Delete in FK-safe order; local-only tables (`feed`, `companies`, `logo_lookups`, `places`, `usage`,
    // `bench_runs`, `chat_threads`, `chat_turns`, `requirements`, `preps`, `digs`, `notified`) are untouched.
    // Unlink `feed.posting_id` before clearing synced postings so feed rows survive intact.
    conn.execute("UPDATE feed SET posting_id = NULL WHERE posting_id IS NOT NULL", [])?;
    conn.execute("DELETE FROM practice", [])?;
    conn.execute("DELETE FROM live_turns", [])?;
    conn.execute("DELETE FROM live_runs", [])?;
    conn.execute("DELETE FROM debriefs", [])?;
    conn.execute("DELETE FROM rounds", [])?;
    conn.execute("DELETE FROM status_changes", [])?;
    conn.execute("DELETE FROM applications", [])?;
    conn.execute("DELETE FROM covers", [])?;
    conn.execute("DELETE FROM draft_events", [])?;
    conn.execute("DELETE FROM analyses", [])?;
    conn.execute("DELETE FROM postings", [])?;
    conn.execute("DELETE FROM stories", [])?;
    conn.execute("DELETE FROM dig_answers", [])?;
    conn.execute("DELETE FROM master_revs", [])?;
    conn.execute("DELETE FROM masters", [])?;
    conn.execute("DELETE FROM bank_revs", [])?;
    Ok(())
}

fn clear_application_tables(conn: &Connection) -> Result<(), SyncError> {
    conn.execute("UPDATE feed SET posting_id = NULL WHERE posting_id IS NOT NULL", [])?;
    conn.execute("DELETE FROM practice WHERE round_id IS NOT NULL", [])?;
    conn.execute("DELETE FROM live_turns", [])?;
    conn.execute("DELETE FROM live_runs", [])?;
    conn.execute("DELETE FROM debriefs", [])?;
    conn.execute("DELETE FROM rounds", [])?;
    conn.execute("DELETE FROM status_changes", [])?;
    conn.execute("DELETE FROM applications", [])?;
    conn.execute("DELETE FROM covers", [])?;
    conn.execute("DELETE FROM draft_events", [])?;
    conn.execute("DELETE FROM analyses", [])?;
    conn.execute("DELETE FROM postings", [])?;
    Ok(())
}

fn clear_experience_tables(conn: &Connection) -> Result<(), SyncError> {
    conn.execute("DELETE FROM practice WHERE round_id IS NULL", [])?;
    conn.execute("DELETE FROM stories", [])?;
    conn.execute("DELETE FROM dig_answers", [])?;
    // Only remove revisions/masters not referenced by remaining local analyses.
    conn.execute(
        "DELETE FROM master_revs
         WHERE NOT EXISTS (
           SELECT 1 FROM analyses a WHERE a.master_id = master_revs.master_id AND a.master_rev = master_revs.hash
         )",
        [],
    )?;
    conn.execute(
        "DELETE FROM masters
         WHERE NOT EXISTS (
           SELECT 1 FROM master_revs r WHERE r.master_id = masters.id
         )",
        [],
    )?;
    conn.execute(
        "DELETE FROM bank_revs
         WHERE NOT EXISTS (
           SELECT 1 FROM analyses a WHERE a.bank_rev = bank_revs.hash
         )",
        [],
    )?;
    conn.execute("UPDATE bank_revs SET current = 0 WHERE current = 1", [])?;
    Ok(())
}

fn analysis_revs_present(
    conn: &Connection,
    bank_rev: &str,
    master_id: &str,
    master_rev: &str,
) -> Result<bool, SyncError> {
    let has_bank = conn
        .query_row("SELECT 1 FROM bank_revs WHERE hash = ?1", params![bank_rev], |_| Ok(()))
        .optional()?
        .is_some();
    if !has_bank {
        return Ok(false);
    }
    let has_master = conn
        .query_row(
            "SELECT 1 FROM master_revs WHERE master_id = ?1 AND hash = ?2",
            params![master_id, master_rev],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    Ok(has_master)
}

fn analysis_exists(conn: &Connection, analysis_id: &str) -> Result<bool, SyncError> {
    Ok(conn
        .query_row("SELECT 1 FROM analyses WHERE id = ?1", params![analysis_id], |_| Ok(()))
        .optional()?
        .is_some())
}

fn insert_bank_rev(
    conn: &Connection,
    hash: &str,
    bank: &Bank,
    make_current: bool,
    now: &str,
) -> Result<(), SyncError> {
    let json = serde_json::to_string(bank)?;
    if make_current {
        conn.execute("UPDATE bank_revs SET current = 0 WHERE current = 1", [])?;
    }
    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM bank_revs WHERE hash = ?1",
            params![hash],
            |r| r.get(0),
        )
        .optional()?;
    match existing {
        Some(id) => {
            if make_current {
                conn.execute(
                    "UPDATE bank_revs SET current = 1, json = ?1, updated_at = ?2 WHERE id = ?3",
                    params![json, now, id],
                )?;
            }
        }
        None => {
            conn.execute(
                "INSERT INTO bank_revs (id, hash, json, current, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    Uuid::new_v4().to_string(),
                    hash,
                    json,
                    i64::from(make_current),
                    now,
                    now
                ],
            )?;
        }
    }
    Ok(())
}

fn upsert_master(
    conn: &Connection,
    master: &Master,
    hash: &str,
    now: &str,
) -> Result<(), SyncError> {
    conn.execute(
        "INSERT INTO masters (id, title, rev, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET title = excluded.title, rev = excluded.rev, updated_at = excluded.updated_at",
        params![master.id, master.title, hash, now, now],
    )?;
    insert_master_rev(conn, &master.id, hash, master, now)
}

fn insert_master_rev(
    conn: &Connection,
    master_id: &str,
    hash: &str,
    master: &Master,
    now: &str,
) -> Result<(), SyncError> {
    let json = serde_json::to_string(master)?;
    conn.execute(
        "INSERT OR IGNORE INTO master_revs (id, master_id, hash, json, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![Uuid::new_v4().to_string(), master_id, hash, json, now, now],
    )?;
    Ok(())
}

fn upsert_posting(conn: &Connection, p: &PostingBundle) -> Result<(), SyncError> {
    let json = serde_json::to_string(&p.posting)?;
    let salary: Option<String> = match &p.your_salary {
        None => None,
        Some(SalaryOverride::Removed) => Some("null".to_owned()),
        Some(SalaryOverride::Set { value }) => Some(serde_json::to_string(&Some(value))?),
    };
    conn.execute(
        "INSERT INTO postings (id, hash, json, salary, url, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
           hash = excluded.hash,
           json = excluded.json,
           salary = excluded.salary,
           url = excluded.url,
           updated_at = excluded.updated_at",
        params![
            p.id,
            p.hash,
            json,
            salary,
            p.your_url,
            p.created_at,
            p.updated_at
        ],
    )?;
    for r in &p.requirements {
        let req_json = serde_json::to_string(&r.requirements)?;
        conn.execute(
            "DELETE FROM requirements WHERE (key = ?1 AND model = ?2) OR id = ?3",
            params![r.key, r.model, r.id],
        )?;
        conn.execute(
            "INSERT INTO requirements (id, posting_id, key, model, json, latency_ms, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                r.id,
                p.id,
                r.key,
                r.model,
                req_json,
                r.latency_ms,
                r.created_at,
                r.updated_at
            ],
        )?;
    }
    Ok(())
}

fn upsert_analysis(conn: &Connection, a: &AnalysisBundle) -> Result<(), SyncError> {
    let suggestions = serde_json::to_string(&a.suggestions)?;
    conn.execute(
        "INSERT INTO analyses (
            id, posting_id, bank_rev, master_id, master_rev, mode, key, model, agent,
            suggestions, latency_ms, projected, cursor, created_at, opened_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT(id) DO UPDATE SET
            posting_id = excluded.posting_id,
            bank_rev = excluded.bank_rev,
            master_id = excluded.master_id,
            master_rev = excluded.master_rev,
            mode = excluded.mode,
            key = excluded.key,
            model = excluded.model,
            agent = excluded.agent,
            suggestions = excluded.suggestions,
            latency_ms = excluded.latency_ms,
            projected = excluded.projected,
            cursor = excluded.cursor,
            opened_at = excluded.opened_at,
            updated_at = excluded.updated_at",
        params![
            a.id,
            a.posting_id,
            a.bank_rev,
            a.master_id,
            a.master_rev,
            a.mode,
            a.key,
            a.model,
            a.agent,
            suggestions,
            a.latency_ms,
            a.projected,
            a.cursor,
            a.created_at,
            a.opened_at,
            a.updated_at,
        ],
    )?;

    conn.execute("DELETE FROM draft_events WHERE analysis_id = ?1", params![a.id])?;
    for ev in &a.draft_events {
        let json = serde_json::to_string(&ev.event)?;
        conn.execute(
            "INSERT INTO draft_events (id, analysis_id, seq, json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ev.id, a.id, ev.seq, json, ev.created_at, ev.updated_at],
        )?;
    }

    if let Some(cover) = &a.cover {
        let paragraphs = serde_json::to_string(&cover.paragraphs)?;
        conn.execute(
            "INSERT INTO covers (id, analysis_id, greeting, paragraphs, closing, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(analysis_id) DO UPDATE SET
               greeting = excluded.greeting,
               paragraphs = excluded.paragraphs,
               closing = excluded.closing,
               updated_at = excluded.updated_at",
            params![
                cover.id,
                a.id,
                cover.greeting,
                paragraphs,
                cover.closing,
                cover.created_at,
                cover.updated_at,
            ],
        )?;
    }
    Ok(())
}

fn upsert_application(
    conn: &Connection,
    app: &ApplicationBundle,
    local_paths: Option<&(Option<String>, Option<String>)>,
) -> Result<(), SyncError> {
    let sent = app.sent.as_ref().map(serde_json::to_string).transpose()?;
    let (resume_path, cover_path) = match local_paths {
        Some((r, c)) => (r.as_deref(), c.as_deref()),
        None => (None, None),
    };
    conn.execute(
        "INSERT INTO applications (
            id, posting_id, analysis_id, date, company, role, url, status, now, projected, on_file,
            resume_path, cover_path, notes, created_at, updated_at, sent, sent_template
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
         ON CONFLICT(id) DO UPDATE SET
            posting_id = excluded.posting_id,
            analysis_id = excluded.analysis_id,
            date = excluded.date,
            company = excluded.company,
            role = excluded.role,
            url = excluded.url,
            status = excluded.status,
            now = excluded.now,
            projected = excluded.projected,
            on_file = excluded.on_file,
            resume_path = COALESCE(applications.resume_path, excluded.resume_path),
            cover_path = COALESCE(applications.cover_path, excluded.cover_path),
            notes = excluded.notes,
            updated_at = excluded.updated_at,
            sent = excluded.sent,
            sent_template = excluded.sent_template",
        params![
            app.id,
            app.posting_id,
            app.analysis_id,
            app.date,
            app.company,
            app.role,
            app.url,
            app.status,
            app.now,
            app.projected,
            app.on_file,
            resume_path,
            cover_path,
            app.notes,
            app.created_at,
            app.updated_at,
            sent,
            app.sent_template,
        ],
    )?;

    conn.execute(
        "DELETE FROM status_changes WHERE application_id = ?1",
        params![app.id],
    )?;
    for sc in &app.status_changes {
        conn.execute(
            "INSERT INTO status_changes (application_id, status, at) VALUES (?1, ?2, ?3)",
            params![app.id, sc.status, sc.at],
        )?;
    }

    for r in &app.rounds {
        conn.execute(
            "INSERT INTO rounds (
                id, application_id, kind, starts_at, minutes, with_whom, place, notes, state, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                kind = excluded.kind,
                starts_at = excluded.starts_at,
                minutes = excluded.minutes,
                with_whom = excluded.with_whom,
                place = excluded.place,
                notes = excluded.notes,
                state = excluded.state,
                updated_at = excluded.updated_at",
            params![
                r.id,
                app.id,
                r.kind,
                r.starts_at,
                r.minutes,
                r.with_whom,
                r.place,
                r.notes,
                r.state,
                r.created_at,
                r.updated_at,
            ],
        )?;

        if let Some(d) = &r.debrief {
            let debrief = serde_json::to_string(&d.debrief)?;
            let read = d.read.as_ref().map(serde_json::to_string).transpose()?;
            conn.execute(
                "INSERT INTO debriefs (round_id, debrief, read, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(round_id) DO UPDATE SET debrief = excluded.debrief, read = excluded.read, at = excluded.at",
                params![r.id, debrief, read, d.at],
            )?;
        }

        for prep in &r.preps {
            let json = serde_json::to_string(&prep.prep)?;
            conn.execute(
                "INSERT INTO preps (key, round_id, json, model, at) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(key) DO UPDATE SET
                   round_id = excluded.round_id,
                   json = excluded.json,
                   model = excluded.model,
                   at = excluded.at",
                params![prep.key, r.id, json, prep.model, prep.at],
            )?;
        }

        for run in &r.live_runs {
            conn.execute(
                "INSERT INTO live_runs (id, round_id, started_at, ended_at, active_ms, questions)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                   started_at = excluded.started_at,
                   ended_at = excluded.ended_at,
                   active_ms = excluded.active_ms,
                   questions = excluded.questions",
                params![
                    run.id,
                    r.id,
                    run.started_at,
                    run.ended_at,
                    run.active_ms,
                    run.questions,
                ],
            )?;
            conn.execute("DELETE FROM live_turns WHERE run_id = ?1", params![run.id])?;
            for turn in &run.turns {
                conn.execute(
                    "INSERT INTO live_turns (
                        run_id, seq, question, kind, asked, picked, answer, skipped, spoken_ms, spoken_words, at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        run.id,
                        turn.seq,
                        turn.question,
                        turn.kind,
                        turn.asked,
                        turn.picked,
                        turn.answer,
                        i64::from(turn.skipped),
                        turn.spoken_ms,
                        turn.spoken_words,
                        turn.at,
                    ],
                )?;
            }
        }

        for p in &r.practice {
            upsert_practice(conn, p)?;
        }
    }

    Ok(())
}

fn upsert_practice(conn: &Connection, p: &PracticeBundle) -> Result<(), SyncError> {
    let feedback = serde_json::to_string(&p.feedback)?;
    conn.execute(
        "INSERT INTO practice (
            id, round_id, story_id, live_id, question, asked, answer, feedback, spoken_ms, spoken_words, at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET
            round_id = excluded.round_id,
            story_id = excluded.story_id,
            live_id = excluded.live_id,
            question = excluded.question,
            asked = excluded.asked,
            answer = excluded.answer,
            feedback = excluded.feedback,
            spoken_ms = excluded.spoken_ms,
            spoken_words = excluded.spoken_words,
            at = excluded.at",
        params![
            p.id,
            p.round_id,
            p.story_id,
            p.live_id,
            p.question,
            p.asked,
            p.answer,
            feedback,
            p.spoken_ms,
            p.spoken_words,
            p.at,
        ],
    )?;
    Ok(())
}

/// Removes local synced-scope logos absent from the incoming snapshot during `ImportMode::Replace`, while leaving
/// local-only fetched feed logos untouched.
fn prune_synced_logos(
    conn: &Connection,
    referenced_companies: &HashSet<String>,
    incoming: &BTreeMap<String, SyncedLogo>,
    removed: &BTreeMap<String, String>,
) -> Result<(), SyncError> {
    let existing: Vec<(String, String)> = {
        let mut stmt = conn.prepare("SELECT key, source FROM companies")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for (key, source) in existing {
        let in_synced_scope = source == "yours" || referenced_companies.contains(&key);
        if in_synced_scope && !incoming.contains_key(&key) {
            conn.execute("DELETE FROM companies WHERE key = ?1", params![key])?;
        }
    }
    let existing_removed: Vec<String> = {
        let mut stmt = conn.prepare("SELECT key FROM logo_lookups WHERE found = 'removed'")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for key in existing_removed {
        if !removed.contains_key(&key) {
            conn.execute(
                "DELETE FROM logo_lookups WHERE key = ?1 AND found = 'removed'",
                params![key],
            )?;
        }
    }
    Ok(())
}

fn upsert_synced_logo(
    conn: &Connection,
    key: &str,
    synced: &SyncedLogo,
    mode: ImportMode,
) -> Result<(), SyncError> {
    let source = synced.meta.source.as_str();
    let updated_at = &synced.meta.updated_at;
    if mode == ImportMode::Replace || synced.meta.source == LogoSource::Yours {
        conn.execute(
            "INSERT INTO companies (id, key, logo, logo_type, source, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT(key) DO UPDATE SET
               logo = excluded.logo,
               logo_type = excluded.logo_type,
               source = excluded.source,
               updated_at = excluded.updated_at",
            params![
                Uuid::new_v4().to_string(),
                key,
                synced.bytes,
                synced.meta.media_type,
                source,
                updated_at
            ],
        )?;
    } else {
        conn.execute(
            "INSERT INTO companies (id, key, logo, logo_type, source, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT(key) DO UPDATE SET
               logo = excluded.logo,
               logo_type = excluded.logo_type,
               source = excluded.source,
               updated_at = excluded.updated_at
             WHERE companies.source <> 'yours'",
            params![
                Uuid::new_v4().to_string(),
                key,
                synced.bytes,
                synced.meta.media_type,
                source,
                updated_at
            ],
        )?;
    }

    if synced.meta.source == LogoSource::Yours {
        conn.execute(
            "DELETE FROM logo_lookups WHERE key = ?1 AND found = 'removed'",
            params![key],
        )?;
    } else {
        // Record lookup freshness so the receiving device doesn't immediately re-fetch a freshly synced logo.
        conn.execute(
            "INSERT INTO logo_lookups (key, found, tried_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET found = excluded.found, tried_at = excluded.tried_at",
            params![key, source, updated_at],
        )?;
    }
    Ok(())
}

fn apply_removed_logo(conn: &Connection, key: &str, tried_at: &str) -> Result<(), SyncError> {
    conn.execute(
        "INSERT INTO logo_lookups (key, found, tried_at) VALUES (?1, 'removed', ?2)
         ON CONFLICT(key) DO UPDATE SET found = excluded.found, tried_at = excluded.tried_at",
        params![key, tried_at],
    )?;
    conn.execute(
        "DELETE FROM companies WHERE key = ?1 AND (source <> 'yours' OR updated_at <= ?2)",
        params![key, tried_at],
    )?;
    Ok(())
}

fn now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Simple UTC RFC 3339 timestamp without extra dependencies; matches SQLite store format.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, mo, d) = civil_from_days(days);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01 -> YYYY-MM-DD).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}
