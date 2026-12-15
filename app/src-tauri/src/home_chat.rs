//! Home workspace agent orchestration: thread persistence, bounded context packing, `Llm::structured` planning
//! (`prompts/home.md` + `prompts/home.schema.json`), dry-run validation with `$new:<idx>` resolution, coalesced
//! section+entry cards, live Typst Desk preview, atomic accept, inline tweak, and exact revision undo.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{Local, SecondsFormat, Utc};
use resume_core::bank::{Bank, Contact, FactKind, FactSource, Note, SectionKind};
use resume_core::bank_ops::{self, BulletDraft, EntryDraft, EntryPatch, SkillTarget};
use resume_core::facts;
use resume_core::master::MasterBullet;
use resume_core::master_ops;
use resume_core::story::Story;
use resume_core::variants;
use resume_core::{Master, resolve};
use resume_llm::Llm;
use resume_llm::home::{
    self, HomeAction, HomeActionKind, HomeAppSummary, HomeInput, HomeMasterSummary,
    HomeMentionSummary, HomeReply, HomeStorySummary, HomeTurnSummary,
};
use resume_store::{Application, ChatThreadRow, ChatTurnRow, Rev, Round};
use serde::{Deserialize, Serialize};

use crate::dto::{
    AppStatus, Feature, HomeActionCard, HomeActionDomain, HomeActionPatch, HomeActionState,
    HomeDiffKind, HomeDiffLine, HomeMention, HomeMentionKind, HomePreviewSnapshot, HomeSkipped,
    HomeThreadRow, HomeThreadView, HomeTurnView, RoundDraft, RoundKind, Stage, StoryDraft,
    StorySource, StoryTheme,
};
use crate::error::{AppError, Result};
use crate::state::{App, DEFAULT_TEMPLATE, blocking, lock, model_call};
use crate::view::sentence_case;
use crate::{export, jobs, rounds, stories};

/// One internal model action with its original 0-based index (for `$new:<index>` resolution).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexedOp {
    orig_index: usize,
    action: HomeAction,
}

/// Identifier created by an earlier action in the same turn, used to resolve `$new:<index>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
enum CreatedRef {
    Section(String),
    Entry(String),
    Bullet(String),
    Variant(usize),
    Group(String),
    Master(String),
}

impl CreatedRef {
    fn as_id(&self) -> Option<&str> {
        match self {
            Self::Section(s)
            | Self::Entry(s)
            | Self::Bullet(s)
            | Self::Group(s)
            | Self::Master(s) => Some(s.as_str()),
            Self::Variant(_) => None,
        }
    }

    fn as_variant(&self) -> Option<usize> {
        match self {
            Self::Variant(v) => Some(*v),
            _ => None,
        }
    }
}

/// Snapshot captured immediately before accepting a card so Undo restores exact prior state.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct UndoSnapshot {
    prev_bank_rev: Option<String>,
    prev_master_revs: Vec<(String, String)>,
    created_masters: Vec<String>,
    created_rounds: Vec<String>,
    prev_rounds: Vec<RoundUndo>,
    created_stories: Vec<String>,
    prev_stories: Vec<Story>,
    prev_applications: Vec<AppUndo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RoundUndo {
    id: String,
    application_id: String,
    kind: String,
    starts_at: Option<String>,
    minutes: Option<u32>,
    with: String,
    place: String,
    notes: String,
    state: resume_store::RoundState,
}

impl From<&Round> for RoundUndo {
    fn from(r: &Round) -> Self {
        Self {
            id: r.id.clone(),
            application_id: r.application_id.clone(),
            kind: r.kind.clone(),
            starts_at: r.starts_at.clone(),
            minutes: r.minutes,
            with: r.with.clone(),
            place: r.place.clone(),
            notes: r.notes.clone(),
            state: r.state,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppUndo {
    id: String,
    status: resume_store::AppStatus,
    url: Option<String>,
    notes: String,
}

impl From<&Application> for AppUndo {
    fn from(a: &Application) -> Self {
        Self {
            id: a.id.clone(),
            status: a.status,
            url: a.url.clone(),
            notes: a.notes.clone(),
        }
    }
}

/// Internal persisted card stored in `chat_turns.actions_json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredCard {
    id: String,
    index: u32,
    ops: Vec<IndexedOp>,
    domain: HomeActionDomain,
    breadcrumb: String,
    title: String,
    why: String,
    state: HomeActionState,
    destructive: bool,
    depends_on: Vec<String>,
    lines: Vec<HomeDiffLine>,
    tweakable: bool,
    route: Option<String>,
    result_note: Option<String>,
    #[serde(default)]
    created_refs: HashMap<usize, CreatedRef>,
    #[serde(default)]
    undo: Option<UndoSnapshot>,
}

impl StoredCard {
    fn primary_op(&self) -> &HomeAction {
        if self.ops.len() >= 2
            && self.ops[0].action.kind == HomeActionKind::BankAddSection
            && self.ops[1].action.kind == HomeActionKind::BankAddEntry
        {
            &self.ops[1].action
        } else {
            &self.ops[0].action
        }
    }

    fn primary_op_mut(&mut self) -> &mut HomeAction {
        if self.ops.len() >= 2
            && self.ops[0].action.kind == HomeActionKind::BankAddSection
            && self.ops[1].action.kind == HomeActionKind::BankAddEntry
        {
            &mut self.ops[1].action
        } else {
            &mut self.ops[0].action
        }
    }

    fn to_dto(&self) -> HomeActionCard {
        let editable = if self.tweakable && self.state == HomeActionState::Pending {
            Some(editable_fields(self.primary_op()))
        } else {
            None
        };
        HomeActionCard {
            id: self.id.clone(),
            index: self.index,
            domain: self.domain,
            breadcrumb: self.breadcrumb.clone(),
            title: self.title.clone(),
            why: self.why.clone(),
            state: self.state,
            destructive: self.destructive,
            depends_on: self.depends_on.clone(),
            lines: self.lines.clone(),
            tweakable: self.tweakable,
            editable,
            undoable: self.state == HomeActionState::Accepted && self.undo.is_some(),
            route: self.route.clone(),
            result_note: self.result_note.clone(),
        }
    }
}

// ── Thread management ───────────────────────────────────────────────────────────────────────────────────────────

pub fn threads(app: &App) -> Result<Vec<HomeThreadRow>> {
    Ok(lock(&app.store)
        .chat_threads()?
        .into_iter()
        .map(thread_row)
        .collect())
}

pub fn create_thread(app: &App) -> Result<HomeThreadRow> {
    Ok(thread_row(
        lock(&app.store).create_chat_thread(None, "New chat")?,
    ))
}

pub fn rename_thread(app: &App, thread_id: &str, title: &str) -> Result<HomeThreadRow> {
    let title = title.trim();
    if title.is_empty() {
        return Err(AppError::other("A chat needs a title"));
    }
    Ok(thread_row(
        lock(&app.store).rename_chat_thread(thread_id, title)?,
    ))
}

pub fn pin_thread(app: &App, thread_id: &str, pinned: bool) -> Result<HomeThreadRow> {
    Ok(thread_row(
        lock(&app.store).pin_chat_thread(thread_id, pinned)?,
    ))
}

pub fn delete_thread(app: &App, thread_id: &str) -> Result<Vec<HomeThreadRow>> {
    lock(&app.store).delete_chat_thread(thread_id)?;
    threads(app)
}

pub fn search_threads(app: &App, query: &str) -> Result<Vec<HomeThreadRow>> {
    Ok(lock(&app.store)
        .search_chat_threads(query)?
        .into_iter()
        .map(thread_row)
        .collect())
}

pub fn open_thread(app: &App, thread_id: &str) -> Result<HomeThreadView> {
    build_thread_view(app, thread_id)
}

// ── Sending a message ───────────────────────────────────────────────────────────────────────────────────────────

/// Sends `message` (with optional composer `mentions`) on `thread_id` (creating a new thread when `None`),
/// runs `resume_llm::home::plan` under `Feature::HomeChat` (`Role::Tailor`), validates & dry-runs all proposed
/// actions in Rust, renders a live Typst preview if a master is touched, and persists the turn to SQLite.
pub async fn send(
    app: &Arc<App>,
    thread_id: Option<String>,
    message: String,
    mentions: Vec<HomeMention>,
) -> Result<HomeThreadView> {
    let message = message.trim().to_owned();
    if message.is_empty() {
        return Err(AppError::other("Write a message first"));
    }

    let (thread_id, is_first_turn, packed_input) = {
        let app_ref = Arc::clone(app);
        let msg = message.clone();
        let mnts = mentions.clone();
        blocking(&app_ref, move |app| {
            let tid = match thread_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(id) => {
                    if lock(&app.store).chat_thread(id)?.is_none() {
                        return Err(AppError::missing("This chat was deleted"));
                    }
                    id.to_owned()
                }
                None => lock(&app.store)
                    .create_chat_thread(None, &fallback_title(&msg))?
                    .id,
            };
            let existing_turns = lock(&app.store).chat_turns(&tid)?;
            let is_first = existing_turns.is_empty();
            let packed = pack_context(app, &existing_turns, &mnts, &msg)?;
            Ok((tid, is_first, packed))
        })
        .await?
    };

    let route = app.route(Feature::HomeChat);
    let llm = app.llm(&route, Feature::HomeChat).await?;
    let model_asked = route.model.clone();
    let agent_name = crate::usage::name(&crate::dto::Agent::from(route.agent));
    let job_key = format!("home:{thread_id}");

    let (plan, out) = model_call(app, &job_key, Stage::Instructing, async move {
        let schema = home::schema();
        let out = llm
            .structured(
                resume_llm::Call {
                    system: home::PROMPT,
                    input: &packed_input,
                    model: Some(&model_asked),
                },
                &schema,
            )
            .await?;
        let mut reply: HomeReply =
            serde_json::from_value(out.value.clone()).map_err(|e| resume_llm::LlmError::Decode {
                target: "HomeReply",
                message: e.to_string(),
                output: out.clone(),
            })?;
        reply.title = reply.title.trim().to_owned();
        reply.reply = reply.reply.trim().to_owned();
        for a in &mut reply.actions {
            trim_action(a);
        }
        for s in &mut reply.skipped {
            s.what = s.what.trim().to_owned();
            s.why = s.why.trim().to_owned();
        }
        reply.questions = reply
            .questions
            .into_iter()
            .map(|q| q.trim().to_owned())
            .filter(|q| !q.is_empty())
            .collect();
        Ok((reply, out))
    })
    .await?;

    let served_model = out
        .served(&route.model)
        .unwrap_or(&route.model)
        .to_owned();
    app.note_served(&route.model, &out);
    let latency_ms = out.latency().as_millis() as u64;

    let tid = thread_id.clone();
    blocking(app, move |app| {
        persist_planned_turn(
            app,
            &tid,
            is_first_turn,
            &message,
            &mentions,
            &agent_name,
            &served_model,
            latency_ms,
            plan,
        )
    })
    .await
}

/// Validates and dry-runs `plan` against the current store, coalesces `bank.add_section` + `bank.add_entry`,
/// saves the turn to SQLite, and returns the updated `HomeThreadView` (with live Typst preview if applicable).
/// Separated from `send()` so unit/integration tests can exercise the full planner → dry-run → accept → undo
/// pipeline deterministically without invoking a live LLM CLI.
#[allow(clippy::too_many_arguments)]
pub(crate) fn persist_planned_turn(
    app: &App,
    thread_id: &str,
    is_first_turn: bool,
    ask: &str,
    mentions: &[HomeMention],
    agent: &str,
    model: &str,
    latency_ms: u64,
    plan: HomeReply,
) -> Result<HomeThreadView> {
    let (cards, mut skipped, preview_master_id) = validate_and_build_cards(app, &plan.actions)?;
    for s in plan.skipped {
        skipped.push(HomeSkipped {
            what: s.what,
            why: s.why,
        });
    }

    let mentions_json = serde_json::to_string(mentions)?;
    let actions_json = serde_json::to_string(&cards)?;
    let skipped_json = serde_json::to_string(&skipped)?;
    let questions_json = serde_json::to_string(&plan.questions)?;
    let new_title = if !plan.title.is_empty() {
        Some(plan.title.as_str())
    } else if is_first_turn {
        Some(ask)
    } else {
        None
    };
    let clean_title = new_title.map(fallback_title);

    lock(&app.store).append_chat_turn(
        thread_id,
        ask,
        &mentions_json,
        agent,
        model,
        latency_ms,
        &plan.reply,
        &actions_json,
        &skipped_json,
        &questions_json,
        preview_master_id.as_deref(),
        clean_title.as_deref(),
    )?;

    build_thread_view(app, thread_id)
}

// ── Accept, Reject, Tweak, Undo ─────────────────────────────────────────────────────────────────────────────────

/// Accepts `card_ids` (or every pending card when `card_ids` is empty) on `turn_id` in dependency order,
/// persisting bank/master/job/round/story changes and storing an exact `UndoSnapshot` on each accepted card.
pub async fn accept(
    app: &Arc<App>,
    turn_id: &str,
    card_ids: Vec<String>,
) -> Result<HomeThreadView> {
    let (turn, mut cards) = {
        let tid = turn_id.to_owned();
        blocking(app, move |app| load_turn_cards(app, &tid)).await?
    };

    let targets = resolve_accept_order(&cards, &card_ids)?;
    if targets.is_empty() {
        let tid = turn.thread_id.clone();
        return blocking(app, move |app| build_thread_view(app, &tid)).await;
    }

    // Seed `$new:<idx>` refs from cards already accepted earlier on this turn.
    let mut refs: HashMap<usize, CreatedRef> = HashMap::new();
    for c in &cards {
        if c.state == HomeActionState::Accepted {
            refs.extend(c.created_refs.clone());
        }
    }

    let mut preview_master = turn.preview_master_id.clone();

    for idx in targets {
        let ops = cards[idx].ops.clone();
        let has_job_add = ops.iter().any(|op| op.action.kind == HomeActionKind::JobAdd);
        if has_job_add {
            // `jobs::add_job` is async (may fetch URL).
            let mut card_refs = HashMap::new();
            let mut route = None;
            let mut note = None;
            for op in &ops {
                let raw = if !op.action.url.is_empty() {
                    op.action.url.clone()
                } else {
                    op.action.text.clone()
                };
                let row = jobs::add_job(app, &raw).await?;
                route = Some(format!("/jobs/{}", row.id));
                note = Some(format!("Added {} — {}", row.company, row.role));
                card_refs.insert(op.orig_index, CreatedRef::Entry(row.id));
            }
            refs.extend(card_refs.clone());
            cards[idx].state = HomeActionState::Accepted;
            cards[idx].created_refs = card_refs;
            cards[idx].route = route;
            cards[idx].result_note = note;
            cards[idx].undo = None;
        } else {
            let refs_in = refs.clone();
            let outcome = blocking(app, move |app| apply_card_sync(app, &ops, refs_in)).await?;
            refs.extend(outcome.created_refs.clone());
            if let Some(m) = outcome.touched_master {
                preview_master = Some(m);
            }
            cards[idx].state = HomeActionState::Accepted;
            cards[idx].created_refs = outcome.created_refs;
            cards[idx].undo = outcome.undo;
            if outcome.route.is_some() {
                cards[idx].route = outcome.route;
            }
            if outcome.result_note.is_some() {
                cards[idx].result_note = outcome.result_note;
            }
        }
    }

    let tid = turn.thread_id.clone();
    let turn_id_owned = turn.id.clone();
    blocking(app, move |app| {
        let json = serde_json::to_string(&cards)?;
        lock(&app.store).update_chat_turn_actions(
            &turn_id_owned,
            &json,
            preview_master.as_deref(),
        )?;
        build_thread_view(app, &tid)
    })
    .await
}

/// Rejects `card_ids` (or every pending card when `card_ids` is empty) on `turn_id`.
pub fn reject(app: &App, turn_id: &str, card_ids: &[String]) -> Result<HomeThreadView> {
    let (turn, mut cards) = load_turn_cards(app, turn_id)?;
    let set: HashSet<&str> = card_ids.iter().map(String::as_str).collect();
    for c in &mut cards {
        if c.state == HomeActionState::Pending && (set.is_empty() || set.contains(c.id.as_str())) {
            c.state = HomeActionState::Rejected;
        }
    }
    let json = serde_json::to_string(&cards)?;
    lock(&app.store).update_chat_turn_actions(
        &turn.id,
        &json,
        turn.preview_master_id.as_deref(),
    )?;
    build_thread_view(app, &turn.thread_id)
}

/// Applies inline `Tweak [T]` edits (`patch`) to a pending card, re-validates via dry-run, and refreshes preview.
pub fn tweak(
    app: &App,
    turn_id: &str,
    card_id: &str,
    patch: HomeActionPatch,
) -> Result<HomeThreadView> {
    let (turn, mut cards) = load_turn_cards(app, turn_id)?;
    let pos = cards
        .iter()
        .position(|c| c.id == card_id)
        .ok_or_else(|| AppError::missing("That proposed change wasn't found"))?;
    if cards[pos].state != HomeActionState::Pending {
        return Err(AppError::other("Only pending changes can be tweaked"));
    }
    if !cards[pos].tweakable {
        return Err(AppError::other("This change doesn't have editable fields"));
    }
    {
        let op = cards[pos].primary_op_mut();
        if let Some(v) = patch.title {
            op.title = v.trim().to_owned();
        }
        if let Some(v) = patch.subtitle {
            op.subtitle = v.trim().to_owned();
        }
        if let Some(v) = patch.place {
            op.place = v.trim().to_owned();
        }
        if let Some(v) = patch.dates {
            op.dates = v.trim().to_owned();
        }
        if let Some(v) = patch.url {
            op.url = v.trim().to_owned();
        }
        if let Some(v) = patch.text {
            op.text = v.trim().to_owned();
        }
        if let Some(v) = patch.items {
            op.items = v
                .into_iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(v) = patch.remove_items {
            op.remove_items = v
                .into_iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(v) = patch.tags {
            op.tags = v
                .into_iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }

    // Re-validate every pending card with the tweaked fields and rebuild display lines for the tweaked card.
    let (bank, masters) = snapshot_bank_and_masters(app)?;
    let mut draft_bank = bank;
    let mut draft_masters = masters;
    let mut refs: HashMap<usize, CreatedRef> = HashMap::new();
    for c in &cards {
        if c.state == HomeActionState::Accepted {
            refs.extend(c.created_refs.clone());
        }
    }
    for (i, c) in cards.iter_mut().enumerate() {
        if c.state != HomeActionState::Pending {
            continue;
        }
        let mut op_refs = Vec::new();
        for op in &c.ops {
            let created = dry_run_single_op(
                app,
                &mut draft_bank,
                &mut draft_masters,
                &refs,
                &op.action,
            )?;
            if let Some(r) = created {
                refs.insert(op.orig_index, r.clone());
                op_refs.push((op.orig_index, r));
            }
        }
        if i == pos {
            refresh_card_presentation(c, draft_bank.as_ref(), &draft_masters, &refs);
        }
        let _ = op_refs;
    }

    let json = serde_json::to_string(&cards)?;
    lock(&app.store).update_chat_turn_actions(
        &turn.id,
        &json,
        turn.preview_master_id.as_deref(),
    )?;
    build_thread_view(app, &turn.thread_id)
}

/// Undoes accepted `card_ids` (in reverse order) on `turn_id`, restoring exact prior bank/master revisions,
/// rounds, stories, and applications.
pub fn undo(app: &App, turn_id: &str, card_ids: &[String]) -> Result<HomeThreadView> {
    let (turn, mut cards) = load_turn_cards(app, turn_id)?;
    let set: HashSet<&str> = card_ids.iter().map(String::as_str).collect();
    let mut to_undo: Vec<usize> = cards
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.state == HomeActionState::Accepted
                && c.undo.is_some()
                && (set.is_empty() || set.contains(c.id.as_str()))
        })
        .map(|(i, _)| i)
        .collect();
    // Reverse order so dependent edits unwind cleanly.
    to_undo.reverse();

    let mut touched_csv = false;
    for idx in to_undo {
        let Some(snap) = cards[idx].undo.take() else {
            continue;
        };
        {
            let store = lock(&app.store);
            if let Some(rev) = &snap.prev_bank_rev
                && let Some(old_bank) = store.bank_at(&Rev(rev.clone()))?
            {
                store.put_bank(&old_bank)?;
            }
            for (mid, rev) in &snap.prev_master_revs {
                if let Some(old_master) = store.master_at(mid, &Rev(rev.clone()))? {
                    store.put_master(&old_master)?;
                }
            }
            for mid in &snap.created_masters {
                let _ = store.delete_master(mid);
            }
            for rid in &snap.created_rounds {
                let _ = store.delete_round(rid);
            }
            for r in &snap.prev_rounds {
                let _ = store.put_round(&Round {
                    id: r.id.clone(),
                    application_id: r.application_id.clone(),
                    kind: r.kind.clone(),
                    starts_at: r.starts_at.clone(),
                    minutes: r.minutes,
                    with: r.with.clone(),
                    place: r.place.clone(),
                    notes: r.notes.clone(),
                    state: r.state,
                    debriefed_at: None,
                    updated_at: String::new(),
                });
            }
            for sid in &snap.created_stories {
                let _ = store.delete_story(sid);
            }
            for s in &snap.prev_stories {
                let _ = store.put_story(s);
            }
            for a_old in &snap.prev_applications {
                if let Some(mut cur) = store.application(&a_old.id)? {
                    cur.status = a_old.status;
                    cur.url.clone_from(&a_old.url);
                    cur.notes.clone_from(&a_old.notes);
                    store.put_application(&cur)?;
                    touched_csv = true;
                }
            }
        }
        cards[idx].state = HomeActionState::Undone;
        cards[idx].result_note = Some("Undone".to_owned());
    }
    if touched_csv {
        let _ = export::write_csv(app);
    }

    let json = serde_json::to_string(&cards)?;
    lock(&app.store).update_chat_turn_actions(
        &turn.id,
        &json,
        turn.preview_master_id.as_deref(),
    )?;
    build_thread_view(app, &turn.thread_id)
}

// ── Context packing ─────────────────────────────────────────────────────────────────────────────────────────────

fn pack_context(
    app: &App,
    existing_turns: &[ChatTurnRow],
    mentions: &[HomeMention],
    message: &str,
) -> Result<String> {
    let now = Local::now();
    let tz = iana_time_zone::get_timezone().unwrap_or_default();
    let today = if tz.is_empty() {
        format!(
            "{} ({}), {}",
            now.format("%Y-%m-%d"),
            now.format("%A"),
            now.format("%:z")
        )
    } else {
        format!(
            "{} ({}), {}, {tz}",
            now.format("%Y-%m-%d"),
            now.format("%A"),
            now.format("%:z")
        )
    };

    let lib = app.masters_now()?;
    let bank = lib.as_ref().map(|l| &l.bank.1);
    let masters: Vec<HomeMasterSummary<'_>> = lib
        .as_ref()
        .map(|l| {
            l.masters
                .iter()
                .map(|(_, m, page)| HomeMasterSummary {
                    master: m,
                    pages: page.facts.pages,
                })
                .collect()
        })
        .unwrap_or_default();

    let (applications, stories_list) = {
        let store = lock(&app.store);
        let mut next = store.next_rounds()?;
        let apps = store
            .applications()?
            .into_iter()
            .take(15)
            .map(|a| {
                let nr = next.remove(&a.id).map(|r| match r.starts_at {
                    Some(ts) => format!("{} {ts}", r.kind),
                    None => r.kind,
                });
                HomeAppSummary {
                    id: a.id,
                    company: a.company,
                    role: a.role,
                    status: a.status.as_str().to_owned(),
                    next_round: nr,
                }
            })
            .collect::<Vec<_>>();
        let sts = store
            .stories()?
            .into_iter()
            .map(|s| HomeStorySummary {
                id: s.id,
                title: s.title,
                entry_id: s.entry,
                themes: s
                    .themes
                    .iter()
                    .map(|t| format!("{t:?}").to_lowercase())
                    .collect(),
            })
            .collect::<Vec<_>>();
        (apps, sts)
    };

    let history: Vec<HomeTurnSummary> = existing_turns
        .iter()
        .map(|t| {
            let cards: Vec<StoredCard> = serde_json::from_str(&t.actions_json).unwrap_or_default();
            let summary = cards
                .iter()
                .map(|c| format!("{} ({:?})", c.title, c.state))
                .collect();
            HomeTurnSummary {
                ask: t.ask.clone(),
                reply: t.reply.clone(),
                actions_summary: summary,
            }
        })
        .collect();

    let mention_summaries: Vec<HomeMentionSummary> = mentions
        .iter()
        .map(|m| HomeMentionSummary {
            kind: mention_kind_str(m.kind).to_owned(),
            id: m.id.clone(),
            label: m.label.clone(),
        })
        .collect();

    Ok(home::input(&HomeInput {
        today: &today,
        bank,
        masters: &masters,
        applications: &applications,
        stories: &stories_list,
        history: &history,
        mentions: &mention_summaries,
        message,
    }))
}

// ── Dry-run validation & card construction ──────────────────────────────────────────────────────────────────────

fn validate_and_build_cards(
    app: &App,
    actions: &[HomeAction],
) -> Result<(Vec<StoredCard>, Vec<HomeSkipped>, Option<String>)> {
    let (mut draft_bank, mut draft_masters) = snapshot_bank_and_masters(app)?;
    let mut refs: HashMap<usize, CreatedRef> = HashMap::new();
    let mut valid_ops: Vec<(usize, HomeAction, Option<CreatedRef>, Option<String>)> = Vec::new();
    let mut skipped: Vec<HomeSkipped> = Vec::new();
    let mut preview_master: Option<String> = None;

    for (idx, action) in actions.iter().enumerate() {
        let touched = master_touched_by(action, &refs);
        match dry_run_single_op(app, &mut draft_bank, &mut draft_masters, &refs, action) {
            Ok(created) => {
                let effective_master = match (&created, action.kind) {
                    (Some(CreatedRef::Master(id)), HomeActionKind::MasterCreate) => {
                        Some(id.clone())
                    }
                    _ => touched,
                };
                if let Some(m) = effective_master.as_ref() {
                    preview_master = Some(m.clone());
                }
                if let Some(r) = created.as_ref() {
                    refs.insert(idx, r.clone());
                }
                valid_ops.push((idx, action.clone(), created, effective_master));
            }
            Err(e) => {
                skipped.push(HomeSkipped {
                    what: describe_action_short(action),
                    why: e.message,
                });
            }
        }
    }

    // Coalesce `bank.add_section` (orig_index `s_idx`) + its immediately following `bank.add_entry` referencing
    // `$new:<s_idx>` into one reviewable ActionCard.
    let mut cards: Vec<StoredCard> = Vec::new();
    let mut orig_to_card_id: HashMap<usize, String> = HashMap::new();
    let mut i = 0;
    while i < valid_ops.len() {
        let card_num = cards.len() as u32 + 1;
        let card_id = format!("c{}", cards.len());
        let (orig_idx, ref act, _, _) = valid_ops[i];

        let coalesced = if act.kind == HomeActionKind::BankAddSection
            && i + 1 < valid_ops.len()
            && valid_ops[i + 1].1.kind == HomeActionKind::BankAddEntry
            && valid_ops[i + 1].1.target_id == format!("$new:{orig_idx}")
        {
            let (entry_idx, ref entry_act, _, _) = valid_ops[i + 1];
            orig_to_card_id.insert(orig_idx, card_id.clone());
            orig_to_card_id.insert(entry_idx, card_id.clone());
            let mut card = build_coalesced_section_entry_card(
                &card_id,
                card_num,
                IndexedOp {
                    orig_index: orig_idx,
                    action: act.clone(),
                },
                IndexedOp {
                    orig_index: entry_idx,
                    action: entry_act.clone(),
                },
            );
            card.depends_on = collect_dependencies(&card.ops, &orig_to_card_id, &card_id);
            cards.push(card);
            i += 2;
            true
        } else {
            false
        };

        if !coalesced {
            orig_to_card_id.insert(orig_idx, card_id.clone());
            let ops = vec![IndexedOp {
                orig_index: orig_idx,
                action: act.clone(),
            }];
            let depends_on = collect_dependencies(&ops, &orig_to_card_id, &card_id);
            let card = build_single_card(
                &card_id,
                card_num,
                ops,
                depends_on,
                draft_bank.as_ref(),
                &draft_masters,
                &refs,
            );
            cards.push(card);
            i += 1;
        }
    }

    Ok((cards, skipped, preview_master))
}

fn collect_dependencies(
    ops: &[IndexedOp],
    orig_to_card_id: &HashMap<usize, String>,
    self_card_id: &str,
) -> Vec<String> {
    let mut deps = Vec::new();
    let mut check = |s: &str| {
        if let Some(idx) = parse_new_ref(s)
            && let Some(cid) = orig_to_card_id.get(&idx)
            && cid != self_card_id
            && !deps.contains(cid)
        {
            deps.push(cid.clone());
        }
    };
    for op in ops {
        check(&op.action.target_id);
        check(&op.action.secondary_id);
        check(&op.action.after_id);
        for item in &op.action.items {
            check(item);
        }
    }
    deps
}

fn dry_run_single_op(
    app: &App,
    bank: &mut Option<Bank>,
    masters: &mut Vec<Master>,
    refs: &HashMap<usize, CreatedRef>,
    action: &HomeAction,
) -> Result<Option<CreatedRef>> {
    match action.kind {
        HomeActionKind::BankAddSection => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let kind = parse_section_kind(&action.op)?;
            let id = bank_ops::add_section(b, kind, &action.title)
                .map_err(|e| AppError::other(e.to_string()))?;
            Ok(Some(CreatedRef::Section(id)))
        }
        HomeActionKind::BankAddEntry => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let sec_id = resolve_id(&action.target_id, refs)?;
            let draft = entry_draft_from_action(action);
            let id = bank_ops::add_entry_full(b, &sec_id, draft)
                .map_err(|e| AppError::other(e.to_string()))?;
            Ok(Some(CreatedRef::Entry(id)))
        }
        HomeActionKind::BankEditEntry => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let entry_id = resolve_id(&action.target_id, refs)?;
            let patch = entry_patch_from_action(action);
            bank_ops::edit_entry_partial(b, &entry_id, patch)
                .map_err(|e| AppError::other(e.to_string()))?;
            Ok(None)
        }
        HomeActionKind::BankAddBullet => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let entry_id = resolve_id(&action.target_id, refs)?;
            let bid = variants::add_bullet(b, &entry_id, &action.text)
                .map_err(|e| AppError::other(e.to_string()))?;
            if !action.items.is_empty() {
                variants::set_skills(b, &bid, &action.items)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            Ok(Some(CreatedRef::Bullet(bid)))
        }
        HomeActionKind::BankEditBullet => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let bullet_id = resolve_id(&action.target_id, refs)?;
            if !action.text.is_empty() {
                variants::set_wording(b, &bullet_id, None, &action.text)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            if !action.items.is_empty() {
                variants::set_skills(b, &bullet_id, &action.items)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            if action.text.is_empty() && action.items.is_empty() {
                return Err(AppError::other("Provide updated bullet wording or skills"));
            }
            Ok(None)
        }
        HomeActionKind::BankAddVariant => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let bullet_id = resolve_id(&action.target_id, refs)?;
            let v_idx = variants::add_variant(b, &bullet_id, &action.text)
                .map_err(|e| AppError::other(e.to_string()))?;
            Ok(Some(CreatedRef::Variant(v_idx)))
        }
        HomeActionKind::BankAddFact => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let entry_id = resolve_id(&action.target_id, refs)?;
            let source = FactSource {
                kind: FactKind::Edit,
                at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
                posting: None,
                company: None,
            };
            facts::add_fact(b, &entry_id, &action.text, &action.items, source)
                .map_err(|e| AppError::other(e.to_string()))?;
            Ok(None)
        }
        HomeActionKind::BankAddSkills => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let group_id = if !action.target_id.is_empty() {
                let gid = resolve_id(&action.target_id, refs)?;
                bank_ops::add_skills(b, SkillTarget::Group(&gid), &action.items)
                    .map_err(|e| AppError::other(e.to_string()))?
                    .0
            } else {
                let sec = if !action.secondary_id.is_empty() {
                    Some(resolve_id(&action.secondary_id, refs)?)
                } else {
                    None
                };
                let label = if action.title.is_empty() {
                    "Skills"
                } else {
                    action.title.as_str()
                };
                bank_ops::add_skills(
                    b,
                    SkillTarget::ByLabel {
                        section: sec.as_deref(),
                        label,
                    },
                    &action.items,
                )
                .map_err(|e| AppError::other(e.to_string()))?
                .0
            };
            Ok(Some(CreatedRef::Group(group_id)))
        }
        HomeActionKind::BankRemoveSkills => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            let gid = resolve_id(&action.target_id, refs)?;
            bank_ops::remove_skills(b, masters, &gid, &action.items)
                .map_err(|e| AppError::other(e.to_string()))?;
            Ok(None)
        }
        HomeActionKind::BankSetSummary => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            bank_ops::set_summary(b, &action.text).map_err(|e| AppError::other(e.to_string()))?;
            Ok(None)
        }
        HomeActionKind::BankEditContact => {
            let b = bank.as_mut().ok_or_else(AppError::no_bank)?;
            if action.op.eq_ignore_ascii_case("remove") {
                if action.text.is_empty() {
                    return Err(AppError::other("Name which contact item to remove"));
                }
                bank_ops::remove_contact(b, &action.text);
            } else {
                if action.text.is_empty() {
                    return Err(AppError::other("A contact item needs display text"));
                }
                bank_ops::upsert_contact(
                    b,
                    &[Contact {
                        text: action.text.clone(),
                        url: action.url.clone(),
                    }],
                )
                .map_err(|e| AppError::other(e.to_string()))?;
            }
            Ok(None)
        }
        HomeActionKind::MasterCreate => {
            let b = bank.as_ref().ok_or_else(AppError::no_bank)?;
            let ids: Vec<String> = masters.iter().map(|m| m.id.clone()).collect();
            let template = if action.subtitle.is_empty() {
                DEFAULT_TEMPLATE
            } else {
                action.subtitle.as_str()
            };
            if !resume_render::Template::BUILT_IN.contains(&template) {
                return Err(AppError::other(format!("There's no template “{template}”")));
            }
            let page_limit = action.number.unwrap_or(1);
            let source = if !action.secondary_id.is_empty() {
                let src_id = resolve_id(&action.secondary_id, refs)?;
                Some(
                    masters
                        .iter()
                        .find(|m| m.id == src_id)
                        .ok_or_else(|| AppError::missing(format!("No resume “{src_id}”")))?,
                )
            } else {
                None
            };
            let created = master_ops::create_master(&ids, &action.title, template, page_limit, source)
                .map_err(|e| AppError::other(e.to_string()))?;
            resolve(b, &created)?;
            let id = created.id.clone();
            masters.push(created);
            Ok(Some(CreatedRef::Master(id)))
        }
        HomeActionKind::MasterSetVisibility => {
            let b = bank.as_ref().ok_or_else(AppError::no_bank)?;
            let mid = resolve_id(&action.target_id, refs)?;
            let master = masters
                .iter_mut()
                .find(|m| m.id == mid)
                .ok_or_else(|| AppError::missing(format!("No resume “{mid}”")))?;
            let after = if !action.after_id.is_empty() {
                Some(resolve_id(&action.after_id, refs)?)
            } else {
                None
            };
            match action.op.as_str() {
                "include_section" => {
                    let sec = resolve_id(&action.secondary_id, refs)?;
                    master_ops::include_section(b, master, &sec, after.as_deref())
                }
                "exclude_section" => {
                    let sec = resolve_id(&action.secondary_id, refs)?;
                    master_ops::exclude_section(master, &sec);
                    Ok(())
                }
                "include_entry" => {
                    let eid = resolve_id(&action.secondary_id, refs)?;
                    let picks: Option<Vec<MasterBullet>> = if action.items.is_empty() {
                        None
                    } else {
                        let mut bs = Vec::new();
                        for raw in &action.items {
                            let bid = resolve_id(raw, refs)?;
                            bs.push(MasterBullet {
                                id: bid,
                                variant: None,
                            });
                        }
                        Some(bs)
                    };
                    // `after_id` can name a section or an entry in the bank.
                    let (after_sec, after_ent) = split_after_anchor(b, after.as_deref());
                    master_ops::include_entry(
                        b,
                        master,
                        &eid,
                        picks.as_deref(),
                        after_sec.as_deref(),
                        after_ent.as_deref(),
                    )
                }
                "exclude_entry" => {
                    let eid = resolve_id(&action.secondary_id, refs)?;
                    master_ops::exclude_entry(master, &eid);
                    Ok(())
                }
                "include_bullet" => {
                    let bid = resolve_id(&action.secondary_id, refs)?;
                    let variant = resolve_variant_index(action, refs);
                    master_ops::include_bullet(b, master, &bid, variant)
                }
                "exclude_bullet" => {
                    let bid = resolve_id(&action.secondary_id, refs)?;
                    master_ops::exclude_bullet(master, &bid);
                    Ok(())
                }
                "set_skills" => {
                    let gid = resolve_id(&action.secondary_id, refs)?;
                    master_ops::set_master_skills(
                        b,
                        master,
                        &gid,
                        &action.items,
                        &action.remove_items,
                        after.as_deref(),
                    )
                }
                "reorder_sections" => {
                    let mut order = Vec::new();
                    for s in &action.items {
                        order.push(resolve_id(s, refs)?);
                    }
                    master_ops::reorder_sections(master, &order);
                    Ok(())
                }
                "reorder_entries" => {
                    let sec = resolve_id(&action.secondary_id, refs)?;
                    let mut order = Vec::new();
                    for e in &action.items {
                        order.push(resolve_id(e, refs)?);
                    }
                    master_ops::reorder_entries(master, &sec, &order)
                }
                other => {
                    return Err(AppError::other(format!(
                        "Unknown master visibility operation “{other}”"
                    )));
                }
            }
            .map_err(|e| AppError::other(e.to_string()))?;
            resolve(b, master)?;
            Ok(None)
        }
        HomeActionKind::MasterSetOptions => {
            let mid = resolve_id(&action.target_id, refs)?;
            let master = masters
                .iter_mut()
                .find(|m| m.id == mid)
                .ok_or_else(|| AppError::missing(format!("No resume “{mid}”")))?;
            if !action.subtitle.is_empty() {
                if !resume_render::Template::BUILT_IN.contains(&action.subtitle.as_str()) {
                    return Err(AppError::other(format!(
                        "There's no template “{}”",
                        action.subtitle
                    )));
                }
                master.template.clone_from(&action.subtitle);
            }
            if let Some(limit) = action.number {
                if !(1..=2).contains(&limit) {
                    return Err(AppError::other("A resume takes 1 or 2 pages"));
                }
                master.page_limit = limit;
            }
            Ok(None)
        }
        HomeActionKind::MasterExportPdf => {
            let mid = resolve_id(&action.target_id, refs)?;
            if !masters.iter().any(|m| m.id == mid) {
                return Err(AppError::missing(format!("No resume “{mid}”")));
            }
            Ok(None)
        }
        HomeActionKind::JobAdd => {
            if action.url.is_empty() && action.text.is_empty() {
                return Err(AppError::other("Provide a job URL or posting text"));
            }
            Ok(None)
        }
        HomeActionKind::AppUpdate => {
            let store = lock(&app.store);
            if store.application(&action.target_id)?.is_none() {
                return Err(AppError::missing(format!(
                    "No application “{}”",
                    action.target_id
                )));
            }
            if !action.op.is_empty() {
                parse_app_status(&action.op)?;
            }
            Ok(None)
        }
        HomeActionKind::RoundSave => {
            let store = lock(&app.store);
            if store.application(&action.target_id)?.is_none() {
                return Err(AppError::missing(format!(
                    "No application “{}”",
                    action.target_id
                )));
            }
            if !action.dates.is_empty()
                && chrono::DateTime::parse_from_rfc3339(&action.dates).is_err()
            {
                return Err(AppError::other(format!(
                    "“{}” isn't a valid date and time",
                    action.dates
                )));
            }
            if let Some(mins) = action.number
                && !(1..=600).contains(&mins)
            {
                return Err(AppError::other("A round lasts from 1 minute to 10 hours"));
            }
            Ok(None)
        }
        HomeActionKind::StorySave => {
            if action.title.is_empty() {
                return Err(AppError::other("A story needs a title"));
            }
            if action.situation.is_empty()
                && action.task.is_empty()
                && action.action.is_empty()
                && action.result.is_empty()
            {
                return Err(AppError::other("Add at least one STAR part to the story"));
            }
            Ok(None)
        }
        HomeActionKind::UiNavigate => {
            if !action.place.starts_with('/') {
                return Err(AppError::other("Navigation route must start with /"));
            }
            Ok(None)
        }
    }
}

struct SyncApplyOutcome {
    created_refs: HashMap<usize, CreatedRef>,
    undo: Option<UndoSnapshot>,
    touched_master: Option<String>,
    route: Option<String>,
    result_note: Option<String>,
}

fn apply_card_sync(
    app: &App,
    ops: &[IndexedOp],
    mut refs: HashMap<usize, CreatedRef>,
) -> Result<SyncApplyOutcome> {
    let mut created_refs: HashMap<usize, CreatedRef> = HashMap::new();
    let mut undo = UndoSnapshot::default();
    let mut undo_has_changes = false;
    let mut touched_master: Option<String> = None;
    let mut route: Option<String> = None;
    let mut result_note: Option<String> = None;

    // Load live bank & masters once for bank/master ops.
    let (prev_bank_rev, mut bank, prev_master_map, mut masters) = {
        let store = lock(&app.store);
        let (prev_b_rev, b) = match store.bank()? {
            Some((r, b)) => (Some(r.0), Some(b)),
            None => (None, None),
        };
        let ms = store.masters()?;
        let mut rev_map: HashMap<String, String> = HashMap::new();
        let mut m_vec = Vec::with_capacity(ms.len());
        for (r, m) in ms {
            rev_map.insert(m.id.clone(), r.0);
            m_vec.push(m);
        }
        (prev_b_rev, b, rev_map, m_vec)
    };
    let bank_before = bank.clone();
    let masters_before = masters.clone();

    let mut bank_or_master_mutated = false;

    for op in ops {
        let a = &op.action;
        match a.kind {
            HomeActionKind::BankAddSection
            | HomeActionKind::BankAddEntry
            | HomeActionKind::BankEditEntry
            | HomeActionKind::BankAddBullet
            | HomeActionKind::BankEditBullet
            | HomeActionKind::BankAddVariant
            | HomeActionKind::BankAddFact
            | HomeActionKind::BankAddSkills
            | HomeActionKind::BankRemoveSkills
            | HomeActionKind::BankSetSummary
            | HomeActionKind::BankEditContact
            | HomeActionKind::MasterCreate
            | HomeActionKind::MasterSetVisibility
            | HomeActionKind::MasterSetOptions => {
                let maybe_m = master_touched_by(a, &refs);
                let created = dry_run_single_op(app, &mut bank, &mut masters, &refs, a)?;
                if let Some(ref r) = created {
                    if let CreatedRef::Master(id) = r {
                        touched_master = Some(id.clone());
                    }
                    refs.insert(op.orig_index, r.clone());
                    created_refs.insert(op.orig_index, r.clone());
                } else if let Some(m) = maybe_m {
                    touched_master = Some(m);
                }
                bank_or_master_mutated = true;
            }
            HomeActionKind::MasterExportPdf => {
                let mid = resolve_id(&a.target_id, &refs)?;
                let exported = export::export_master_pdf(app, &mid)?;
                touched_master = Some(mid);
                result_note = Some(format!(
                    "Exported {} ({} page{})",
                    exported.file_name,
                    exported.pages,
                    if exported.pages == 1 { "" } else { "s" }
                ));
            }
            HomeActionKind::AppUpdate => {
                let store = lock(&app.store);
                let existing = store
                    .application(&a.target_id)?
                    .ok_or_else(|| AppError::missing("This application was deleted"))?;
                undo.prev_applications.push(AppUndo::from(&existing));
                undo_has_changes = true;
                let mut updated = existing.clone();
                if !a.text.is_empty() {
                    updated.notes.clone_from(&a.text);
                }
                if !a.url.is_empty() && updated.posting_id.is_none() {
                    updated.url = Some(jobs::link(&a.url)?);
                }
                let new_status = if !a.op.is_empty() {
                    Some(parse_app_status(&a.op)?)
                } else {
                    None
                };
                if let Some(st) = new_status {
                    updated.status = st.into();
                }
                store.put_application(&updated)?;
                drop(store);
                export::write_csv(app)?;
                if let Some(pid) = &updated.posting_id {
                    route = Some(format!("/jobs/{pid}"));
                }
                result_note = Some(format!("Updated {}", updated.company));
            }
            HomeActionKind::RoundSave => {
                let existing_round = if !a.secondary_id.is_empty() {
                    lock(&app.store).round(&a.secondary_id)?
                } else {
                    None
                };
                let prev_app = lock(&app.store).application(&a.target_id)?;
                if let Some(pa) = &prev_app {
                    undo.prev_applications.push(AppUndo::from(pa));
                }
                if let Some(er) = &existing_round {
                    undo.prev_rounds.push(RoundUndo::from(er));
                }
                let round_id = existing_round
                    .as_ref()
                    .map(|r| r.id.clone())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let draft = RoundDraft {
                    id: Some(round_id.clone()),
                    kind: parse_round_kind(&a.op),
                    starts_at: (!a.dates.is_empty()).then(|| a.dates.clone()),
                    minutes: a.number,
                    with: a.subtitle.clone(),
                    place: a.place.clone(),
                    notes: a.text.clone(),
                };
                let rv = rounds::save_round(app, &a.target_id, draft)?;
                if existing_round.is_none() {
                    undo.created_rounds.push(round_id);
                }
                undo_has_changes = true;
                if let Some(job) = rv.application.job {
                    route = Some(format!("/jobs/{job}"));
                }
                result_note = Some(format!("Saved round for {}", rv.application.company));
            }
            HomeActionKind::StorySave => {
                let existing_story = if !a.target_id.is_empty() {
                    lock(&app.store).story(&a.target_id)?
                } else {
                    None
                };
                if let Some(es) = &existing_story {
                    undo.prev_stories.push(es.clone());
                }
                let story_id = existing_story
                    .as_ref()
                    .map(|s| s.id.clone())
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                let entry_id = if !a.secondary_id.is_empty() {
                    Some(resolve_id(&a.secondary_id, &refs)?)
                } else {
                    None
                };
                let mut bullets = Vec::new();
                for bid in &a.items {
                    bullets.push(resolve_id(bid, &refs)?);
                }
                let draft = StoryDraft {
                    id: Some(story_id.clone()),
                    title: a.title.clone(),
                    entry: entry_id,
                    bullets,
                    facts: vec![],
                    situation: a.situation.clone(),
                    task: a.task.clone(),
                    action: a.action.clone(),
                    result: a.result.clone(),
                    skills: vec![],
                    themes: a.tags.iter().filter_map(|t| parse_story_theme(t)).collect(),
                    source: Some(StorySource::Edit),
                    from: None,
                };
                let saved = stories::save_story(app, draft)?;
                if existing_story.is_none() {
                    undo.created_stories.push(story_id);
                }
                undo_has_changes = true;
                result_note = Some(format!("Saved story “{}”", saved.title));
            }
            HomeActionKind::UiNavigate => {
                route = Some(a.place.clone());
            }
            HomeActionKind::JobAdd => {}
        }
    }

    if bank_or_master_mutated {
        let store = lock(&app.store);
        if bank != bank_before
            && let Some(b) = &bank
        {
            if let Some(prev_r) = prev_bank_rev {
                undo.prev_bank_rev = Some(prev_r);
            }
            store.put_bank(b)?;
            undo_has_changes = true;
        }
        for m in &masters {
            match masters_before.iter().find(|old| old.id == m.id) {
                Some(old) if old != m => {
                    if let Some(prev_r) = prev_master_map.get(&m.id) {
                        undo.prev_master_revs.push((m.id.clone(), prev_r.clone()));
                    }
                    store.put_master(m)?;
                    undo_has_changes = true;
                }
                None => {
                    store.put_master(m)?;
                    undo.created_masters.push(m.id.clone());
                    undo_has_changes = true;
                }
                _ => {}
            }
        }
    }

    Ok(SyncApplyOutcome {
        created_refs,
        undo: undo_has_changes.then_some(undo),
        touched_master,
        route,
        result_note,
    })
}

// ── Thread view & live Typst Desk preview ───────────────────────────────────────────────────────────────────────

fn build_thread_view(app: &App, thread_id: &str) -> Result<HomeThreadView> {
    let (thread, raw_turns) = {
        let store = lock(&app.store);
        let t = store
            .chat_thread(thread_id)?
            .ok_or_else(|| AppError::missing("This chat was deleted"))?;
        let turns = store.chat_turns(thread_id)?;
        (t, turns)
    };

    let mut turns: Vec<HomeTurnView> = Vec::with_capacity(raw_turns.len());
    let mut latest_preview_turn: Option<(String, Vec<StoredCard>)> = None;

    for raw in raw_turns {
        let mentions: Vec<HomeMention> =
            serde_json::from_str(&raw.mentions_json).unwrap_or_default();
        let stored_cards: Vec<StoredCard> =
            serde_json::from_str(&raw.actions_json).unwrap_or_default();
        let skipped: Vec<HomeSkipped> = serde_json::from_str(&raw.skipped_json).unwrap_or_default();
        let questions: Vec<String> = serde_json::from_str(&raw.questions_json).unwrap_or_default();

        if let Some(ref mid) = raw.preview_master_id {
            latest_preview_turn = Some((mid.clone(), stored_cards.clone()));
        }

        turns.push(HomeTurnView {
            id: raw.id,
            seq: raw.seq,
            ask: raw.ask,
            mentions,
            agent: raw.agent,
            model: raw.model,
            latency_ms: raw.latency_ms,
            reply: raw.reply,
            cards: stored_cards.iter().map(StoredCard::to_dto).collect(),
            skipped,
            questions,
            preview_master_id: raw.preview_master_id,
            created_at: raw.created_at,
        });
    }

    let preview = match latest_preview_turn {
        Some((master_id, cards)) => render_preview_snapshot(app, &master_id, &cards)?,
        None => None,
    };

    Ok(HomeThreadView {
        thread: thread_row(thread),
        turns,
        preview,
    })
}

fn render_preview_snapshot(
    app: &App,
    master_id: &str,
    cards: &[StoredCard],
) -> Result<Option<HomePreviewSnapshot>> {
    let (mut draft_bank, mut draft_masters) = snapshot_bank_and_masters(app)?;
    let mut refs: HashMap<usize, CreatedRef> = HashMap::new();
    for c in cards {
        if c.state == HomeActionState::Accepted {
            refs.extend(c.created_refs.clone());
        }
    }

    let mut any_pending_applied = false;
    for c in cards {
        if c.state != HomeActionState::Pending {
            continue;
        }
        for op in &c.ops {
            if let Ok(created) =
                dry_run_single_op(app, &mut draft_bank, &mut draft_masters, &refs, &op.action)
            {
                if let Some(r) = created {
                    refs.insert(op.orig_index, r);
                }
                any_pending_applied = true;
            }
        }
    }

    let Some(bank) = draft_bank.as_ref() else {
        return Ok(None);
    };
    let Some(master) = draft_masters.iter().find(|m| m.id == master_id) else {
        return Ok(None);
    };
    let resolved = resolve(bank, master)?;
    let json = serde_json::to_string(&resolved)?;
    let (pages, page_count) = app.with_renderer(master, |r| {
        let rendered = r.render(&json, false)?;
        Ok((rendered.svgs(), rendered.metrics.pages))
    })?;

    Ok(Some(HomePreviewSnapshot {
        master_id: master.id.clone(),
        title: master.title.clone(),
        template: master.template.clone(),
        pages,
        page_count,
        page_limit: master.page_limit,
        overflows: page_count > master.page_limit,
        draft: any_pending_applied,
    }))
}

// ── Card presentation builders ──────────────────────────────────────────────────────────────────────────────────

fn build_coalesced_section_entry_card(
    card_id: &str,
    index: u32,
    sec_op: IndexedOp,
    entry_op: IndexedOp,
) -> StoredCard {
    let sec_title = sentence_case(&sec_op.action.title);
    let mut lines = vec![HomeDiffLine {
        kind: HomeDiffKind::Add,
        label: "New section".into(),
        text: sec_title.clone(),
    }];
    push_entry_lines(&mut lines, &entry_op.action);
    let why = if !entry_op.action.why.is_empty() {
        entry_op.action.why.clone()
    } else {
        sec_op.action.why.clone()
    };
    StoredCard {
        id: card_id.to_owned(),
        index,
        title: format!("Add {}", entry_op.action.title),
        breadcrumb: format!("Experience › {sec_title} (New section)"),
        why,
        ops: vec![sec_op, entry_op],
        domain: HomeActionDomain::Bank,
        state: HomeActionState::Pending,
        destructive: false,
        depends_on: Vec::new(),
        lines,
        tweakable: true,
        route: Some("/bank".to_owned()),
        result_note: None,
        created_refs: HashMap::new(),
        undo: None,
    }
}

fn build_single_card(
    card_id: &str,
    index: u32,
    ops: Vec<IndexedOp>,
    depends_on: Vec<String>,
    bank: Option<&Bank>,
    masters: &[Master],
    refs: &HashMap<usize, CreatedRef>,
) -> StoredCard {
    let a = ops[0].action.clone();
    let mut card = StoredCard {
        id: card_id.to_owned(),
        index,
        ops,
        domain: action_domain(a.kind),
        breadcrumb: String::new(),
        title: String::new(),
        why: a.why.clone(),
        state: HomeActionState::Pending,
        destructive: is_destructive(&a),
        depends_on,
        lines: Vec::new(),
        tweakable: is_tweakable(a.kind),
        route: default_route(&a),
        result_note: None,
        created_refs: HashMap::new(),
        undo: None,
    };
    refresh_card_presentation(&mut card, bank, masters, refs);
    card
}

fn refresh_card_presentation(
    card: &mut StoredCard,
    bank: Option<&Bank>,
    masters: &[Master],
    refs: &HashMap<usize, CreatedRef>,
) {
    if card.ops.len() >= 2
        && card.ops[0].action.kind == HomeActionKind::BankAddSection
        && card.ops[1].action.kind == HomeActionKind::BankAddEntry
    {
        let sec_title = sentence_case(&card.ops[0].action.title);
        card.title = format!("Add {}", card.ops[1].action.title);
        card.breadcrumb = format!("Experience › {sec_title} (New section)");
        card.lines.clear();
        card.lines.push(HomeDiffLine {
            kind: HomeDiffKind::Add,
            label: "New section".into(),
            text: sec_title,
        });
        push_entry_lines(&mut card.lines, &card.ops[1].action);
        return;
    }

    let a = card.ops[0].action.clone();
    card.lines.clear();
    let master_title = |raw: &str| -> String {
        let id = resolve_id(raw, refs).unwrap_or_else(|_| raw.to_owned());
        masters
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.title.clone())
            .unwrap_or(id)
    };
    let section_title = |raw: &str| -> String {
        let id = resolve_id(raw, refs).unwrap_or_else(|_| raw.to_owned());
        bank.and_then(|b| b.sections.iter().find(|s| s.id == id))
            .map(|s| sentence_case(&s.title))
            .unwrap_or(id)
    };
    let entry_name = |raw: &str| -> String {
        let id = resolve_id(raw, refs).unwrap_or_else(|_| raw.to_owned());
        bank.and_then(|b| {
            b.sections
                .iter()
                .flat_map(|s| &s.entries)
                .find(|e| e.id == id)
        })
        .map(|e| e.name.clone())
        .unwrap_or(id)
    };

    match a.kind {
        HomeActionKind::BankAddSection => {
            let t = sentence_case(&a.title);
            card.breadcrumb = "Experience › New section".into();
            card.title = format!("Add {t} section");
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Add,
                label: "Section".into(),
                text: format!("{t} ({})", a.op),
            });
        }
        HomeActionKind::BankAddEntry => {
            let sec = section_title(&a.target_id);
            card.breadcrumb = format!("Experience › {sec}");
            card.title = format!("Add {}", a.title);
            push_entry_lines(&mut card.lines, &a);
        }
        HomeActionKind::BankEditEntry => {
            let name = entry_name(&a.target_id);
            card.breadcrumb = format!("Experience › {name}");
            card.title = format!("Update {name}");
            push_entry_lines(&mut card.lines, &a);
        }
        HomeActionKind::BankAddBullet => {
            let name = entry_name(&a.target_id);
            card.breadcrumb = format!("Experience › {name}");
            card.title = format!("Add bullet to {name}");
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Add,
                label: "Bullet".into(),
                text: a.text.clone(),
            });
            if !a.items.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Context,
                    label: "Skills".into(),
                    text: a.items.join(", "),
                });
            }
        }
        HomeActionKind::BankEditBullet => {
            card.breadcrumb = format!("Experience › {}", a.target_id);
            card.title = "Update bullet".into();
            if !a.text.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Add,
                    label: "Wording".into(),
                    text: a.text.clone(),
                });
            }
            if !a.items.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Context,
                    label: "Skills".into(),
                    text: a.items.join(", "),
                });
            }
        }
        HomeActionKind::BankAddVariant => {
            card.breadcrumb = format!("Experience › {}", a.target_id);
            card.title = "Add bullet wording variant".into();
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Add,
                label: "Variant".into(),
                text: a.text.clone(),
            });
        }
        HomeActionKind::BankAddFact => {
            let name = entry_name(&a.target_id);
            card.breadcrumb = format!("Experience › {name}");
            card.title = format!("Record fact on {name}");
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Add,
                label: "Fact".into(),
                text: a.text.clone(),
            });
        }
        HomeActionKind::BankAddSkills => {
            let label = if !a.title.is_empty() {
                a.title.clone()
            } else {
                a.target_id.clone()
            };
            card.breadcrumb = format!("Experience › Skills ({label})");
            card.title = format!("Add skills to {label}");
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Add,
                label: "Skills".into(),
                text: a.items.join(", "),
            });
        }
        HomeActionKind::BankRemoveSkills => {
            card.breadcrumb = format!("Experience › Skills ({})", a.target_id);
            card.title = "Remove skills from bank".into();
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Remove,
                label: "Remove".into(),
                text: a.items.join(", "),
            });
        }
        HomeActionKind::BankSetSummary => {
            card.breadcrumb = "Experience › Summary".into();
            card.title = "Update summary".into();
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Add,
                label: "Summary".into(),
                text: a.text.clone(),
            });
        }
        HomeActionKind::BankEditContact => {
            card.breadcrumb = "Experience › Contact".into();
            if a.op.eq_ignore_ascii_case("remove") {
                card.title = format!("Remove contact “{}”", a.text);
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Remove,
                    label: "Contact".into(),
                    text: a.text.clone(),
                });
            } else {
                card.title = format!("Update contact “{}”", a.text);
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Add,
                    label: "Contact".into(),
                    text: if a.url.is_empty() {
                        a.text.clone()
                    } else {
                        format!("{} ({})", a.text, a.url)
                    },
                });
            }
        }
        HomeActionKind::MasterCreate => {
            card.breadcrumb = "Resumes › New master".into();
            card.title = format!("Create resume “{}”", a.title);
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Add,
                label: "Track".into(),
                text: format!(
                    "{} · {} page{}",
                    a.title,
                    a.number.unwrap_or(1),
                    if a.number.unwrap_or(1) == 1 { "" } else { "s" }
                ),
            });
            if !a.secondary_id.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Context,
                    label: "Copied from".into(),
                    text: master_title(&a.secondary_id),
                });
            }
        }
        HomeActionKind::MasterSetVisibility => {
            let m = master_title(&a.target_id);
            card.breadcrumb = format!("Resumes › {m}");
            match a.op.as_str() {
                "include_entry" => {
                    let e = entry_name(&a.secondary_id);
                    card.title = format!("Show {e} on {m}");
                    card.lines.push(HomeDiffLine {
                        kind: HomeDiffKind::Add,
                        label: "Include".into(),
                        text: e,
                    });
                }
                "exclude_entry" => {
                    let e = entry_name(&a.secondary_id);
                    card.title = format!("Hide {e} from {m}");
                    card.lines.push(HomeDiffLine {
                        kind: HomeDiffKind::Remove,
                        label: "Exclude".into(),
                        text: e,
                    });
                }
                "include_section" => {
                    let s = section_title(&a.secondary_id);
                    card.title = format!("Show {s} on {m}");
                    card.lines.push(HomeDiffLine {
                        kind: HomeDiffKind::Add,
                        label: "Section".into(),
                        text: s,
                    });
                }
                "exclude_section" => {
                    let s = section_title(&a.secondary_id);
                    card.title = format!("Hide {s} from {m}");
                    card.lines.push(HomeDiffLine {
                        kind: HomeDiffKind::Remove,
                        label: "Section".into(),
                        text: s,
                    });
                }
                "include_bullet" => {
                    card.title = format!("Show bullet on {m}");
                    card.lines.push(HomeDiffLine {
                        kind: HomeDiffKind::Add,
                        label: "Bullet".into(),
                        text: a.secondary_id.clone(),
                    });
                }
                "exclude_bullet" => {
                    card.title = format!("Hide bullet from {m}");
                    card.lines.push(HomeDiffLine {
                        kind: HomeDiffKind::Remove,
                        label: "Bullet".into(),
                        text: a.secondary_id.clone(),
                    });
                }
                "set_skills" => {
                    card.title = format!("Update skills on {m}");
                    if !a.items.is_empty() {
                        card.lines.push(HomeDiffLine {
                            kind: HomeDiffKind::Add,
                            label: "Add".into(),
                            text: a.items.join(", "),
                        });
                    }
                    if !a.remove_items.is_empty() {
                        card.lines.push(HomeDiffLine {
                            kind: HomeDiffKind::Remove,
                            label: "Hide".into(),
                            text: a.remove_items.join(", "),
                        });
                    }
                }
                "reorder_sections" | "reorder_entries" => {
                    card.title = format!("Reorder {m}");
                    card.lines.push(HomeDiffLine {
                        kind: HomeDiffKind::Context,
                        label: "Order".into(),
                        text: a.items.join(" → "),
                    });
                }
                _ => {
                    card.title = format!("Update {m}");
                }
            }
            if !a.after_id.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Context,
                    label: "Placement".into(),
                    text: format!("After {}", section_title(&a.after_id)),
                });
            }
        }
        HomeActionKind::MasterSetOptions => {
            let m = master_title(&a.target_id);
            card.breadcrumb = format!("Resumes › {m}");
            card.title = format!("Update {m} layout");
            if !a.subtitle.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Add,
                    label: "Template".into(),
                    text: a.subtitle.clone(),
                });
            }
            if let Some(n) = a.number {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Add,
                    label: "Page limit".into(),
                    text: format!("{n} page{}", if n == 1 { "" } else { "s" }),
                });
            }
        }
        HomeActionKind::MasterExportPdf => {
            let m = master_title(&a.target_id);
            card.breadcrumb = format!("Resumes › {m}");
            card.title = format!("Export {m} PDF");
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Context,
                label: "Output".into(),
                text: format!("Exports {m} directly to your export folder"),
            });
        }
        HomeActionKind::JobAdd => {
            card.breadcrumb = "Applications › New job".into();
            card.title = "Add job posting".into();
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Add,
                label: if !a.url.is_empty() { "Link" } else { "Posting" }.into(),
                text: if !a.url.is_empty() {
                    a.url.clone()
                } else {
                    a.text.chars().take(120).collect()
                },
            });
        }
        HomeActionKind::AppUpdate => {
            card.breadcrumb = format!("Applications › {}", a.target_id);
            card.title = "Update application".into();
            if !a.op.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Add,
                    label: "Status".into(),
                    text: sentence_case(&a.op),
                });
            }
            if !a.text.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Add,
                    label: "Notes".into(),
                    text: a.text.clone(),
                });
            }
        }
        HomeActionKind::RoundSave => {
            card.breadcrumb = "Applications › Interview round".into();
            card.title = format!("Save {} round", sentence_case(&a.op.replace('-', " ")));
            if !a.dates.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Add,
                    label: "Starts".into(),
                    text: a.dates.clone(),
                });
            }
            if !a.subtitle.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Context,
                    label: "With".into(),
                    text: a.subtitle.clone(),
                });
            }
            if !a.place.is_empty() {
                card.lines.push(HomeDiffLine {
                    kind: HomeDiffKind::Context,
                    label: "Place".into(),
                    text: a.place.clone(),
                });
            }
        }
        HomeActionKind::StorySave => {
            card.breadcrumb = "Stories › STAR story".into();
            card.title = format!("Save story “{}”", a.title);
            for (label, text) in [
                ("Situation", &a.situation),
                ("Task", &a.task),
                ("Action", &a.action),
                ("Result", &a.result),
            ] {
                if !text.is_empty() {
                    card.lines.push(HomeDiffLine {
                        kind: HomeDiffKind::Add,
                        label: label.into(),
                        text: text.clone(),
                    });
                }
            }
        }
        HomeActionKind::UiNavigate => {
            card.breadcrumb = "Navigation".into();
            card.title = if a.title.is_empty() {
                format!("Open {}", a.place)
            } else {
                a.title.clone()
            };
            card.lines.push(HomeDiffLine {
                kind: HomeDiffKind::Context,
                label: "Route".into(),
                text: a.place.clone(),
            });
        }
    }
}

fn push_entry_lines(lines: &mut Vec<HomeDiffLine>, a: &HomeAction) {
    let mut head = Vec::new();
    if !a.title.is_empty() {
        head.push(a.title.as_str());
    }
    if !a.subtitle.is_empty() {
        head.push(a.subtitle.as_str());
    }
    if !a.place.is_empty() {
        head.push(a.place.as_str());
    }
    if !a.dates.is_empty() {
        head.push(a.dates.as_str());
    }
    if !head.is_empty() {
        lines.push(HomeDiffLine {
            kind: HomeDiffKind::Add,
            label: "Entry".into(),
            text: head.join(" · "),
        });
    }
    if !a.url.is_empty() {
        lines.push(HomeDiffLine {
            kind: HomeDiffKind::Add,
            label: "Link".into(),
            text: a.url.clone(),
        });
    }
    for b in &a.items {
        lines.push(HomeDiffLine {
            kind: HomeDiffKind::Add,
            label: "Bullet".into(),
            text: b.clone(),
        });
    }
}

// ── Small helpers ───────────────────────────────────────────────────────────────────────────────────────────────

fn load_turn_cards(app: &App, turn_id: &str) -> Result<(ChatTurnRow, Vec<StoredCard>)> {
    let turn = lock(&app.store)
        .chat_turn(turn_id)?
        .ok_or_else(|| AppError::missing("This chat turn wasn't found"))?;
    let cards: Vec<StoredCard> = serde_json::from_str(&turn.actions_json)?;
    Ok((turn, cards))
}

fn snapshot_bank_and_masters(app: &App) -> Result<(Option<Bank>, Vec<Master>)> {
    let store = lock(&app.store);
    let bank = store.bank()?.map(|(_, b)| b);
    let masters = store.masters()?.into_iter().map(|(_, m)| m).collect();
    Ok((bank, masters))
}

fn resolve_accept_order(cards: &[StoredCard], requested: &[String]) -> Result<Vec<usize>> {
    let id_to_idx: HashMap<&str, usize> = cards
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.as_str(), i))
        .collect();
    let initial: Vec<usize> = if requested.is_empty() {
        cards
            .iter()
            .enumerate()
            .filter(|(_, c)| c.state == HomeActionState::Pending)
            .map(|(i, _)| i)
            .collect()
    } else {
        let mut out = Vec::new();
        for id in requested {
            let Some(&idx) = id_to_idx.get(id.as_str()) else {
                return Err(AppError::missing("That proposed change wasn't found"));
            };
            if cards[idx].state == HomeActionState::Pending {
                out.push(idx);
            }
        }
        out
    };

    let mut chosen: HashSet<usize> = HashSet::new();
    let mut stack = initial;
    while let Some(idx) = stack.pop() {
        if !chosen.insert(idx) {
            continue;
        }
        for dep in &cards[idx].depends_on {
            if let Some(&dep_idx) = id_to_idx.get(dep.as_str()) {
                match cards[dep_idx].state {
                    HomeActionState::Accepted => {}
                    HomeActionState::Pending => stack.push(dep_idx),
                    HomeActionState::Rejected | HomeActionState::Undone => {
                        return Err(AppError::other(format!(
                            "Change #{} depends on #{}, which wasn't accepted",
                            cards[idx].index, cards[dep_idx].index
                        )));
                    }
                }
            }
        }
    }
    let mut ordered: Vec<usize> = chosen.into_iter().collect();
    ordered.sort_unstable();
    Ok(ordered)
}

fn parse_new_ref(raw: &str) -> Option<usize> {
    raw.strip_prefix("$new:")?.parse::<usize>().ok()
}

fn resolve_id(raw: &str, refs: &HashMap<usize, CreatedRef>) -> Result<String> {
    let trimmed = raw.trim();
    if let Some(idx) = parse_new_ref(trimmed) {
        refs.get(&idx)
            .and_then(CreatedRef::as_id)
            .map(str::to_owned)
            .ok_or_else(|| AppError::other(format!("Reference {trimmed} couldn't be resolved")))
    } else if trimmed.is_empty() {
        Err(AppError::other("Missing target id"))
    } else {
        Ok(trimmed.to_owned())
    }
}

fn resolve_variant_index(action: &HomeAction, refs: &HashMap<usize, CreatedRef>) -> Option<usize> {
    if let Some(n) = action.number {
        return Some(n as usize);
    }
    if let Some(idx) = parse_new_ref(&action.after_id) {
        return refs.get(&idx).and_then(CreatedRef::as_variant);
    }
    None
}

fn split_after_anchor(bank: &Bank, anchor: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(id) = anchor else {
        return (None, None);
    };
    if bank.sections.iter().any(|s| s.id == id) {
        (Some(id.to_owned()), None)
    } else {
        (None, Some(id.to_owned()))
    }
}

fn master_touched_by(action: &HomeAction, refs: &HashMap<usize, CreatedRef>) -> Option<String> {
    match action.kind {
        HomeActionKind::MasterSetVisibility
        | HomeActionKind::MasterSetOptions
        | HomeActionKind::MasterExportPdf => resolve_id(&action.target_id, refs).ok(),
        _ => None,
    }
}

fn entry_draft_from_action(a: &HomeAction) -> EntryDraft {
    EntryDraft {
        name: a.title.clone(),
        subtitle: a.subtitle.clone(),
        place: a.place.clone(),
        dates: a.dates.clone(),
        url: a.url.clone(),
        tags: a.tags.clone(),
        notes: if a.text.is_empty() {
            vec![]
        } else {
            vec![Note {
                label: String::new(),
                text: a.text.clone(),
            }]
        },
        bullets: a
            .items
            .iter()
            .map(|text| BulletDraft {
                text: text.clone(),
                skills: vec![],
            })
            .collect(),
    }
}

fn entry_patch_from_action(a: &HomeAction) -> EntryPatch {
    EntryPatch {
        name: (!a.title.is_empty()).then(|| a.title.clone()),
        subtitle: (!a.subtitle.is_empty()).then(|| a.subtitle.clone()),
        place: (!a.place.is_empty()).then(|| a.place.clone()),
        dates: (!a.dates.is_empty()).then(|| a.dates.clone()),
        url: (!a.url.is_empty()).then(|| a.url.clone()),
        tags: (!a.tags.is_empty()).then(|| a.tags.clone()),
        notes: (!a.text.is_empty()).then(|| {
            vec![Note {
                label: String::new(),
                text: a.text.clone(),
            }]
        }),
    }
}

fn editable_fields(a: &HomeAction) -> HomeActionPatch {
    HomeActionPatch {
        title: (!a.title.is_empty()).then(|| a.title.clone()),
        subtitle: (!a.subtitle.is_empty()).then(|| a.subtitle.clone()),
        place: (!a.place.is_empty()).then(|| a.place.clone()),
        dates: (!a.dates.is_empty()).then(|| a.dates.clone()),
        url: (!a.url.is_empty()).then(|| a.url.clone()),
        text: (!a.text.is_empty()).then(|| a.text.clone()),
        items: (!a.items.is_empty()).then(|| a.items.clone()),
        remove_items: (!a.remove_items.is_empty()).then(|| a.remove_items.clone()),
        tags: (!a.tags.is_empty()).then(|| a.tags.clone()),
    }
}

fn action_domain(kind: HomeActionKind) -> HomeActionDomain {
    match kind {
        HomeActionKind::BankAddSection
        | HomeActionKind::BankAddEntry
        | HomeActionKind::BankEditEntry
        | HomeActionKind::BankAddBullet
        | HomeActionKind::BankEditBullet
        | HomeActionKind::BankAddVariant
        | HomeActionKind::BankAddFact
        | HomeActionKind::BankAddSkills
        | HomeActionKind::BankRemoveSkills
        | HomeActionKind::BankSetSummary
        | HomeActionKind::BankEditContact => HomeActionDomain::Bank,
        HomeActionKind::MasterCreate
        | HomeActionKind::MasterSetVisibility
        | HomeActionKind::MasterSetOptions
        | HomeActionKind::MasterExportPdf => HomeActionDomain::Master,
        HomeActionKind::JobAdd | HomeActionKind::AppUpdate | HomeActionKind::RoundSave => {
            HomeActionDomain::Jobs
        }
        HomeActionKind::StorySave => HomeActionDomain::Stories,
        HomeActionKind::UiNavigate => HomeActionDomain::Navigation,
    }
}

fn is_destructive(a: &HomeAction) -> bool {
    matches!(a.kind, HomeActionKind::BankRemoveSkills)
        || (a.kind == HomeActionKind::BankEditContact && a.op.eq_ignore_ascii_case("remove"))
        || (a.kind == HomeActionKind::MasterSetVisibility
            && matches!(
                a.op.as_str(),
                "exclude_section" | "exclude_entry" | "exclude_bullet"
            ))
}

fn is_tweakable(kind: HomeActionKind) -> bool {
    !matches!(
        kind,
        HomeActionKind::MasterExportPdf | HomeActionKind::UiNavigate
    )
}

fn default_route(a: &HomeAction) -> Option<String> {
    match a.kind {
        HomeActionKind::UiNavigate => Some(a.place.clone()),
        HomeActionKind::MasterCreate
        | HomeActionKind::MasterSetVisibility
        | HomeActionKind::MasterSetOptions
        | HomeActionKind::MasterExportPdf => Some("/masters".to_owned()),
        HomeActionKind::BankAddSection
        | HomeActionKind::BankAddEntry
        | HomeActionKind::BankEditEntry
        | HomeActionKind::BankAddBullet
        | HomeActionKind::BankEditBullet
        | HomeActionKind::BankAddVariant
        | HomeActionKind::BankAddFact
        | HomeActionKind::BankAddSkills
        | HomeActionKind::BankRemoveSkills
        | HomeActionKind::BankSetSummary
        | HomeActionKind::BankEditContact => Some("/bank".to_owned()),
        _ => None,
    }
}

fn describe_action_short(a: &HomeAction) -> String {
    if !a.title.is_empty() {
        a.title.clone()
    } else if !a.target_id.is_empty() {
        format!("{:?} ({})", a.kind, a.target_id)
    } else {
        format!("{:?}", a.kind)
    }
}

fn parse_section_kind(s: &str) -> Result<SectionKind> {
    match s.trim().to_lowercase().as_str() {
        "summary" => Ok(SectionKind::Summary),
        "experience" | "work" => Ok(SectionKind::Experience),
        "projects" | "project" => Ok(SectionKind::Projects),
        "education" => Ok(SectionKind::Education),
        "skills" => Ok(SectionKind::Skills),
        "certifications" | "certification" | "certs" => Ok(SectionKind::Certifications),
        "custom" | "" => Ok(SectionKind::Custom),
        other => Err(AppError::other(format!("Unknown section kind “{other}”"))),
    }
}

fn parse_app_status(s: &str) -> Result<AppStatus> {
    match s.trim().to_lowercase().as_str() {
        "saved" => Ok(AppStatus::Saved),
        "applied" => Ok(AppStatus::Applied),
        "interviewing" => Ok(AppStatus::Interviewing),
        "offer" => Ok(AppStatus::Offer),
        "rejected" => Ok(AppStatus::Rejected),
        other => Err(AppError::other(format!("Unknown status “{other}”"))),
    }
}

fn parse_round_kind(s: &str) -> Option<RoundKind> {
    match s.trim().to_lowercase().as_str() {
        "recruiter-screen" => Some(RoundKind::RecruiterScreen),
        "hiring-manager" => Some(RoundKind::HiringManager),
        "technical" => Some(RoundKind::Technical),
        "take-home" => Some(RoundKind::TakeHome),
        "system-design" => Some(RoundKind::SystemDesign),
        "behavioral" => Some(RoundKind::Behavioral),
        "onsite" => Some(RoundKind::Onsite),
        "final" => Some(RoundKind::Final),
        "other" | "" => Some(RoundKind::Other),
        _ => Some(RoundKind::Other),
    }
}

fn parse_story_theme(s: &str) -> Option<StoryTheme> {
    match s.trim().to_lowercase().as_str() {
        "conflict" => Some(StoryTheme::Conflict),
        "failure" | "mistake" => Some(StoryTheme::Failure),
        "leadership" => Some(StoryTheme::Leadership),
        "ambiguity" => Some(StoryTheme::Ambiguity),
        "deadline" | "pressure" => Some(StoryTheme::Deadline),
        "impact" | "scale" | "performance" => Some(StoryTheme::Impact),
        "learning" | "growth" | "craft" => Some(StoryTheme::Learning),
        "teamwork" | "collaboration" => Some(StoryTheme::Teamwork),
        "initiative" | "ownership" => Some(StoryTheme::Initiative),
        _ => None,
    }
}

fn mention_kind_str(kind: HomeMentionKind) -> &'static str {
    match kind {
        HomeMentionKind::Master => "master",
        HomeMentionKind::Section => "section",
        HomeMentionKind::Entry => "entry",
        HomeMentionKind::Bullet => "bullet",
        HomeMentionKind::Skill => "skill",
        HomeMentionKind::Application => "application",
        HomeMentionKind::Story => "story",
    }
}

fn fallback_title(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "New chat".to_owned();
    }
    let mut out = String::new();
    for (i, word) in trimmed.split_whitespace().take(6).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.len() > 56 {
        out.truncate(56);
    }
    out
}

fn trim_action(a: &mut HomeAction) {
    a.why = a.why.trim().to_owned();
    a.target_id = a.target_id.trim().to_owned();
    a.secondary_id = a.secondary_id.trim().to_owned();
    a.after_id = a.after_id.trim().to_owned();
    a.op = a.op.trim().to_owned();
    a.title = a.title.trim().to_owned();
    a.subtitle = a.subtitle.trim().to_owned();
    a.place = a.place.trim().to_owned();
    a.dates = a.dates.trim().to_owned();
    a.url = a.url.trim().to_owned();
    a.text = a.text.trim().to_owned();
    a.items = a
        .items
        .iter()
        .map(|x| x.trim().to_owned())
        .filter(|x| !x.is_empty())
        .collect();
    a.remove_items = a
        .remove_items
        .iter()
        .map(|x| x.trim().to_owned())
        .filter(|x| !x.is_empty())
        .collect();
    a.tags = a
        .tags
        .iter()
        .map(|x| x.trim().to_owned())
        .filter(|x| !x.is_empty())
        .collect();
    a.situation = a.situation.trim().to_owned();
    a.task = a.task.trim().to_owned();
    a.action = a.action.trim().to_owned();
    a.result = a.result.trim().to_owned();
}

fn thread_row(r: ChatThreadRow) -> HomeThreadRow {
    HomeThreadRow {
        id: r.id,
        title: r.title,
        pinned: r.pinned,
        turn_count: r.turn_count,
        created_at: r.created_at,
        updated_at: r.updated_at,
    }
}

#[cfg(test)]
mod tests {
    use resume_core::{Resume, migrate_v1};

    use super::*;
    use crate::settings;

    fn seeded_app(name: &str) -> (Arc<App>, std::path::PathBuf, String, String) {
        let dir = std::env::temp_dir().join(format!("gliide-home-chat-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = Arc::new(App::open(&dir, Box::new(|_| {})).unwrap());

        let export_dir = dir.join("exports");
        let mut s = settings::get_settings(&app);
        s.export_dir = export_dir.display().to_string();
        settings::set_settings(&app, s).unwrap();

        let v1: Resume =
            serde_json::from_str(include_str!("../../../fixtures/banks/jane-doe.v1.json")).unwrap();
        let migrated = migrate_v1(&v1);
        let master_id = migrated.master.id.clone();
        let edu_id = migrated
            .bank
            .sections
            .iter()
            .find(|s| s.kind == SectionKind::Education)
            .unwrap()
            .id
            .clone();
        {
            let store = lock(&app.store);
            store.put_bank(&migrated.bank).unwrap();
            store.put_master(&migrated.master).unwrap();
        }
        (app, dir, master_id, edu_id)
    }

    #[tokio::test]
    async fn coalesces_new_section_and_entry_previews_tweaks_accepts_and_undoes() {
        let (app, dir, master_id, edu_id) = seeded_app("coalesce-undo");
        let thread = create_thread(&app).unwrap();

        // Model proposes: [0] bank.add_section(certifications), [1] bank.add_entry($new:0),
        // [2] master.set_visibility(include_entry $new:1 after education),
        // [3] invalid action targeting nonexistent master (should move cleanly to skipped!).
        let plan = HomeReply {
            title: "Add AWS cert to SWE".into(),
            reply: "Prepared two edits: add AWS SAA to your bank and show it on your resume.".into(),
            actions: vec![
                HomeAction {
                    op: "certifications".into(),
                    title: "CERTIFICATIONS".into(),
                    ..HomeAction::empty(
                        HomeActionKind::BankAddSection,
                        "Create a Certifications section in your experience bank.",
                    )
                },
                HomeAction {
                    target_id: "$new:0".into(),
                    title: "AWS Certified Solutions Architect – Associate".into(),
                    subtitle: "Amazon Web Services".into(),
                    dates: "Mar 2026".into(),
                    ..HomeAction::empty(
                        HomeActionKind::BankAddEntry,
                        "Store your AWS certification in the bank.",
                    )
                },
                HomeAction {
                    target_id: master_id.clone(),
                    secondary_id: "$new:1".into(),
                    after_id: edu_id.clone(),
                    op: "include_entry".into(),
                    ..HomeAction::empty(
                        HomeActionKind::MasterSetVisibility,
                        "Show the certification below Education on your master resume.",
                    )
                },
                HomeAction {
                    target_id: "nonexistent-master".into(),
                    secondary_id: "$new:1".into(),
                    op: "include_entry".into(),
                    ..HomeAction::empty(HomeActionKind::MasterSetVisibility, "Should skip cleanly.")
                },
            ],
            skipped: vec![],
            questions: vec!["Want to add a verification link?".into()],
        };

        let view = persist_planned_turn(
            &app,
            &thread.id,
            true,
            "Add AWS SAA (Mar 2026) below education on my resume",
            &[],
            "claude",
            "claude-opus-4-6",
            3100,
            plan,
        )
        .unwrap();

        // Thread renamed, 3 valid ops coalesced into 2 cards, 1 invalid op moved to skipped.
        assert_eq!(view.thread.title, "Add AWS cert to SWE");
        assert_eq!(view.turns.len(), 1);
        let turn = &view.turns[0];
        assert_eq!(turn.cards.len(), 2);
        assert_eq!(turn.skipped.len(), 1);
        assert_eq!(
            turn.cards[0].breadcrumb,
            "Experience › Certifications (New section)"
        );
        assert_eq!(turn.cards[1].depends_on, vec![turn.cards[0].id.clone()]);

        // Live dry-run Typst preview rendered automatically!
        let preview = view.preview.as_ref().expect("draft preview rendered");
        assert!(preview.draft);
        assert_eq!(preview.master_id, master_id);
        assert!(preview.page_count >= 1);
        assert!(preview.pages[0].contains("<svg"));

        // Bank has NOT been mutated yet (review-first!).
        assert!(
            !lock(&app.store)
                .bank()
                .unwrap()
                .unwrap()
                .1
                .sections
                .iter()
                .any(|s| s.kind == SectionKind::Certifications)
        );

        // Tweak card 0 inline: change dates from Mar 2026 -> Feb 2026.
        let tweaked = tweak(
            &app,
            &turn.id,
            &turn.cards[0].id,
            HomeActionPatch {
                dates: Some("Feb 2026".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            tweaked.turns[0].cards[0]
                .lines
                .iter()
                .any(|l| l.text.contains("Feb 2026"))
        );

        // Accept card 0 first, then accept card 1 individually (verifying persisted $new:1 resolution!).
        let after_c0 = accept(&app, &turn.id, vec![turn.cards[0].id.clone()])
            .await
            .unwrap();
        assert_eq!(after_c0.turns[0].cards[0].state, HomeActionState::Accepted);
        assert!(after_c0.turns[0].cards[0].undoable);
        assert_eq!(after_c0.turns[0].cards[1].state, HomeActionState::Pending);

        let after_c1 = accept(&app, &turn.id, vec![turn.cards[1].id.clone()])
            .await
            .unwrap();
        assert_eq!(after_c1.turns[0].cards[1].state, HomeActionState::Accepted);
        assert!(!after_c1.preview.as_ref().unwrap().draft);

        // Verify live bank + master both have the certification with tweaked date "Feb 2026".
        {
            let store = lock(&app.store);
            let (_, bank) = store.bank().unwrap().unwrap();
            let (_, master) = store.master(&master_id).unwrap().unwrap();
            let resolved = resolve(&bank, &master).unwrap();
            let cert_sec = resolved
                .sections
                .iter()
                .find(|s| s.title.eq_ignore_ascii_case("CERTIFICATIONS"))
                .expect("certifications resolved on master");
            assert_eq!(cert_sec.entries[0].dates, "Feb 2026");
        }

        // Undo both cards -> bank & master return to exact original state!
        let undone = undo(&app, &turn.id, &[]).unwrap();
        assert_eq!(undone.turns[0].cards[0].state, HomeActionState::Undone);
        assert_eq!(undone.turns[0].cards[1].state, HomeActionState::Undone);
        {
            let store = lock(&app.store);
            let (_, bank) = store.bank().unwrap().unwrap();
            assert!(
                !bank
                    .sections
                    .iter()
                    .any(|s| s.kind == SectionKind::Certifications)
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
