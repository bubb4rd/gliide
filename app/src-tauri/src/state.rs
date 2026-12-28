//! The app's state (`tauri::State<Arc<App>>`): the store, the settings, the open review, warm renderers, the model
//! calls running, the feed's run and the benchmark's.
//!
//! Locks are `std::sync::Mutex`, never held across an `await`. Order, when one is taken under another: `review`, then
//! `renderers`, then `pages`; `benchmark`, then `store`; `store` is always taken last and released before any other
//! lock; `feed` and `calls` are taken alone. The exceptions are `tokio` mutexes held across awaits: `feed_lane` (feed
//! checks run one at a time) and each of `flights` (one call per stored answer, [`single_flight`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use resume_core::{Bank, Master, PageFacts, Resume, resolve};
use resume_llm::{Agent, LlmError, Route, Structured};
use resume_pipeline::PipelineError;
use resume_render::{FontOptions, Renderer, Template};
use resume_store::{Rev, Store, StoreError};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::AbortHandle;

use crate::benchmark::BenchRun;
use crate::dto::{
    AgentsSettings, Backdrop, BenchRunStatus, ErrorKind, ExtensionSettings, Feature, FeedStatus,
    JobRow, Mode, Notifications, ProfileClipEvent, Progress, Routes, Settings, Stage, StartupKind,
    StartupProblem, SyncStatusView, Theme,
};
use crate::error::{AppError, Result};
use crate::export;
use crate::feed::FeedRun;
use crate::import::Pending;
use crate::review::Review;
use crate::sync::SyncLive;
use crate::usage::Metered;

/// The store file inside the app's data folder.
pub const STORE_FILE: &str = "gliide.sqlite";
/// The file a feed pull and its checks hold an exclusive lock on, inside the data folder: the app and
/// `gliide --pull-feed` never pull at once (feed.rs).
pub const FEED_LOCK_FILE: &str = "feed.lock";
/// tauri.conf.json's `identifier` (a test holds them equal): Tauri names the data folder after it.
pub const IDENTIFIER: &str = "dev.bubb4rd.gliide";
/// The settings' key in the store.
const SETTINGS: &str = "settings";
/// The key of each asked `--model` alias or name → the model id that last served it.
const SERVED_MODELS: &str = "served_models";
/// The template every master gets unless it names another (the only one so far).
pub const DEFAULT_TEMPLATE: &str = "classic-serif";

/// What the app tells the UI: Tauri's events, by name.
pub enum Event<'a> {
    /// `progress`: the model calls running, whenever one starts or ends.
    Progress(&'a [Progress]),
    /// `feed`: a feed row or the feed's status changed.
    Feed(&'a FeedStatus),
    /// `benchmark`: the benchmark's run, after every call and on every change of state.
    Benchmark(&'a BenchRunStatus),
    /// `clip`: a job posting arrived from the browser helper extension.
    Clip(&'a JobRow),
    /// `profile-clip`: a profile or social bio arrived from the browser helper extension for Home chat.
    ProfileClip(&'a ProfileClipEvent),
    /// `logos`: one or more company logos were fetched or synced into the local store.
    Logos,
    /// `sync`: GitHub sync status changed (idle, syncing, pending, offline, or needs attention).
    Sync(&'a SyncStatusView),
}

/// How the app tells the UI (Tauri's events; a no-op or a log without the webview).
pub type Emit = Box<dyn Fn(Event<'_>) + Send + Sync>;

pub struct App {
    pub store: Mutex<Store>,
    pub settings: Mutex<Settings>,
    /// The open review: one at a time.
    pub review: Mutex<Option<Review>>,
    /// A resume file read and copied, waiting for you to add it to the bank: one at a time.
    pub import: Mutex<Option<Pending>>,
    /// One long-lived renderer per template, kept warm across reviews.
    pub renderers: Mutex<HashMap<String, Renderer>>,
    /// Each master as rendered, by bank and master revision: its resolved resume and page facts for the score now.
    pub pages: Mutex<HashMap<(Rev, Rev), MasterPage>>,
    /// Model calls running, by job (posting id): `cancel` aborts them.
    pub calls: Mutex<HashMap<String, Call>>,
    /// Calls whose answer the store keeps, by their store key and model: each holds the error of the last run that
    /// failed, for the callers that waited on it ([`single_flight`]).
    pub flights: Mutex<HashMap<String, Arc<AsyncMutex<Option<AppError>>>>>,
    /// Counts `start_review` calls: only the newest may put its review in the slot.
    pub review_generation: AtomicU64,
    /// The feed's pull and checks (feed.rs).
    pub feed: Mutex<FeedRun>,
    /// Held while a feed job is checked: one at a time.
    pub feed_lane: tokio::sync::Mutex<()>,
    /// [`FEED_LOCK_FILE`] in the data folder; `None` for a store with no folder (in memory), which only this process
    /// can pull into.
    pub feed_lock: Option<PathBuf>,
    /// Path to `gliide.sqlite` on disk, used by `sync.rs` to run `resume-sync` against WAL SQLite without holding
    /// `self.store` across network awaits. `None` for an in-memory store.
    pub store_path: Option<PathBuf>,
    /// Serializes GitHub sync operations so two pulls/pushes never race.
    pub sync_lane: tokio::sync::Mutex<()>,
    /// Live runtime status for automatic GitHub sync (`sync.rs`).
    pub sync_live: Mutex<SyncLive>,
    /// Signalled by SQLite's update hook whenever a synced table receives a write.
    pub sync_notify: Arc<tokio::sync::Notify>,
    /// Direct first-party `logoUrl` hints captured from the browser extension for postings whose company name isn't
    /// known until Extract runs (e.g. LinkedIn clips), keyed by `posting_id`.
    pub pending_logo_urls: Mutex<HashMap<String, String>>,
    /// Settings → Benchmark's run (benchmark.rs).
    pub benchmark: Mutex<BenchRun>,
    pub emit: Emit,
}

/// A model call running.
pub struct Call {
    handle: AbortHandle,
    progress: Progress,
}

/// A master as rendered: what the score needs.
#[derive(Clone)]
pub struct MasterPage {
    pub resume: Resume,
    pub facts: PageFacts,
}

/// `m` locked, also after a panic in another holder (the data stays usable: every writer finishes its write).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A one-shot sender a callback can own (a macOS completion block is `Fn`): the sender is taken on the first call.
pub fn once<T>(tx: tokio::sync::oneshot::Sender<T>) -> impl Fn(T) {
    let tx = Mutex::new(Some(tx));
    move |v| {
        if let Some(tx) = lock(&tx).take() {
            let _ = tx.send(v);
        }
    }
}

/// What went wrong opening the data at launch, if anything (`tauri::State<Startup>`): set before the window opens.
pub struct Startup(pub Option<StartupProblem>);

/// The app's data folder: `$GLIIDE_DATA_DIR` when set (to run against a copy), else where Tauri's `app_data_dir()`
/// puts it, the platform's data folder and [`IDENTIFIER`] (`~/Library/Application Support/dev.bubb4rd.gliide`).
/// The app and `gliide --pull-feed` both open it from here.
pub fn data_dir() -> Option<PathBuf> {
    match std::env::var_os("GLIIDE_DATA_DIR").filter(|d| !d.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => dirs::data_dir().map(|d| d.join(IDENTIFIER)),
    }
}

impl App {
    /// The app over the store in `dir` (created when missing); else why it couldn't open.
    pub fn open(dir: &Path, emit: Emit) -> std::result::Result<Self, StartupProblem> {
        let file = dir.join(STORE_FILE);
        let problem = |kind, detail| StartupProblem {
            kind,
            detail,
            path: file.display().to_string(),
        };
        let store = Store::open(&file).map_err(|e| match e {
            StoreError::TooNew { found, known } => problem(
                StartupKind::Newer,
                format!("Its data is in format {found}; this gliide reads up to format {known}."),
            ),
            e => problem(StartupKind::Unreadable, AppError::from(e).message),
        })?;
        let mut app = Self::new(store, emit).map_err(|e| problem(StartupKind::Unreadable, e.message))?;
        app.feed_lock = Some(dir.join(FEED_LOCK_FILE));
        app.store_path = Some(file);
        Ok(app)
    }

    /// The app over `store`: settings loaded (defaults when none), and the rows of `applications.csv` in the export
    /// folder the store doesn't have imported (every write imports again first, so a failure here only waits).
    pub fn new(store: Store, emit: Emit) -> Result<Self> {
        let settings = store
            .setting::<Settings>(SETTINGS)?
            .unwrap_or_else(default_settings);
        let sync_notify = Arc::new(tokio::sync::Notify::new());
        let app = Self {
            store: Mutex::new(store),
            settings: Mutex::new(settings),
            review: Mutex::new(None),
            import: Mutex::new(None),
            renderers: Mutex::new(HashMap::new()),
            pages: Mutex::new(HashMap::new()),
            calls: Mutex::new(HashMap::new()),
            flights: Mutex::new(HashMap::new()),
            review_generation: AtomicU64::new(0),
            feed: Mutex::new(FeedRun::default()),
            feed_lane: tokio::sync::Mutex::new(()),
            feed_lock: None,
            store_path: None,
            sync_lane: tokio::sync::Mutex::new(()),
            sync_live: Mutex::new(SyncLive::default()),
            sync_notify: Arc::clone(&sync_notify),
            pending_logo_urls: Mutex::new(HashMap::new()),
            benchmark: Mutex::new(BenchRun::default()),
            emit,
        };
        let _ = export::import_applications_csv(&app);
        lock(&app.store).on_table_write(move |table| {
            if resume_sync::is_synced_table(table) {
                sync_notify.notify_one();
            }
        });
        Ok(app)
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    /// Saves `s` and makes it current.
    pub fn put_settings(&self, s: &Settings) -> Result<()> {
        lock(&self.store).put_setting(SETTINGS, s)?;
        *lock(&self.settings) = s.clone();
        Ok(())
    }

    /// Reloads `settings` from SQLite and clears rendered master-page cache (called after a GitHub sync pull/restore).
    pub fn reload_after_sync(&self) -> Result<Settings> {
        let fresh = lock(&self.store)
            .setting::<Settings>(SETTINGS)?
            .unwrap_or_else(default_settings);
        *lock(&self.settings) = fresh.clone();
        lock(&self.pages).clear();
        Ok(fresh)
    }

    /// Remembers which model id served `out`, asked for as `asked`; a store error is logged, never fails the call.
    pub fn note_served(&self, asked: &str, out: &Structured) {
        let Some(served) = out.served(asked) else {
            return;
        };
        let store = lock(&self.store);
        let noted = store
            .setting::<HashMap<String, String>>(SERVED_MODELS)
            .and_then(|map| {
                let mut map = map.unwrap_or_default();
                if map.get(asked).is_some_and(|m| m == served) {
                    return Ok(());
                }
                map.insert(asked.to_owned(), served.to_owned());
                store.put_setting(SERVED_MODELS, &map)
            });
        if let Err(e) = noted {
            eprintln!("gliide: could not note the model serving `{asked}`: {e}");
        }
    }

    /// Each asked `--model` alias or name → the model id that last served it.
    pub fn served_models(&self) -> Result<HashMap<String, String>> {
        Ok(lock(&self.store)
            .setting(SERVED_MODELS)?
            .unwrap_or_default())
    }

    /// Runs `f` with the warm renderer of `master`'s template, making it on first use.
    pub fn with_renderer<T>(
        &self,
        master: &Master,
        f: impl FnOnce(&mut Renderer) -> Result<T>,
    ) -> Result<T> {
        self.with_template(&master.template, f)
    }

    /// Runs `f` with the warm renderer of template `name` (built-in or custom), making it on first use.
    pub fn with_template<T>(
        &self,
        name: &str,
        f: impl FnOnce(&mut Renderer) -> Result<T>,
    ) -> Result<T> {
        // Resolve the template outside the `renderers` lock so we never hold `renderers` while locking `store`.
        let needs_load = !lock(&self.renderers).contains_key(name);
        let loaded = if needs_load {
            Some(crate::templates::resolve_template(self, name)?)
        } else {
            None
        };
        let mut pool = lock(&self.renderers);
        let renderer = match pool.entry(name.to_owned()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let template = loaded
                    .or_else(|| Template::built_in(name))
                    .ok_or_else(|| PipelineError::UnknownTemplate(name.to_owned()))?;
                e.insert(Renderer::new(&template, FontOptions::default()))
            }
        };
        f(renderer)
    }

    /// Evicts cached renderers and rendered master pages for `name` (called when a custom template changes or is
    /// removed).
    pub fn invalidate_template(&self, name: &str) {
        {
            let mut pool = lock(&self.renderers);
            pool.remove(name);
            pool.remove(&format!("{name}/letter"));
        }
        lock(&self.pages).clear();
    }

    /// Loads the default template's renderer (fonts, template parse) so the first review doesn't wait for it.
    pub fn warm(&self) {
        let _ = self.with_template(DEFAULT_TEMPLATE, |_| Ok(()));
    }

    /// `master` resolved against `bank` and rendered once per revision pair: the score's inputs for its page now (page
    /// count and PDF read-back, as `resume_tailor` scores it).
    pub fn master_page(
        &self,
        bank_rev: &Rev,
        bank: &Bank,
        master_rev: &Rev,
        master: &Master,
    ) -> Result<MasterPage> {
        let key = (bank_rev.clone(), master_rev.clone());
        if let Some(p) = lock(&self.pages).get(&key) {
            return Ok(p.clone());
        }
        let resume = resolve(bank, master)?;
        let json = serde_json::to_string(&resume)?;
        let (pages, ats_safe, pdf_text) = self.with_renderer(master, |r| {
            let rendered = r.render(&json, false)?;
            let text = r.pdf_text(&rendered)?;
            Ok((rendered.metrics.pages, r.manifest().ats_safe, text))
        })?;
        let page = MasterPage {
            resume,
            facts: PageFacts {
                pages,
                page_limit: master.page_limit,
                ats_safe,
                pdf_text: Some(pdf_text),
            },
        };
        lock(&self.pages).insert(key, page.clone());
        Ok(page)
    }

    /// The current bank and every master, each with its page now. Empty without a bank.
    pub fn masters_now(&self) -> Result<Option<Library>> {
        let (bank, masters) = {
            let store = lock(&self.store);
            let Some(bank) = store.bank()? else {
                return Ok(None);
            };
            (bank, store.masters()?)
        };
        let masters = masters
            .into_iter()
            .map(|(rev, m)| {
                let page = self.master_page(&bank.0, &bank.1, &rev, &m)?;
                Ok((rev, m, page))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(Library { bank, masters }))
    }

    /// The route `feature`'s role runs on, as the settings say now. Sync, so callers key their caches and single-flight
    /// calls by its model before anything awaits.
    pub fn route(&self, feature: Feature) -> Route {
        lock(&self.settings).route(feature.role())
    }

    /// `route`'s agent (at the path the settings name for it, else the one found), recording each call's usage under
    /// `feature`. Not found, the error names the role, since another agent for it, in Settings, is one way out.
    pub async fn llm(self: &Arc<Self>, route: &Route, feature: Feature) -> Result<Metered> {
        let path = lock(&self.settings)
            .agents
            .get(route.agent.into())
            .path
            .clone()
            .filter(|p| !p.trim().is_empty());
        let agent = match path {
            Some(p) => Agent::new(route.agent, p),
            None => Agent::discover(route.agent).await.map_err(|_| {
                AppError::new(
                    ErrorKind::Agent,
                    format!(
                        "{} runs on {}, which gliide can't find on {}. Install it, set its path in Settings, \
                         or choose another agent for it.",
                        feature.role().name(),
                        route.agent.name(),
                        if cfg!(target_os = "macos") {
                            "this Mac"
                        } else if cfg!(target_os = "windows") {
                            "this PC"
                        } else {
                            "this device"
                        }
                    ),
                )
            })?,
        };
        Ok(Metered::new(agent, Arc::clone(self), feature))
    }

    /// Stops the model call running for `job`, if any.
    pub fn cancel(&self, job: &str) {
        let mut calls = lock(&self.calls);
        if let Some(c) = calls.remove(job) {
            c.handle.abort();
            self.emit_calls(&calls);
        }
    }

    /// The model calls running, oldest first.
    pub fn running(&self) -> Vec<Progress> {
        running(&lock(&self.calls))
    }

    /// Tells the UI which calls run now. Under the `calls` lock, so the UI never gets an older list after a newer one.
    fn emit_calls(&self, calls: &HashMap<String, Call>) {
        (self.emit)(Event::Progress(&running(calls)));
    }

    /// A ticket for a `start_review` call: newer calls get higher ones.
    pub fn review_ticket(&self) -> u64 {
        self.review_generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// `ticket` is the newest `start_review` call's.
    pub fn is_newest_review(&self, ticket: u64) -> bool {
        self.review_generation.load(Ordering::SeqCst) == ticket
    }
}

/// The bank and masters as of now.
pub struct Library {
    pub bank: (Rev, Bank),
    pub masters: Vec<(Rev, Master, MasterPage)>,
}

fn running(calls: &HashMap<String, Call>) -> Vec<Progress> {
    let mut list: Vec<Progress> = calls.values().map(|c| c.progress.clone()).collect();
    list.sort_by(|a, b| a.started_at.total_cmp(&b.started_at));
    list
}

/// Runs `call` (a model call) as a task registered under `job`, telling the UI when it starts and ends: `cancel(job)`
/// aborts it, which drops the agent's child process and kills it. A newer call for the same job supersedes a running
/// one.
pub async fn model_call<T: Send + 'static>(
    app: &Arc<App>,
    job: &str,
    stage: Stage,
    call: impl Future<Output = std::result::Result<T, LlmError>> + Send + 'static,
) -> Result<T> {
    let task = tokio::spawn(call);
    let handle = task.abort_handle();
    {
        let mut calls = lock(&app.calls);
        let progress = Progress {
            job: job.to_owned(),
            stage,
            started_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64() * 1000.0),
        };
        let call = Call {
            handle: handle.clone(),
            progress,
        };
        if let Some(old) = calls.insert(job.to_owned(), call) {
            old.handle.abort();
        }
        app.emit_calls(&calls);
    }
    let result = task.await;
    {
        let mut calls = lock(&app.calls);
        if calls.get(job).is_some_and(|c| c.handle.id() == handle.id()) {
            calls.remove(job);
            app.emit_calls(&calls);
        }
    }
    Ok(result??)
}

/// Runs `call` as the one call for `key`, an answer the store keeps (its store key and model). A caller arriving while
/// another runs waits for it, then fails with its error (a cancel included), else runs `call` with `joined` set, which
/// finds the answer in the store. So a job you come back to joins the call still making its answer.
pub async fn single_flight<T>(
    app: &App,
    key: &str,
    call: impl AsyncFnOnce(bool) -> Result<T>,
) -> Result<T> {
    let flight = Arc::clone(lock(&app.flights).entry(key.to_owned()).or_default());
    let (mut failed, joined) = match Arc::clone(&flight).try_lock_owned() {
        Ok(guard) => (guard, false),
        Err(_) => (Arc::clone(&flight).lock_owned().await, true),
    };
    let result = match failed.as_ref().filter(|_| joined) {
        Some(e) => Err(e.clone()),
        None => {
            let result = call(joined).await;
            *failed = result.as_ref().err().cloned();
            result
        }
    };
    drop(failed);
    let mut flights = lock(&app.flights);
    // Nobody else waits on it (the map's and this one's are the only references): it goes.
    if Arc::strong_count(&flight) == 2 && flights.get(key).is_some_and(|f| Arc::ptr_eq(f, &flight))
    {
        flights.remove(key);
    }
    result
}

/// Runs `f` on the blocking pool: compiles and the store's heavier reads never hold up the async runtime.
pub async fn blocking<T: Send + 'static>(
    app: &Arc<App>,
    f: impl FnOnce(&App) -> Result<T> + Send + 'static,
) -> Result<T> {
    let app = Arc::clone(app);
    tokio::task::spawn_blocking(move || f(&app)).await?
}

pub(crate) fn default_settings() -> Settings {
    let export_dir = dirs::document_dir()
        .map(|d| d.join("Resumes"))
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents").join("Resumes")))
        .unwrap_or_else(|| PathBuf::from("Resumes"));
    Settings {
        theme: Theme::Light,
        backdrop: Backdrop::None,
        suggestions_from: Mode::BankAware,
        routes: Routes::default(),
        agents: AgentsSettings::default(),
        export_dir: export_dir.display().to_string(),
        onboarded: false,
        notifications: Notifications::default(),
        check_updates: true,
        extension: ExtensionSettings::default(),
    }
}

impl From<Mode> for resume_core::change::Mode {
    fn from(m: Mode) -> Self {
        match m {
            Mode::MasterOnly => Self::MasterOnly,
            Mode::BankAware => Self::BankAware,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::dto::ErrorKind;

    /// An app over a fresh store in the temp folder (the last run's removed first).
    fn app(name: &str) -> App {
        let dir = std::env::temp_dir().join(format!("gliide-state-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        App::open(&dir, Box::new(|_| {})).unwrap()
    }

    /// The data folder `gliide --pull-feed` opens is the one Tauri gives the app.
    #[test]
    fn identifier_matches_tauri_conf() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], IDENTIFIER);
    }

    /// Each caller's run: whether it had joined another, and what it returned.
    async fn run(app: &App, calls: &Cell<u32>, fail: bool) -> (bool, Result<u32>) {
        let mut seen = false;
        let result = single_flight(app, "suggest k", async |joined| {
            seen = joined;
            if joined {
                // Reads what the call it waited for stored.
                return Ok(calls.get());
            }
            tokio::task::yield_now().await;
            calls.set(calls.get() + 1);
            if fail {
                Err(AppError::cancelled())
            } else {
                Ok(calls.get())
            }
        })
        .await;
        (seen, result)
    }

    #[tokio::test]
    async fn a_second_caller_joins_the_running_call_instead_of_calling_again() {
        let app = app("join");
        let calls = Cell::new(0);
        let ((first, a), (second, b)) =
            tokio::join!(run(&app, &calls, false), run(&app, &calls, false));
        assert_eq!((first, second), (false, true));
        assert_eq!((a.unwrap(), b.unwrap()), (1, 1));
        assert_eq!(calls.get(), 1);
        assert!(lock(&app.flights).is_empty());
    }

    #[tokio::test]
    async fn a_caller_that_joined_a_failed_call_fails_with_its_error() {
        let app = app("fail");
        let calls = Cell::new(0);
        let ((_, a), (_, b)) = tokio::join!(run(&app, &calls, true), run(&app, &calls, true));
        assert!(matches!(a.unwrap_err().kind, ErrorKind::Cancelled));
        assert!(matches!(b.unwrap_err().kind, ErrorKind::Cancelled));
        assert_eq!(calls.get(), 1);
        // The failure isn't kept for a caller that comes later: it calls again.
        let (joined, c) = run(&app, &calls, false).await;
        assert!(!joined);
        assert_eq!(c.unwrap(), 2);
    }
}
