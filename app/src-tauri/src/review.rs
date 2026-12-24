//! The open review: Suggest's changes for one posting × master × mode, your draft over them (an event log with an
//! undo cursor, kept in the store), and the fit check rebuilt after every step with the warm renderer.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use chrono::{SecondsFormat, Utc};
use resume_core::bank::{Bank, BankEntry, FactKind, FactSource};
use resume_core::change::{Change, Draft, DraftEvent, Mode as CoreMode, Op, Origin, State};
use resume_core::changes::{changes_of, draft_changes};
use resume_core::facts::{FactError, add_fact};
use resume_core::matcher::{Page, find_literal};
use resume_core::resume::SectionKind;
use resume_core::suggestions::Suggestions;
use resume_core::validate::Grounding;
use resume_core::variants::add_variant;
use resume_core::{Master, Requirements, Resume, resolve};
use resume_llm::instruct::{self, EditKind, HistoryItem, InstructInput, LayoutInfo};
use resume_llm::rewrite::{self, RewriteInput};
use resume_llm::suggest::{self, SuggestInput};
use resume_pipeline::shorten::{self, Shorten};
use resume_pipeline::{suggest_key, today};
use resume_store::{AnalysisRow, DraftLog, NewAnalysis, PostingRow, Rev};
use resume_tailor::{Tailored, tailor};

use crate::dto::{
    Accepted, ChipState, CustomEdit, Decision, Displaced, EditTargets, ErrorKind, Feature,
    InstructTurn, Instructed, KeyDecision, MasterChoice, Proposal, ReviewView, Rewritten, Skipped,
    Stage, Target,
};
use crate::entry::variant_error;
use crate::error::{AppError, Result};
use crate::jobs;
use crate::state::{App, blocking, lock, model_call, single_flight};
use crate::view;

pub struct Review {
    /// The analysis id.
    pub id: String,
    pub posting_id: String,
    pub posting: PostingRow,
    pub bank: Bank,
    pub master: Master,
    pub req: Requirements,
    /// The `--model` alias or name the suggestions were made with.
    pub model: String,
    /// The agent the suggestions were made with, as usage names it (`claude`); `""` for an analysis stored before
    /// it was kept.
    pub agent: String,
    pub suggestions: Suggestions,
    /// `changes_of` the suggestions: before your wording and your own edits.
    pub changes: Vec<Change>,
    pub log: DraftLog,
    /// The master resolved: the lines your own edits can target.
    pub base: Resume,
    /// Every master's score now, best first.
    pub masters: Vec<MasterChoice>,
    /// The last rebuild.
    pub last: Option<Last>,
}

/// What the last rebuild worked from and made.
pub struct Last {
    pub t: Tailored,
    /// `draft_changes` output: suggestions with your wording, then your own.
    pub changes: Vec<Change>,
    pub draft: Draft,
}

/// Opens the review of `job`: Suggest's output for the master, drawing on the bank as Settings says (an existing
/// analysis for the same input and model keeps its draft; `fresh` calls Suggest again, carrying your decisions over by
/// key), then the fit check. A call that a newer `start_review` overtook rejects as cancelled and leaves the newer
/// review open.
pub async fn start_review(
    app: &Arc<App>,
    job: &str,
    master: Option<String>,
    fresh: bool,
) -> Result<ReviewView> {
    let ticket = app.review_ticket();
    let (review, view) = make_review(app, job, master, fresh).await?;
    let mut slot = lock(&app.review);
    if !app.is_newest_review(ticket) {
        return Err(AppError::cancelled());
    }
    *slot = Some(review);
    Ok(view)
}

/// Makes and saves the review of `job` with its last master (Suggest's output, the fit score) without opening it: a
/// job you opened and left goes on, so its review is ready when you come back.
pub async fn prepare_review(app: &Arc<App>, job: &str) -> Result<()> {
    make_review(app, job, None, false).await.map(drop)
}

/// [`start_review`]'s review, made but not opened. Suggest runs once per input and model: a call asking for one
/// running already waits for it and reads its answer from the store.
async fn make_review(
    app: &Arc<App>,
    job: &str,
    master: Option<String>,
    fresh: bool,
) -> Result<(Review, ReviewView)> {
    let row = jobs::posting(app, job)?;
    let req = jobs::requirements(app, &row, Feature::Requirements).await?;
    let settings = app.settings();
    let latest = lock(&app.store).latest_analysis(job)?;
    // Every review follows the setting, so entries you add to the bank reach the jobs you already have.
    let mode: CoreMode = settings.suggestions_from.into();
    let master_id = match master.or(latest.map(|a| a.master_id)) {
        Some(id) => id,
        None => {
            let req = req.clone();
            blocking(app, move |app| {
                Ok(jobs::ranked(app.masters_now()?.as_ref(), &req)
                    .first()
                    .map(|m| m.id.clone()))
            })
            .await?
            .ok_or_else(AppError::no_bank)?
        }
    };
    let ((bank_rev, bank), (master_rev, master)) = {
        let store = lock(&app.store);
        let bank = store.bank()?.ok_or_else(AppError::no_bank)?;
        let master = store
            .master(&master_id)?
            .ok_or_else(|| AppError::missing("This master was deleted"))?;
        (bank, master)
    };
    let resume = resolve(&bank, &master)?;
    let candidates = resume_pipeline::candidates(&bank, &master, &req, mode);
    let key = suggest_key(
        &SuggestInput {
            posting: &row.posting,
            requirements: &req,
            resume: &resume,
            bank: &bank,
            candidates: &candidates,
        },
        mode,
    );
    // The same settings as the mode above, so the analysis is keyed by the model that writes it.
    let route = settings.route(Feature::Suggestions.role());
    let model = &route.model;
    let analysis = single_flight(app, &format!("suggest {model} {key}"), async |joined| {
        // Joined: the call waited for made the answer, fresh or not. Otherwise reuse an existing/synced analysis for
        // this input (preferring the active model, then any model for the same key, then an analysis matching the
        // exact posting + bank_rev + master_rev + mode so synced reviews never re-run Suggest unnecessarily).
        let cached = if fresh && !joined {
            None
        } else {
            let store = lock(&app.store);
            match store.analysis(&key, model)? {
                Some(a) => Some(a),
                None => match store.analysis_for_key(&key)? {
                    Some(a) => Some(a),
                    None => store.analysis_for_revs(job, &bank_rev, &master.id, &master_rev, mode)?,
                },
            }
        };
        if let Some(a) = cached {
            lock(&app.store).touch_analysis(&a.id)?;
            return refit(app, job, &route, a, &master_rev, &resume, &bank, &master, &req).await;
        }
        let llm = app.llm(&route, Feature::Suggestions).await?;
        let (p, rq, rs, bk, cs, m) = (
            row.posting.clone(),
            req.clone(),
            resume.clone(),
            bank.clone(),
            candidates.clone(),
            model.clone(),
        );
        let (s, out) = model_call(app, job, Stage::Suggesting, async move {
            let input = SuggestInput {
                posting: &p,
                requirements: &rq,
                resume: &rs,
                bank: &bk,
                candidates: &cs,
            };
            suggest::suggest(&llm, &suggest::schema(), &input, &m).await
        })
        .await?;
        app.note_served(model, &out);
        let (s, stopped) = fit_rewrites(app, job, &route, s, &resume, &bank, &master, &req).await?;
        let a = {
            let store = lock(&app.store);
            // Your draft carries over from this input's last answer, else from the review of this master you last
            // opened, whichever mode it drew on: a changed setting or bank keeps your decisions and edits.
            let previous = match store.analysis(&key, model)? {
                Some(a) => Some(a),
                None => store
                    .analyses(job)?
                    .into_iter()
                    .find(|a| a.master_id == master.id),
            };
            let a = store.put_analysis(&NewAnalysis {
                posting_id: job,
                bank_rev: &bank_rev,
                master_id: &master.id,
                master_rev: &master_rev,
                mode,
                key: &key,
                model,
                agent: &crate::usage::name(&crate::dto::Agent::from(route.agent)),
                suggestions: &s,
                latency_ms: out.latency().as_millis() as u64,
            })?;
            if let Some(prev) = previous {
                let log = store.draft(&prev.id)?;
                for e in &log.events[..log.cursor.min(log.events.len())] {
                    store.push_draft_event(&a.id, e)?;
                }
            }
            a
        };
        // Stopped while shortening: Suggest's answer is kept (paid for), the review isn't opened.
        match stopped {
            Some(e) => Err(e),
            None => Ok(a),
        }
    })
    .await?;
    blocking(app, move |app| {
        let masters = jobs::ranked(app.masters_now()?.as_ref(), &req);
        let log = lock(&app.store).draft(&analysis.id)?;
        let changes = changes_of(&analysis.suggestions, &bank, &master, &req, mode);
        let mut review = Review {
            id: analysis.id,
            posting_id: row.id.clone(),
            posting: row,
            bank,
            master,
            req,
            model: analysis.model,
            agent: analysis.agent,
            suggestions: analysis.suggestions,
            changes,
            log,
            base: resume,
            masters,
            last: None,
        };
        // Built aside: a failed rebuild leaves the open review as it was.
        let view = rebuild(app, &mut review)?;
        Ok((review, view))
    })
    .await
}

/// `a` fitted to `master`'s template: Suggest's answer is keyed by the resume, not how its template sets it, so one
/// measured on another template (the master switched since) has its long rewrites asked again ([`fit_rewrites`]). A
/// Stop keeps the ones shortened so far and leaves the rest to fit on the next open.
#[allow(clippy::too_many_arguments)]
async fn refit(
    app: &Arc<App>,
    job: &str,
    route: &resume_llm::Route,
    a: AnalysisRow,
    master_rev: &Rev,
    resume: &Resume,
    bank: &Bank,
    master: &Master,
    req: &Requirements,
) -> Result<AnalysisRow> {
    if a.master_rev == *master_rev || a.master_id != master.id {
        return Ok(a);
    }
    let measured_on = lock(&app.store).master_at(&a.master_id, &a.master_rev)?;
    if measured_on.is_none_or(|m| m.template == master.template) {
        return Ok(a);
    }
    let (s, stopped) =
        fit_rewrites(app, job, route, a.suggestions.clone(), resume, bank, master, req).await?;
    if let Some(e) = stopped {
        lock(&app.store).refit_analysis(&a.id, &a.master_rev, &s)?;
        return Err(e);
    }
    lock(&app.store).refit_analysis(&a.id, master_rev, &s)?;
    Ok(AnalysisRow {
        master_rev: master_rev.clone(),
        suggestions: s,
        ..a
    })
}

/// Suggest's rewrites that wrap to more lines than the bullets they replace, each asked once more to fit
/// ([`shorten`]) on Suggest's route, one after another (most reviews have none). A line whose call fails keeps the
/// rewrite Suggest wrote, which the fit check then leaves off the page. A Stop ends the asking: the rewrites shortened
/// so far come back with the cancel, for the caller to keep before it stops.
#[allow(clippy::too_many_arguments)]
async fn fit_rewrites(
    app: &Arc<App>,
    job: &str,
    route: &resume_llm::Route,
    mut s: Suggestions,
    resume: &Resume,
    bank: &Bank,
    master: &Master,
    req: &Requirements,
) -> Result<(Suggestions, Option<AppError>)> {
    let long = {
        let (sg, r, b, m, q) = (
            s.clone(),
            resume.clone(),
            bank.clone(),
            master.clone(),
            req.clone(),
        );
        blocking(app, move |app| {
            app.with_renderer(&m, |renderer| {
                Ok(shorten::long_rewrites(&sg, &r, &b, &q, renderer)?)
            })
        })
        .await?
    };
    for long in long {
        match shortened(app, job, route, &long).await {
            Ok(text) => {
                let (sg, m) = (s, master.clone());
                s = blocking(app, move |app| {
                    let mut sg = sg;
                    app.with_renderer(&m, |renderer| {
                        Ok(shorten::apply(&mut sg, &long, &text, renderer)?)
                    })?;
                    Ok(sg)
                })
                .await?;
            }
            Err(e) if e.kind == ErrorKind::Cancelled => return Ok((s, Some(e))),
            Err(e) => eprintln!(
                "gliide: a long rewrite stays as Suggest wrote it: {}",
                e.message
            ),
        }
    }
    Ok((s, None))
}

/// One Rewrite call: `long`'s rewrite, shorter, on `route`; usage counts it with Suggest's.
async fn shortened(
    app: &Arc<App>,
    job: &str,
    route: &resume_llm::Route,
    long: &Shorten,
) -> Result<String> {
    let llm = app.llm(route, Feature::Suggestions).await?;
    let (long, model) = (long.clone(), route.model.clone());
    let (text, out) = model_call(app, job, Stage::Suggesting, async move {
        rewrite::rewrite(&llm, &rewrite::schema(), &long.input(), &model).await
    })
    .await?;
    app.note_served(&route.model, &out);
    Ok(text)
}

/// The fit check over the draft as it stands: the tailored resume, its scores, every change's state, and the
/// highlighted pages. Saves the projected score for the posting's fit score.
pub fn rebuild(app: &App, r: &mut Review) -> Result<ReviewView> {
    let start = Instant::now();
    let draft = r.log.draft();
    let changes = draft_changes(&r.changes, &draft);
    let (t, pages) = app.with_renderer(&r.master, |renderer| {
        let t = tailor(
            &r.bank,
            &r.master,
            &r.req,
            &changes,
            &draft,
            renderer,
            today(),
        )?;
        let preview = renderer.render(&serde_json::to_string(&t.resume)?, true)?;
        Ok((t, preview.svgs()))
    })?;
    let tailor_ms = start.elapsed().as_millis() as u32;
    let status = {
        let store = lock(&app.store);
        store.set_projected(&r.id, t.projected.total)?;
        jobs::status_of(&store, &r.posting_id)?
    };
    let view = view::review(r, &changes, &draft, &t, pages, tailor_ms, status);
    r.last = Some(Last { t, changes, draft });
    Ok(view)
}

/// Runs `f` on the open review `id` (on the blocking pool), then rebuilds it.
async fn edit(
    app: &Arc<App>,
    id: &str,
    f: impl FnOnce(&App, &mut Review) -> Result<()> + Send + 'static,
) -> Result<ReviewView> {
    let id = id.to_owned();
    blocking(app, move |app| {
        let mut slot = lock(&app.review);
        let r = open(&mut slot, &id)?;
        f(app, r)?;
        rebuild(app, r)
    })
    .await
}

fn open<'a>(slot: &'a mut Option<Review>, id: &str) -> Result<&'a mut Review> {
    slot.as_mut()
        .filter(|r| r.id == id)
        .ok_or_else(AppError::replaced)
}

/// Appends `e` to the review's draft log (dropping what undo left after the cursor).
fn push(app: &App, r: &mut Review, e: DraftEvent) -> Result<()> {
    r.log = lock(&app.store).push_draft_event(&r.id, &e)?;
    Ok(())
}

/// A copy of `r` without its last rebuild, to work on outside the slot.
fn detached(r: &Review) -> Review {
    Review {
        id: r.id.clone(),
        posting_id: r.posting_id.clone(),
        posting: r.posting.clone(),
        bank: r.bank.clone(),
        master: r.master.clone(),
        req: r.req.clone(),
        model: r.model.clone(),
        agent: r.agent.clone(),
        suggestions: r.suggestions.clone(),
        changes: r.changes.clone(),
        log: r.log.clone(),
        base: r.base.clone(),
        masters: r.masters.clone(),
        last: None,
    }
}

/// `events` as one undo step: nothing for none, the event itself for one, else a `Batch`.
fn push_step(app: &App, r: &mut Review, mut events: Vec<DraftEvent>) -> Result<()> {
    match events.len() {
        0 => Ok(()),
        1 => push(app, r, events.remove(0)),
        _ => push(app, r, DraftEvent::Batch { events }),
    }
}

/// The change `key` as the last rebuild had it (with your wording; your own included).
fn change<'a>(r: &'a Review, key: &str) -> Result<&'a Change> {
    r.last
        .as_ref()
        .and_then(|l| l.changes.iter().find(|c| c.key == key))
        .ok_or_else(|| AppError::missing("This change is gone; reopen the review"))
}

/// Saves change `key`'s line as a variant of its bullet in the bank: every master and later review can show it, and
/// Suggest prefers it over new words. This review goes on as it is, its copy of the bank holding the variant too.
pub async fn save_variant(app: &Arc<App>, review: &str, key: String) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        let last = r.last.as_ref().ok_or_else(AppError::replaced)?;
        let c = change(r, &key)?;
        let bullet = view::savable(r, c, &last.t)
            .ok_or_else(|| {
                AppError::other("Only a bullet's new wording can be saved as a variant")
            })?
            .to_owned();
        let text = view::line_text(c, &last.t);
        {
            let store = lock(&app.store);
            let (_, mut bank) = store.bank()?.ok_or_else(AppError::no_bank)?;
            add_variant(&mut bank, &bullet, &text).map_err(variant_error)?;
            store.put_bank(&bank)?;
        }
        add_variant(&mut r.bank, &bullet, &text).map_err(variant_error)?;
        Ok(())
    })
    .await
}

/// Keeps "I have `skill` experience, at `entry`" (your answer to the chat's "Do you have … experience?") as a fact of
/// that bank entry: every later review and call backs `skill` there without asking again. This review's copy of the
/// bank holds it too, so the ask that goes again next can use it.
pub async fn keep_fact(
    app: &Arc<App>,
    review: &str,
    entry: String,
    skill: String,
) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        let skill = skill.trim().to_owned();
        if skill.is_empty() {
            return Err(AppError::other("Say which skill you have"));
        }
        let text = format!("Used {skill}");
        let source = FactSource {
            kind: FactKind::Review,
            at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            posting: Some(r.posting_id.clone()),
            company: Some(crate::cover::company(r).trim())
                .filter(|c| !c.is_empty())
                .map(str::to_owned),
        };
        let skills = [skill];
        let fact_error = |e: FactError| AppError::other(e.to_string());
        {
            let store = lock(&app.store);
            let (_, mut bank) = store.bank()?.ok_or_else(AppError::no_bank)?;
            add_fact(&mut bank, &entry, &text, &skills, source.clone()).map_err(fact_error)?;
            store.put_bank(&bank)?;
        }
        add_fact(&mut r.bank, &entry, &text, &skills, source).map_err(fact_error)?;
        Ok(())
    })
    .await
}

pub async fn decide(
    app: &Arc<App>,
    review: &str,
    key: String,
    decision: Option<Decision>,
) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        change(r, &key)?;
        push(
            app,
            r,
            DraftEvent::Decide {
                key,
                decision: decision.map(Into::into),
            },
        )
    })
    .await
}

/// Your wording for change `key`; `None` restores the suggestion's. Your own edits are reworded in place.
pub async fn set_wording(
    app: &Arc<App>,
    review: &str,
    key: String,
    text: Option<String>,
) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        let text = text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        let c = change(r, &key)?.clone();
        if r.log.draft().custom.iter().any(|x| x.key == key) {
            let Some(text) = text else {
                return Ok(());
            };
            let change = reworded(r, &c, &text)?;
            return push(app, r, DraftEvent::AddCustom { change });
        }
        push(app, r, DraftEvent::Word { key, text })
    })
    .await
}

pub async fn add_edit(app: &Arc<App>, review: &str, e: CustomEdit) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        let change = custom(r, e, &[])?;
        push(app, r, DraftEvent::AddCustom { change })
    })
    .await
}

pub async fn remove_edit(app: &Arc<App>, review: &str, key: String) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        if !r.log.draft().custom.iter().any(|c| c.key == key) {
            return Err(AppError::missing("Only your own edits can be removed"));
        }
        push(app, r, DraftEvent::RemoveCustom { key })
    })
    .await
}

pub async fn undo(app: &Arc<App>, review: &str) -> Result<ReviewView> {
    edit(app, review, |app, r| {
        if r.log.cursor > 0 {
            r.log = lock(&app.store).set_draft_cursor(&r.id, r.log.cursor - 1)?;
        }
        Ok(())
    })
    .await
}

pub async fn redo(app: &Arc<App>, review: &str) -> Result<ReviewView> {
    edit(app, review, |app, r| {
        if r.log.cursor < r.log.events.len() {
            r.log = lock(&app.store).set_draft_cursor(&r.id, r.log.cursor + 1)?;
        }
        Ok(())
    })
    .await
}

/// A requirement skill clicked: off the page when it's on (the change adding it off, or a removal of yours), on the
/// page when it isn't (the suggestion adding it on, else an addition of yours to the skills line that fits best).
pub async fn toggle_skill(app: &Arc<App>, review: &str, term: String) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        let last = r.last.as_ref().ok_or_else(AppError::replaced)?;
        let facts = view::skills(r, last);
        let f = facts.iter().find(|f| f.m.term == term).ok_or_else(|| {
            AppError::missing(format!("“{term}” isn't a skill this posting asks for"))
        })?;
        if let Some(reason) = &f.locked {
            return Err(AppError::other(reason.clone()));
        }
        let mut events = Vec::new();
        match f.state {
            ChipState::Add => {
                for c in &f.adders {
                    events.push(if is_custom(last, &c.key) {
                        DraftEvent::RemoveCustom { key: c.key.clone() }
                    } else {
                        DraftEvent::Decide {
                            key: c.key.clone(),
                            decision: Some(resume_core::change::Decision::Off),
                        }
                    });
                }
            }
            ChipState::Have => {
                if let Some((group, item)) = &f.item {
                    let section = group_section(&r.base, group).unwrap_or_default();
                    let mut c = Change::new(
                        Op::SkillRemove {
                            group: group.clone(),
                            item: item.clone(),
                        },
                        Origin::Yours,
                        item.clone(),
                        vec![],
                        "You said it isn't yours".to_owned(),
                        1,
                        section,
                    );
                    c.key = new_key();
                    events.push(DraftEvent::AddCustom { change: c });
                }
            }
            ChipState::Missing | ChipState::NotMine => {
                if let Some(c) = &f.removal {
                    events.push(DraftEvent::RemoveCustom { key: c.key.clone() });
                } else if !f.removers.is_empty() {
                    for c in &f.removers {
                        events.push(DraftEvent::Decide {
                            key: c.key.clone(),
                            decision: Some(resume_core::change::Decision::Off),
                        });
                    }
                } else if let Some(c) = &f.suggested {
                    events.push(DraftEvent::Decide {
                        key: c.key.clone(),
                        decision: Some(resume_core::change::Decision::On),
                    });
                } else {
                    let group = best_line(r, last, f.kind)
                        .ok_or_else(|| AppError::missing("This master has no skills line"))?;
                    let change = custom(
                        r,
                        CustomEdit::Skill {
                            group,
                            item: f.m.term.clone(),
                        },
                        &[],
                    )?;
                    events.push(DraftEvent::AddCustom { change });
                }
            }
        }
        // One click is one undo step.
        push_step(app, r, events)
    })
    .await
}

/// The tailored resume as the last rebuild made it, or the resolved master before one.
fn current(r: &Review) -> &Resume {
    r.last.as_ref().map_or(&r.base, |l| &l.t.resume)
}

/// Where your own new edits can go: the entries and skills lines currently on the page.
pub fn edit_targets(app: &App, review: &str) -> Result<EditTargets> {
    let mut slot = lock(&app.review);
    let r = open(&mut slot, review)?;
    Ok(targets_of(current(r)))
}

fn targets_of(resume: &Resume) -> EditTargets {
    let mut t = EditTargets {
        entries: vec![],
        groups: vec![],
    };
    for s in &resume.sections {
        if s.kind != Some(SectionKind::Summary) {
            for e in &s.entries {
                let label = view::entry_label(e);
                if !label.is_empty() {
                    t.entries.push(Target {
                        id: e.id.clone(),
                        label,
                    });
                }
            }
        }
        for g in &s.groups {
            t.groups.push(Target {
                id: g.id.clone(),
                label: g.label.clone(),
            });
        }
    }
    t
}

/// What a rewrite needs, taken from the review before the model call.
struct RewriteJob {
    posting_id: String,
    line: String,
    facts: String,
    terms: Vec<String>,
    budget: usize,
}

/// One model call: change `key`'s line rewritten per `note`, checked by the grounding validator, and set as your
/// wording.
pub async fn rewrite(app: &Arc<App>, review: &str, key: String, note: String) -> Result<Rewritten> {
    let id = review.to_owned();
    let k = key.clone();
    let job = blocking(app, move |app| {
        let mut slot = lock(&app.review);
        let r = open(&mut slot, &id)?;
        rewrite_job(r, &k)
    })
    .await?;
    let text = rewritten(app, job, note).await?;
    let id = review.to_owned();
    blocking(app, move |app| {
        let mut slot = lock(&app.review);
        let r = open(&mut slot, &id)?;
        let c = change(r, &key)?.clone();
        let flags = grounding(r, &op_with_text(&c.op, &text), &c.before, &[]);
        if r.log.draft().custom.iter().any(|x| x.key == key) {
            let change = reworded(r, &c, &text)?;
            push(app, r, DraftEvent::AddCustom { change })?;
        } else {
            push(
                app,
                r,
                DraftEvent::Word {
                    key,
                    text: Some(text),
                },
            )?;
        }
        Ok(Rewritten {
            review: rebuild(app, r)?,
            flags,
        })
    })
    .await
}

/// One model call: a line no change touches (`line`, or the summary when `None`) rewritten per `note`, checked by
/// the grounding validator, and added as your edit.
pub async fn rewrite_line(
    app: &Arc<App>,
    review: &str,
    line: Option<String>,
    note: String,
) -> Result<Rewritten> {
    let id = review.to_owned();
    let l = line.clone();
    let job = blocking(app, move |app| {
        let mut slot = lock(&app.review);
        let r = open(&mut slot, &id)?;
        line_job(r, l.as_deref())
    })
    .await?;
    let text = rewritten(app, job, note).await?;
    let id = review.to_owned();
    blocking(app, move |app| {
        let mut slot = lock(&app.review);
        let r = open(&mut slot, &id)?;
        let edit = match line {
            Some(line) => CustomEdit::Line { line, text },
            None => CustomEdit::Summary { text },
        };
        let change = custom(r, edit, &[])?;
        let flags = change.flags.clone();
        push(app, r, DraftEvent::AddCustom { change })?;
        Ok(Rewritten {
            review: rebuild(app, r)?,
            flags,
        })
    })
    .await
}

/// The Rewrite model call for `job`: the new line, per `note`.
async fn rewritten(app: &Arc<App>, job: RewriteJob, note: String) -> Result<String> {
    let route = app.route(Feature::Rewrite);
    let llm = app.llm(&route, Feature::Rewrite).await?;
    let model = route.model;
    let (line, facts, terms, budget) = (job.line, job.facts, job.terms, job.budget);
    let m = model.clone();
    let (text, out) = model_call(app, &job.posting_id, Stage::Rewriting, async move {
        let input = RewriteInput {
            line: &line,
            facts: &facts,
            terms: &terms,
            note: &note,
            budget,
        };
        rewrite::rewrite(&llm, &rewrite::schema(), &input, &m).await
    })
    .await?;
    app.note_served(&model, &out);
    Ok(text)
}

fn rewrite_job(r: &Review, key: &str) -> Result<RewriteJob> {
    let last = r.last.as_ref().ok_or_else(AppError::replaced)?;
    let c = change(r, key)?;
    if !view::rewritable(&c.op) {
        return Err(AppError::other(
            "Only bullets and the summary can be rewritten",
        ));
    }
    let line = view::line_text(c, &last.t);
    let terms = r.req.skills.iter().map(|s| s.term.clone()).collect();
    let (facts, budget) = match &c.op {
        Op::Summary { .. } => (suggest::tagged_text(&last.t.resume), rewrite::SUMMARY_CHARS),
        Op::Add { entry, .. } => (
            entry_of(&r.bank, entry)
                .map(rewrite::entry_facts)
                .unwrap_or_default(),
            rewrite::budget(&line),
        ),
        op => {
            let target = view::target_line(op).unwrap_or_default();
            (
                entry_holding(&r.bank, target)
                    .map(rewrite::entry_facts)
                    .unwrap_or_default(),
                rewrite::budget(&c.before),
            )
        }
    };
    Ok(RewriteJob {
        posting_id: r.posting_id.clone(),
        line,
        facts,
        terms,
        budget,
    })
}

/// What a rewrite of a line no change touches needs: the line on the page (the summary when `line` is `None`) and
/// the facts it may draw on.
fn line_job(r: &Review, line: Option<&str>) -> Result<RewriteJob> {
    let now = current(r);
    let (text, facts, budget) = match line {
        None => {
            let (text, _) = summary_of(now);
            if text.trim().is_empty() {
                return Err(AppError::missing("This master has no summary to rewrite"));
            }
            (text, suggest::tagged_text(now), rewrite::SUMMARY_CHARS)
        }
        Some(line) => {
            if line.contains('#') {
                return Err(AppError::other(
                    "Only bullets and the summary can be rewritten",
                ));
            }
            let (text, _) = line_of(now, line)
                .ok_or_else(|| AppError::missing("This line isn't on the resume"))?;
            let facts = entry_holding(&r.bank, line)
                .map(rewrite::entry_facts)
                .unwrap_or_default();
            let budget = rewrite::budget(&text);
            (text, facts, budget)
        }
    };
    Ok(RewriteJob {
        posting_id: r.posting_id.clone(),
        line: text,
        facts,
        terms: r.req.skills.iter().map(|s| s.term.clone()).collect(),
        budget,
    })
}

/// What an instruction needs, taken from the review before the model call.
struct InstructJob {
    posting_id: String,
    /// The tailored resume as it reads now.
    resume: Resume,
    terms: Vec<(String, bool)>,
    /// Actual Typst page count and wrapped line counts for the current page.
    layout: LayoutInfo,
    /// Currently active changes on the page (for dry-run layout verification).
    in_changes: Vec<Change>,
    /// The review as it was (its bank is the call's): the edits land on it should another be open by the time the
    /// model answers.
    aside: Review,
}

fn layout_of(metrics: &resume_render::Metrics, page_limit: u32) -> LayoutInfo {
    let mut line_counts = Vec::with_capacity(metrics.bullets.len() + metrics.groups.len());
    for b in &metrics.bullets {
        line_counts.push((b.id.clone(), b.lines));
    }
    for g in &metrics.groups {
        line_counts.push((g.id.clone(), g.lines));
    }
    LayoutInfo {
        pages: metrics.pages,
        page_limit,
        line_counts,
    }
}

/// True when the instruction explicitly aims to fit the resume on a page limit or fix page overflow.
fn wants_fit(instruction: &str) -> bool {
    let lower = instruction.to_lowercase();
    [
        "one page",
        "1 page",
        "1-page",
        "one-page",
        "single page",
        "fit on",
        "fit this",
        "fit the",
        "page limit",
        "second page",
        "2 pages",
        "overflow",
        "too long",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

/// Simulates applying `proposed` on top of `in_changes` and compiling through Typst to verify resulting page count.
fn dry_run_layout(
    app: &App,
    aside: &Review,
    in_changes: &[Change],
    proposed: &[Change],
) -> Option<(Resume, LayoutInfo)> {
    let mut active: Vec<&Change> = in_changes
        .iter()
        .filter(|c| !proposed.iter().any(|p| same_line(&p.op, &c.op)))
        .collect();
    active.extend(proposed.iter());
    let sim_resume = resume_core::apply::apply(&aside.bank, &aside.master, &active).ok()?;
    let json = serde_json::to_string(&sim_resume).ok()?;
    let rendered = app
        .with_renderer(&aside.master, |renderer| Ok(renderer.render(&json, false)?))
        .ok()?;
    let layout = layout_of(&rendered.metrics, aside.master.page_limit);
    Some((sim_resume, layout))
}

/// Merges a follow-up repair pass's edits into the first pass's edits: if the second pass replaces the same line,
/// subtitle, summary, or section order, the tighter second-pass edit wins; otherwise it is appended.
fn merge_edits(mut first: Vec<instruct::Edit>, second: Vec<instruct::Edit>) -> Vec<instruct::Edit> {
    let slot = |e: &instruct::Edit| -> Option<String> {
        let id = e.id.trim();
        match e.kind {
            EditKind::Line | EditKind::Cut => Some(format!("line:{id}")),
            EditKind::Summary => Some("summary".to_owned()),
            EditKind::Subtitle => Some(format!("subtitle:{id}")),
            EditKind::Reorder => Some(format!("reorder:{id}")),
            EditKind::Include => Some(format!("include:{id}")),
            EditKind::SwapEntry => Some(format!("swap:{id}")),
            EditKind::Exclude => Some(format!("exclude:{id}")),
            EditKind::ExcludeSkillLine => Some(format!("exclude_group:{id}")),
            EditKind::ExcludeSection => Some(format!("exclude_section:{id}")),
            _ => None,
        }
    };
    for e in second {
        if let Some(k) = slot(&e)
            && let Some(pos) = first.iter().position(|x| slot(x).as_deref() == Some(k.as_str()))
        {
            first[pos] = e;
            continue;
        }
        first.push(e);
    }
    first
}

/// One model call (plus an automatic 1-pass layout repair when a fit-to-page request still overflows): a free-form
/// instruction turned into edits within `scope` (ids of entries, bullets, note lines, skills lines or `summary`;
/// empty for anywhere). `confirmed` names skills you say you have though the resume doesn't show them: the model may
/// use them. When `auto_apply` is false, each edit lands pending (off the page until accepted); when `auto_apply` is
/// true, every placed edit lands on the page immediately in one atomic undo step, displacing conflicting edits on the
/// same line.
pub async fn instruct(
    app: &Arc<App>,
    review: &str,
    instruction: String,
    scope: Vec<String>,
    confirmed: Vec<String>,
    history: Vec<InstructTurn>,
    auto_apply: bool,
) -> Result<Instructed> {
    let instruction = instruction.trim().to_owned();
    if instruction.is_empty() {
        return Err(AppError::other("Write an instruction first"));
    }
    let confirmed = normalized(confirmed);
    let history_items: Vec<HistoryItem> = history
        .into_iter()
        .map(|h| HistoryItem {
            ask: h.ask,
            reply: h.reply,
            outcome: h.outcome,
        })
        .collect();
    // Your word for this call's grounding: the skills you confirmed and the instruction itself.
    let vouched: Vec<String> = confirmed.iter().cloned().chain([instruction.clone()]).collect();
    let id = review.to_owned();
    let InstructJob {
        posting_id,
        resume,
        terms,
        layout,
        in_changes,
        aside,
    } = blocking(app, move |app| {
        let mut slot = lock(&app.review);
        let r = open(&mut slot, &id)?;
        let last = r.last.as_ref().ok_or_else(AppError::replaced)?;
        let in_changes = last
            .changes
            .iter()
            .filter(|c| matches!(last.t.states.get(&c.key), Some(State::In | State::Forced { .. })))
            .cloned()
            .collect();
        Ok(InstructJob {
            posting_id: r.posting_id.clone(),
            terms: instruct::terms(&r.req, &last.t.resume),
            layout: layout_of(&last.t.rendered.metrics, r.master.page_limit),
            resume: last.t.resume.clone(),
            in_changes,
            aside: detached(r),
        })
    })
    .await?;
    let route = app.route(Feature::Chat);
    let llm = app.llm(&route, Feature::Chat).await?;
    let model = route.model.clone();
    let s = scope.clone();
    let c = confirmed.clone();
    let m = model.clone();
    let hist = history_items.clone();
    let instr = instruction.clone();
    let layout_for_call = layout.clone();
    let resume_for_call = resume.clone();
    let ((mut reply, out), mut aside) =
        model_call(app, &posting_id, Stage::Instructing, async move {
            let input = InstructInput {
                resume: &resume_for_call,
                bank: &aside.bank,
                terms: &terms,
                scope: &s,
                confirmed: &c,
                layout: Some(&layout_for_call),
                history: &hist,
                instruction: &instr,
            };
            let answer = instruct::instruct(&llm, &instruct::schema(), &input, &m).await?;
            Ok((answer, aside))
        })
        .await?;
    app.note_served(&model, &out);
    let mut served_model = out.served(&model).map_or(model.clone(), str::to_owned);

    // Dry-run layout check: when the user asked to fit on the page limit and the resume was over, simulate applying
    // Pass 1's edits in Typst. If it still overflows, run one targeted repair pass with the updated layout metrics.
    if wants_fit(&instruction) && layout.pages > layout.page_limit && !reply.edits.is_empty() {
        let dry_edits = reply.edits.clone();
        let dry_scope = scope.clone();
        let dry_vouched = vouched.clone();
        let dry_resume = resume.clone();
        let dry_in = in_changes.clone();
        let aside_for_dry = detached(&aside);
        let sim = blocking(app, move |app| {
            let placed = place(
                &aside_for_dry.base,
                &dry_resume,
                Some(&aside_for_dry.bank),
                &dry_scope,
                dry_edits,
                |e| custom_on(&aside_for_dry, &dry_resume, e, &dry_vouched),
            );
            Ok(dry_run_layout(app, &aside_for_dry, &dry_in, &placed.changes))
        })
        .await?;

        if let Some((sim_resume, sim_layout)) = sim
            && sim_layout.pages > aside.master.page_limit
        {
            let sim_terms = instruct::terms(&aside.req, &sim_resume);
            let limit = aside.master.page_limit;
            let repair_note = format!(
                "After your first set of edits, the resume still renders at {} pages (limit: {}). \
                 Propose additional trims — tighten multi-line bullets, cut redundant bullets or long note lines \
                 (like coursework), or trim subtitles/skills lines — so it fits on {} {} while honoring: {}",
                sim_layout.pages,
                limit,
                limit,
                if limit == 1 { "page" } else { "pages" },
                instruction
            );
            let llm2 = app.llm(&route, Feature::Chat).await?;
            let s2 = scope.clone();
            let c2 = confirmed.clone();
            let m2 = model.clone();
            let hist2 = history_items;
            let bank2 = aside.bank.clone();
            let repair = model_call(app, &posting_id, Stage::Instructing, async move {
                let input = InstructInput {
                    resume: &sim_resume,
                    bank: &bank2,
                    terms: &sim_terms,
                    scope: &s2,
                    confirmed: &c2,
                    layout: Some(&sim_layout),
                    history: &hist2,
                    instruction: &repair_note,
                };
                instruct::instruct(&llm2, &instruct::schema(), &input, &m2).await
            })
            .await;
            if let Ok((reply2, out2)) = repair {
                app.note_served(&model, &out2);
                served_model = out2.served(&model).map_or(served_model, str::to_owned);
                reply.edits = merge_edits(reply.edits, reply2.edits);
                if !reply2.reply.is_empty() {
                    reply.reply = reply2.reply;
                }
                reply.skipped.extend(reply2.skipped);
            }
        }
    }

    blocking(app, move |app| {
        let mut slot = lock(&app.review);
        let r = match slot.as_mut().filter(|r| r.id == aside.id) {
            Some(r) => r,
            // You left the job: its review, as the store has its draft now, takes the edits.
            None => {
                aside.log = lock(&app.store).draft(&aside.id)?;
                rebuild(app, &mut aside)?;
                &mut aside
            }
        };
        let last = r.last.as_ref().ok_or_else(AppError::replaced)?;
        let mut placed = place(
            &r.base,
            &last.t.resume,
            Some(&r.bank),
            &scope,
            reply.edits,
            |e| custom(r, e, &vouched),
        );
        let mut displaced_out = Vec::new();
        if !placed.changes.is_empty() {
            let mut events = Vec::new();
            if auto_apply {
                for new_c in &placed.changes {
                    for existing in &last.changes {
                        let on = matches!(
                            last.t.states.get(&existing.key),
                            Some(State::In | State::Forced { .. })
                        );
                        if on
                            && same_line(&new_c.op, &existing.op)
                            && !displaced_out.iter().any(|d: &Displaced| d.key == existing.key)
                        {
                            displaced_out.push(Displaced {
                                key: existing.key.clone(),
                                by: new_c.key.clone(),
                            });
                        }
                    }
                }
                for c in placed.changes {
                    let key = c.key.clone();
                    events.push(DraftEvent::AddCustom { change: c });
                    events.push(DraftEvent::Decide {
                        key,
                        decision: Some(resume_core::change::Decision::On),
                    });
                }
                for d in &displaced_out {
                    events.push(DraftEvent::Decide {
                        key: d.key.clone(),
                        decision: Some(resume_core::change::Decision::Off),
                    });
                }
            } else {
                for c in placed.changes {
                    let key = c.key.clone();
                    events.push(DraftEvent::AddCustom { change: c });
                    events.push(DraftEvent::Decide {
                        key,
                        decision: Some(resume_core::change::Decision::Off),
                    });
                }
            }
            push(app, r, DraftEvent::Batch { events })?;
        }
        let mut skipped: Vec<Skipped> = reply
            .skipped
            .into_iter()
            .map(|s| {
                let term = s.term.trim();
                Skipped {
                    what: s.what.trim().to_owned(),
                    why: s.why.trim().to_owned(),
                    term: (!term.is_empty()).then(|| term.to_owned()),
                }
            })
            .collect();
        skipped.append(&mut placed.skipped);
        Ok(Instructed {
            review: rebuild(app, r)?,
            reply: reply.reply,
            model: served_model,
            proposals: placed.proposals,
            displaced: displaced_out,
            applied: auto_apply,
            skipped,
        })
    })
    .await
}

/// `names` trimmed, without empty entries or case-insensitive repeats, in their order.
fn normalized(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for n in names {
        let n = n.trim();
        if !n.is_empty() && !out.iter().any(|o| o.to_lowercase() == n.to_lowercase()) {
            out.push(n.to_owned());
        }
    }
    out
}

/// The model's edits placed on the review: the changes to land, the pending batch event (`None` when none could be
/// placed), what each proposes, and the edits that couldn't be.
struct Placed {
    changes: Vec<Change>,
    step: Option<DraftEvent>,
    proposals: Vec<Proposal>,
    skipped: Vec<Skipped>,
}

/// The entry id a bullet or note-line (`entry#n`) id belongs to on `resume`.
fn entry_of_line<'a>(resume: &'a Resume, id: &str) -> Option<&'a str> {
    if let Some((entry, n)) = id.rsplit_once('#')
        && n.parse::<usize>().is_ok()
    {
        return resume
            .sections
            .iter()
            .flat_map(|s| &s.entries)
            .find(|en| en.id == entry)
            .map(|en| en.id.as_str());
    }
    resume
        .sections
        .iter()
        .flat_map(|s| &s.entries)
        .find(|en| en.bullets.iter().any(|b| b.id == id))
        .map(|en| en.id.as_str())
}

/// Places `edits` within `scope` (empty: anywhere) on the master `base`, as `now` (the tailored resume) reads:
/// each becomes a [`CustomEdit`], made a change by `make`. An edit is skipped when its target isn't on the resume,
/// lies outside the scope, or already reads that way, or when an earlier edit took its slot.
fn place(
    base: &Resume,
    now: &Resume,
    bank: Option<&Bank>,
    scope: &[String],
    edits: Vec<instruct::Edit>,
    mut make: impl FnMut(CustomEdit) -> Result<Change>,
) -> Placed {
    let anywhere = scope.is_empty();
    let scoped = |id: &str| anywhere || scope.iter().any(|s| s == id);
    let mut taken: Vec<String> = Vec::new();
    let mut changes = Vec::new();
    let mut events = Vec::new();
    let mut proposals = Vec::new();
    let mut skipped = Vec::new();
    for e in edits {
        let text = e.text.trim().to_owned();
        let id = e.id.trim().to_owned();
        let what = if text.is_empty() {
            id.clone()
        } else {
            text.clone()
        };
        let unplaced = || {
            format!(
                "Couldn't place an edit for {}",
                if id.is_empty() { "the summary" } else { &id }
            )
        };
        let placed: std::result::Result<(CustomEdit, Option<String>, String), String> = (|| {
            if text.is_empty()
                && !matches!(
                    e.kind,
                    EditKind::Cut
                        | EditKind::Subtitle
                        | EditKind::Include
                        | EditKind::Exclude
                        | EditKind::ExcludeSkillLine
                        | EditKind::ExcludeSection
                )
            {
                return Err(unplaced());
            }
            match e.kind {
                EditKind::Line => {
                    let (was, _) = line_of(now, &id).ok_or_else(unplaced)?;
                    let entry = entry_of_line(now, &id).unwrap_or_default();
                    if !(scoped(&id) || (!entry.is_empty() && scoped(entry))) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    if was.trim() == text {
                        return Err(format!("{id} already reads that way"));
                    }
                    Ok((
                        CustomEdit::Line {
                            line: id.clone(),
                            text: text.clone(),
                        },
                        Some(was),
                        id.clone(),
                    ))
                }
                EditKind::Cut => {
                    let (was, _) = line_of(now, &id).ok_or_else(unplaced)?;
                    let entry = entry_of_line(now, &id).unwrap_or_default();
                    if !(scoped(&id) || (!entry.is_empty() && scoped(entry))) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    Ok((CustomEdit::Cut { bullet: id.clone() }, Some(was), id.clone()))
                }
                EditKind::Summary => {
                    let (was, section) = summary_of(now);
                    if !(scoped("summary") || scoped(&section)) {
                        return Err("The summary is outside what you picked".to_owned());
                    }
                    if was.trim() == text {
                        return Err("The summary already reads that way".to_owned());
                    }
                    Ok((
                        CustomEdit::Summary { text: text.clone() },
                        (!was.trim().is_empty()).then_some(was),
                        "summary".to_owned(),
                    ))
                }
                EditKind::Bullet => {
                    entry_section(now, &id).ok_or_else(unplaced)?;
                    if !scoped(&id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    let has = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.entries)
                        .filter(|en| en.id == id)
                        .flat_map(|en| &en.bullets)
                        .any(|b| b.text.trim() == text);
                    if has {
                        return Err(format!("{id} already has that bullet"));
                    }
                    Ok((
                        CustomEdit::Bullet {
                            entry: id.clone(),
                            text: text.clone(),
                        },
                        None,
                        format!("{id}+{}", text.to_lowercase()),
                    ))
                }
                EditKind::Subtitle => {
                    let cur = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.entries)
                        .find(|en| en.id == id)
                        .ok_or_else(unplaced)?;
                    if !scoped(&id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    if cur.subtitle.trim() == text {
                        return Err(format!("{id} already has that subtitle"));
                    }
                    Ok((
                        CustomEdit::Subtitle {
                            entry: id.clone(),
                            text: text.clone(),
                        },
                        (!cur.subtitle.trim().is_empty()).then(|| cur.subtitle.clone()),
                        format!("subtitle:{id}"),
                    ))
                }
                EditKind::Reorder => {
                    let sec = now
                        .sections
                        .iter()
                        .find(|s| s.id == id)
                        .ok_or_else(unplaced)?;
                    let current_ids: Vec<String> =
                        sec.entries.iter().map(|en| en.id.clone()).collect();
                    if !(anywhere
                        || scoped(&id)
                        || current_ids.iter().any(|eid| scoped(eid)))
                    {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    let mut ordered: Vec<String> = Vec::new();
                    for part in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        if current_ids.iter().any(|c| c == part)
                            && !ordered.iter().any(|o| o == part)
                        {
                            ordered.push(part.to_owned());
                        }
                    }
                    for c in &current_ids {
                        if !ordered.iter().any(|o| o == c) {
                            ordered.push(c.clone());
                        }
                    }
                    if ordered.len() < 2 || ordered == current_ids {
                        return Err(format!("{id} is already in that order"));
                    }
                    Ok((
                        CustomEdit::Reorder {
                            section: id.clone(),
                            entries: ordered,
                        },
                        Some(current_ids.join(", ")),
                        format!("reorder:{id}"),
                    ))
                }
                EditKind::Skill => {
                    group_section(now, &id).ok_or_else(unplaced)?;
                    if !scoped(&id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    let has = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.groups)
                        .filter(|g| g.id == id)
                        .flat_map(|g| &g.items)
                        .any(|i| i.trim().eq_ignore_ascii_case(&text));
                    if has {
                        return Err(format!("{id} already lists {text}"));
                    }
                    Ok((
                        CustomEdit::Skill {
                            group: id.clone(),
                            item: text.clone(),
                        },
                        None,
                        format!("{id}+{}", text.to_lowercase()),
                    ))
                }
                EditKind::RemoveSkill => {
                    group_section(now, &id).ok_or_else(unplaced)?;
                    if !scoped(&id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    let exact = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.groups)
                        .filter(|g| g.id == id)
                        .flat_map(|g| &g.items)
                        .find(|i| i.trim().eq_ignore_ascii_case(&text))
                        .cloned();
                    let Some(exact) = exact else {
                        return Err(format!("{id} doesn't list {text}"));
                    };
                    Ok((
                        CustomEdit::RemoveSkill {
                            group: id.clone(),
                            item: exact.clone(),
                        },
                        Some(exact.clone()),
                        format!("{id}-{}", exact.to_lowercase()),
                    ))
                }
                EditKind::RenameSkill => {
                    group_section(now, &id).ok_or_else(unplaced)?;
                    if !scoped(&id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    let (from_raw, to_raw) = text
                        .split_once("=>")
                        .or_else(|| text.split_once("->"))
                        .ok_or_else(unplaced)?;
                    let (from_raw, to) = (from_raw.trim(), to_raw.trim().to_owned());
                    if from_raw.is_empty() || to.is_empty() {
                        return Err(unplaced());
                    }
                    let exact = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.groups)
                        .filter(|g| g.id == id)
                        .flat_map(|g| &g.items)
                        .find(|i| i.trim().eq_ignore_ascii_case(from_raw))
                        .cloned()
                        .ok_or_else(|| format!("{id} doesn't list {from_raw}"))?;
                    if exact == to {
                        return Err(format!("{id} already lists {to}"));
                    }
                    Ok((
                        CustomEdit::RenameSkill {
                            group: id.clone(),
                            from: exact.clone(),
                            to,
                        },
                        Some(exact.clone()),
                        format!("{id}~{}", exact.to_lowercase()),
                    ))
                }
                EditKind::MoveSkill => {
                    group_section(now, &id).ok_or_else(unplaced)?;
                    let (to_raw, item_raw) = text.split_once(':').ok_or_else(unplaced)?;
                    let (to, item_raw) = (to_raw.trim().to_owned(), item_raw.trim());
                    if to.is_empty() || item_raw.is_empty() || to == id {
                        return Err(unplaced());
                    }
                    group_section(now, &to).ok_or_else(unplaced)?;
                    if !(anywhere || scoped(&id) || scoped(&to)) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    let exact = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.groups)
                        .filter(|g| g.id == id)
                        .flat_map(|g| &g.items)
                        .find(|i| i.trim().eq_ignore_ascii_case(item_raw))
                        .cloned()
                        .ok_or_else(|| format!("{id} doesn't list {item_raw}"))?;
                    Ok((
                        CustomEdit::MoveSkill {
                            from: id.clone(),
                            to,
                            item: exact.clone(),
                        },
                        Some(exact.clone()),
                        format!("{id}>{}" , exact.to_lowercase()),
                    ))
                }
                EditKind::Include => {
                    if !anywhere && !scoped(&id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    if entry_section(now, &id).is_some() {
                        return Err(format!("{id} is already on the resume"));
                    }
                    let Some(bank) = bank else {
                        return Err(unplaced());
                    };
                    let Some(be) = entry_of(bank, &id) else {
                        return Err(unplaced());
                    };
                    let bullets: Vec<String> = if text.is_empty() {
                        Vec::new()
                    } else {
                        text.split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && be.bullets.iter().any(|b| b.id == *s))
                            .map(str::to_owned)
                            .collect()
                    };
                    Ok((
                        CustomEdit::Include {
                            entry: id.clone(),
                            bullets,
                        },
                        None,
                        format!("include:{id}"),
                    ))
                }
                EditKind::SwapEntry => {
                    if entry_section(now, &id).is_none() {
                        return Err(if entry_section(base, &id).is_some() {
                            format!("{id} isn't currently on the resume")
                        } else {
                            unplaced()
                        });
                    }
                    let (in_id, bullet_list) = match text.split_once(':') {
                        Some((e, bs)) => (e.trim(), bs.trim()),
                        None => (text.as_str(), ""),
                    };
                    if in_id.is_empty() {
                        return Err(unplaced());
                    }
                    if !anywhere && !scoped(&id) && !scoped(in_id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    if entry_section(now, in_id).is_some() {
                        return Err(format!("{in_id} is already on the resume"));
                    }
                    let Some(bank) = bank else {
                        return Err(unplaced());
                    };
                    let Some(be) = entry_of(bank, in_id) else {
                        return Err(format!("{in_id} isn't in your experience bank"));
                    };
                    let bullets: Vec<String> = if bullet_list.is_empty() {
                        Vec::new()
                    } else {
                        bullet_list
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty() && be.bullets.iter().any(|b| b.id == *s))
                            .map(str::to_owned)
                            .collect()
                    };
                    let out_name = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.entries)
                        .find(|en| en.id == id)
                        .map(|en| en.name.clone())
                        .unwrap_or_else(|| id.clone());
                    Ok((
                        CustomEdit::SwapEntry {
                            out: id.clone(),
                            entry: in_id.to_owned(),
                            bullets,
                        },
                        Some(out_name),
                        format!("swap:{id}"),
                    ))
                }
                EditKind::Exclude => {
                    if entry_section(now, &id).is_none() {
                        return Err(if entry_section(base, &id).is_some() {
                            format!("{id} isn't currently on the resume")
                        } else {
                            unplaced()
                        });
                    }
                    if !scoped(&id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    let out_name = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.entries)
                        .find(|en| en.id == id)
                        .map(|en| en.name.clone())
                        .unwrap_or_else(|| id.clone());
                    Ok((
                        CustomEdit::Exclude { entry: id.clone() },
                        Some(out_name),
                        format!("exclude:{id}"),
                    ))
                }
                EditKind::ExcludeSkillLine => {
                    group_section(now, &id).ok_or_else(unplaced)?;
                    if !scoped(&id) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    let label = now
                        .sections
                        .iter()
                        .flat_map(|s| &s.groups)
                        .find(|g| g.id == id)
                        .map(|g| g.label.clone())
                        .unwrap_or_else(|| id.clone());
                    Ok((
                        CustomEdit::ExcludeGroup { group: id.clone() },
                        Some(label),
                        format!("exclude_group:{id}"),
                    ))
                }
                EditKind::ExcludeSection => {
                    let sec = now
                        .sections
                        .iter()
                        .find(|s| s.id == id)
                        .ok_or_else(unplaced)?;
                    if !(anywhere || scoped(&id)) {
                        return Err(format!("{id} is outside what you picked"));
                    }
                    Ok((
                        CustomEdit::ExcludeSection { section: id.clone() },
                        Some(view::sentence_case(&sec.title)),
                        format!("exclude_section:{id}"),
                    ))
                }
            }
        })(
        );
        let (edit, was, target) = match placed {
            Ok(p) => p,
            Err(why) => {
                skipped.push(Skipped {
                    what,
                    why,
                    term: None,
                });
                continue;
            }
        };
        if taken.contains(&target) {
            skipped.push(Skipped {
                what,
                why: "Another edit already took this line".to_owned(),
                term: None,
            });
            continue;
        }
        let change = match make(edit.clone()) {
            Ok(c) => c,
            Err(err) => {
                skipped.push(Skipped {
                    what,
                    why: err.message,
                    term: None,
                });
                continue;
            }
        };
        taken.push(target);
        proposals.push(Proposal {
            key: change.key.clone(),
            edit,
            why: e.why.trim().to_owned(),
            was,
            flags: change.flags.clone(),
        });
        let key = change.key.clone();
        changes.push(change.clone());
        events.push(DraftEvent::AddCustom { change });
        events.push(DraftEvent::Decide {
            key,
            decision: Some(resume_core::change::Decision::Off),
        });
    }
    Placed {
        changes,
        step: (!events.is_empty()).then_some(DraftEvent::Batch { events }),
        proposals,
        skipped,
    }
}

/// Changes `keys` on, in one undo step; every other change on the page that holds the same line (the same bullet or
/// note line, or the summary) goes off to make room.
pub async fn accept(app: &Arc<App>, review: &str, keys: Vec<String>) -> Result<Accepted> {
    let id = review.to_owned();
    blocking(app, move |app| {
        let mut slot = lock(&app.review);
        let r = open(&mut slot, &id)?;
        let last = r.last.as_ref().ok_or_else(AppError::replaced)?;
        let displaced = displaced(&last.changes, &last.t.states, &keys)?;
        let on = keys.into_iter().map(|key| DraftEvent::Decide {
            key,
            decision: Some(resume_core::change::Decision::On),
        });
        let off = displaced.iter().map(|d| DraftEvent::Decide {
            key: d.key.clone(),
            decision: Some(resume_core::change::Decision::Off),
        });
        push_step(app, r, on.chain(off).collect())?;
        Ok(Accepted {
            review: rebuild(app, r)?,
            displaced,
        })
    })
    .await
}

/// The changes on the page (in or forced) other than `keys` that hold a line one of `keys` targets, each with the
/// key that takes it. An unknown key fails.
fn displaced(
    changes: &[Change],
    states: &BTreeMap<String, State>,
    keys: &[String],
) -> Result<Vec<Displaced>> {
    let mut out: Vec<Displaced> = Vec::new();
    for key in keys {
        let a = changes
            .iter()
            .find(|c| &c.key == key)
            .ok_or_else(|| AppError::missing("This change is gone; reopen the review"))?;
        for c in changes {
            let on = matches!(states.get(&c.key), Some(State::In | State::Forced { .. }));
            if on
                && !keys.contains(&c.key)
                && same_line(&a.op, &c.op)
                && !out.iter().any(|d| d.key == c.key)
            {
                out.push(Displaced {
                    key: c.key.clone(),
                    by: key.clone(),
                });
            }
        }
    }
    Ok(out)
}

/// Both ops hold one slot: the same bullet or note line, both the summary, the same entry's subtitle, or the same
/// section's reorder.
fn same_line(a: &Op, b: &Op) -> bool {
    if let (Some(x), Some(y)) = (view::target_line(a), view::target_line(b)) {
        return x == y;
    }
    match (a, b) {
        (Op::Summary { .. }, Op::Summary { .. }) => true,
        (Op::Subtitle { entry: x, .. }, Op::Subtitle { entry: y, .. }) => x == y,
        (Op::Reorder { section: x, .. }, Op::Reorder { section: y, .. }) => x == y,
        _ => false,
    }
}

/// Changes `keys` turned down, in one undo step: your own edits removed, suggestions turned off.
pub async fn reject(app: &Arc<App>, review: &str, keys: Vec<String>) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        let last = r.last.as_ref().ok_or_else(AppError::replaced)?;
        let mut events = Vec::with_capacity(keys.len());
        for key in keys {
            change(r, &key)?;
            events.push(if is_custom(last, &key) {
                DraftEvent::RemoveCustom { key }
            } else {
                DraftEvent::Decide {
                    key,
                    decision: Some(resume_core::change::Decision::Off),
                }
            });
        }
        push_step(app, r, events)
    })
    .await
}

/// A rewind of the chat, in one undo step: `keys` (the proposals of the asks taken back) off the page (your own edits
/// removed, suggestions turned off), and `restore` (changes accepting them turned off) back to their default.
pub async fn withdraw(
    app: &Arc<App>,
    review: &str,
    keys: Vec<String>,
    restore: Vec<String>,
) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        let last = r.last.as_ref().ok_or_else(AppError::replaced)?;
        let mut events = Vec::with_capacity(keys.len() + restore.len());
        for key in restore.into_iter().filter(|k| !keys.contains(k)) {
            change(r, &key)?;
            events.push(DraftEvent::Decide {
                key,
                decision: None,
            });
        }
        for key in keys {
            change(r, &key)?;
            events.push(if is_custom(last, &key) {
                DraftEvent::RemoveCustom { key }
            } else {
                DraftEvent::Decide {
                    key,
                    decision: Some(resume_core::change::Decision::Off),
                }
            });
        }
        push_step(app, r, events)
    })
    .await
}

/// Several decisions as one undo step.
pub async fn settle(
    app: &Arc<App>,
    review: &str,
    decisions: Vec<KeyDecision>,
) -> Result<ReviewView> {
    edit(app, review, move |app, r| {
        let mut events = Vec::with_capacity(decisions.len());
        for d in decisions {
            change(r, &d.key)?;
            events.push(DraftEvent::Decide {
                key: d.key,
                decision: d.decision.map(Into::into),
            });
        }
        push_step(app, r, events)
    })
    .await
}

/// Your own edit as a change: its target checked, the requirement terms it adds as hits, and the grounding
/// validator's findings (yours stay in; the findings become its warning), with what you `vouched` for in a chat ask
/// counted as sourced.
fn custom(r: &Review, e: CustomEdit, vouched: &[String]) -> Result<Change> {
    custom_on(r, current(r), e, vouched)
}

fn custom_on(r: &Review, now: &Resume, e: CustomEdit, vouched: &[String]) -> Result<Change> {
    let need = |t: &str| {
        let t = t.trim();
        if t.is_empty() {
            Err(AppError::other("Write the text first"))
        } else {
            Ok(t.to_owned())
        }
    };
    let (op, before, section) = match e {
        CustomEdit::Bullet { entry, text } => {
            let section = entry_section(now, &entry)
                .or_else(|| entry_section(&r.base, &entry))
                .ok_or_else(|| AppError::missing("This entry isn't on the resume"))?;
            (
                Op::Add {
                    entry,
                    text: need(&text)?,
                },
                String::new(),
                section,
            )
        }
        CustomEdit::Skill { group, item } => {
            let section = group_section(now, &group)
                .or_else(|| group_section(&r.base, &group))
                .ok_or_else(|| AppError::missing("This skills line isn't on the resume"))?;
            (
                Op::SkillAdd {
                    group,
                    item: need(&item)?,
                },
                String::new(),
                section,
            )
        }
        CustomEdit::RemoveSkill { group, item } => {
            let section = group_section(now, &group)
                .or_else(|| group_section(&r.base, &group))
                .ok_or_else(|| AppError::missing("This skills line isn't on the resume"))?;
            let item = need(&item)?;
            (
                Op::SkillRemove {
                    group,
                    item: item.clone(),
                },
                item,
                section,
            )
        }
        CustomEdit::RenameSkill { group, from, to } => {
            let section = group_section(now, &group)
                .or_else(|| group_section(&r.base, &group))
                .ok_or_else(|| AppError::missing("This skills line isn't on the resume"))?;
            let (from, to) = (need(&from)?, need(&to)?);
            (
                Op::SkillRename {
                    group,
                    from: from.clone(),
                    to,
                },
                from,
                section,
            )
        }
        CustomEdit::MoveSkill { from, to, item } => {
            let section = group_section(now, &from)
                .or_else(|| group_section(&r.base, &from))
                .ok_or_else(|| AppError::missing("This skills line isn't on the resume"))?;
            group_section(now, &to)
                .or_else(|| group_section(&r.base, &to))
                .ok_or_else(|| AppError::missing("The target skills line isn't on the resume"))?;
            let item = need(&item)?;
            (
                Op::SkillMove {
                    from,
                    to,
                    item: item.clone(),
                },
                item,
                section,
            )
        }
        CustomEdit::Line { line, text } => {
            let (before, section) = line_of(&r.base, &line)
                .or_else(|| line_of(now, &line))
                .ok_or_else(|| AppError::missing("This line isn't on the resume"))?;
            (
                Op::Set {
                    line,
                    text: need(&text)?,
                },
                before,
                section,
            )
        }
        CustomEdit::Cut { bullet } => {
            let (before, section) = line_of(&r.base, &bullet)
                .or_else(|| line_of(now, &bullet))
                .ok_or_else(|| AppError::missing("This line isn't on the resume"))?;
            (Op::Cut { bullet }, before, section)
        }
        CustomEdit::Subtitle { entry, text } => {
            let section = entry_section(now, &entry)
                .or_else(|| entry_section(&r.base, &entry))
                .ok_or_else(|| AppError::missing("This entry isn't on the resume"))?;
            let before = now
                .sections
                .iter()
                .chain(&r.base.sections)
                .flat_map(|s| &s.entries)
                .find(|e| e.id == entry)
                .map(|e| e.subtitle.clone())
                .unwrap_or_default();
            (
                Op::Subtitle {
                    entry,
                    text: text.trim().to_owned(),
                },
                before,
                section,
            )
        }
        CustomEdit::Reorder { section, entries } => {
            let before = now
                .sections
                .iter()
                .chain(&r.base.sections)
                .find(|s| s.id == section)
                .map(|s| {
                    s.entries
                        .iter()
                        .map(|e| e.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .ok_or_else(|| AppError::missing("This section isn't on the resume"))?;
            (
                Op::Reorder {
                    section: section.clone(),
                    entries,
                },
                before,
                section,
            )
        }
        CustomEdit::Include { entry, bullets } => {
            let sec = r
                .bank
                .sections
                .iter()
                .find(|s| s.entries.iter().any(|e| e.id == entry))
                .ok_or_else(|| AppError::missing("This entry isn't in your experience bank"))?;
            (Op::Include { entry, bullets }, String::new(), sec.id.clone())
        }
        CustomEdit::SwapEntry {
            out,
            entry,
            bullets,
        } => {
            let out_name = now
                .sections
                .iter()
                .chain(&r.base.sections)
                .flat_map(|s| &s.entries)
                .find(|e| e.id == out)
                .map(|e| e.name.clone())
                .ok_or_else(|| AppError::missing("This entry isn't on the resume"))?;
            if entry_of(&r.bank, &entry).is_none() {
                return Err(AppError::missing("This entry isn't in your experience bank"));
            }
            (
                Op::SwapEntry {
                    out,
                    entry,
                    bullets,
                },
                out_name,
                "bank".to_owned(),
            )
        }
        CustomEdit::Exclude { entry } => {
            let section = entry_section(now, &entry)
                .or_else(|| entry_section(&r.base, &entry))
                .ok_or_else(|| AppError::missing("This entry isn't on the resume"))?;
            let out_name = now
                .sections
                .iter()
                .chain(&r.base.sections)
                .flat_map(|s| &s.entries)
                .find(|e| e.id == entry)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| entry.clone());
            (Op::Exclude { entry }, out_name, section)
        }
        CustomEdit::ExcludeGroup { group } => {
            let section = group_section(now, &group)
                .or_else(|| group_section(&r.base, &group))
                .ok_or_else(|| AppError::missing("This skills line isn't on the resume"))?;
            let label = now
                .sections
                .iter()
                .chain(&r.base.sections)
                .flat_map(|s| &s.groups)
                .find(|g| g.id == group)
                .map(|g| g.label.clone())
                .unwrap_or_else(|| group.clone());
            (Op::ExcludeGroup { group }, label, section)
        }
        CustomEdit::ExcludeSection { section } => {
            let title = now
                .sections
                .iter()
                .chain(&r.base.sections)
                .find(|s| s.id == section)
                .map(|s| view::sentence_case(&s.title))
                .ok_or_else(|| AppError::missing("This section isn't on the resume"))?;
            (
                Op::ExcludeSection {
                    section: section.clone(),
                },
                title,
                section,
            )
        }
        CustomEdit::Summary { text } => {
            let (before, section) = summary_of(&r.base);
            (Op::Summary { text: need(&text)? }, before, section)
        }
    };
    Ok(yours(r, op, before, section, new_key(), vouched))
}

/// Your own edit `c` with new text, keeping its key.
fn reworded(r: &Review, c: &Change, text: &str) -> Result<Change> {
    match &c.op {
        Op::Set { .. }
        | Op::Add { .. }
        | Op::Summary { .. }
        | Op::SkillAdd { .. }
        | Op::Subtitle { .. } => Ok(yours(
            r,
            op_with_text(&c.op, text),
            c.before.clone(),
            c.section.clone(),
            c.key.clone(),
            &[],
        )),
        _ => Err(AppError::other("This edit has no wording to change")),
    }
}

fn yours(
    r: &Review,
    op: Op,
    before: String,
    section: String,
    key: String,
    vouched: &[String],
) -> Change {
    let text = match &op {
        Op::Set { text, .. }
        | Op::Add { text, .. }
        | Op::Summary { text }
        | Op::Subtitle { text, .. } => text.as_str(),
        Op::SkillAdd { item, .. } => item.as_str(),
        Op::SkillRename { to, .. } => to.as_str(),
        _ => "",
    };
    let hits = new_terms(&r.req, text, &before);
    let flags = grounding(r, &op, &before, vouched);
    let mut c = Change::new(
        op,
        Origin::Yours,
        before,
        hits,
        "Your edit".to_owned(),
        1,
        section,
    );
    c.key = key;
    c.flags = flags;
    c
}

/// `op` with its text replaced (the line a line edit makes, a new bullet's, a skill's, a subtitle's, the summary's).
fn op_with_text(op: &Op, text: &str) -> Op {
    let text = text.to_owned();
    match op {
        Op::Rewrite { bullet, .. } | Op::UseVariant { bullet, .. } => Op::Set {
            line: bullet.clone(),
            text,
        },
        Op::Swap { line, .. } | Op::Set { line, .. } => Op::Set {
            line: line.clone(),
            text,
        },
        Op::NoteAdd { note, .. } => Op::Set {
            line: note.clone(),
            text,
        },
        Op::Add { entry, .. } => Op::Add {
            entry: entry.clone(),
            text,
        },
        Op::Subtitle { entry, .. } => Op::Subtitle {
            entry: entry.clone(),
            text,
        },
        Op::SkillAdd { group, .. } => Op::SkillAdd {
            group: group.clone(),
            item: text,
        },
        Op::Summary { .. } => Op::Summary { text },
        other => other.clone(),
    }
}

/// The grounding validator on a line you wrote or had rewritten: numbers against its entry's lines (the whole bank
/// for a summary), names against the bank and the skills your evidence backs. `vouched` is your word in a chat ask
/// (skills you confirmed, the instruction's text): its names count as known and its numbers as sourced.
fn grounding(r: &Review, op: &Op, before: &str, vouched: &[String]) -> Vec<String> {
    let g = Grounding::new(&r.bank, &r.suggestions, &r.req).confirmed(vouched);
    let check = |text: &str, lines: &[String], extra: &[&str]| {
        let sources: Vec<&str> = lines
            .iter()
            .chain(vouched)
            .map(String::as_str)
            .chain(extra.iter().copied())
            .collect();
        g.check(text, &sources)
    };
    match op {
        Op::SkillAdd { item, .. } => g.check_item(item),
        Op::Summary { text } => check(text, &[], &[g.bank_text()]),
        Op::Add { entry, text } => check(
            text,
            &entry_of(&r.bank, entry).map(entry_lines).unwrap_or_default(),
            &[],
        ),
        Op::Set { line, text } => check(
            text,
            &entry_holding(&r.bank, line).map(entry_lines).unwrap_or_default(),
            &[before],
        ),
        _ => vec![],
    }
}

/// Requirement terms `text` states that `before` didn't.
fn new_terms(req: &Requirements, text: &str, before: &str) -> Vec<String> {
    let (page, was) = (Page::of_text(text), Page::of_text(before));
    req.skills
        .iter()
        .filter(|k| {
            find_literal(&page, &k.term, &k.aliases).is_some()
                && find_literal(&was, &k.term, &k.aliases).is_none()
        })
        .map(|k| k.term.clone())
        .collect()
}

/// Every line of a bank entry: header, subtitle, notes, bullets with their variants and skills, facts with theirs.
fn entry_lines(e: &BankEntry) -> Vec<String> {
    let mut out = vec![
        format!("{}, {} · {}", e.name, e.place, e.dates),
        e.subtitle.clone(),
    ];
    out.extend(e.notes.iter().map(|n| format!("{}: {}", n.label, n.text)));
    for b in &e.bullets {
        out.push(b.text.clone());
        out.extend(b.variants.iter().cloned());
        out.extend(b.skills.iter().cloned());
    }
    out.extend(e.fact_lines().map(str::to_owned));
    out
}

fn entry_of<'a>(bank: &'a Bank, id: &str) -> Option<&'a BankEntry> {
    bank.sections
        .iter()
        .flat_map(|s| &s.entries)
        .find(|e| e.id == id)
}

/// The bank entry a line belongs to: a bullet's entry, or a note line's (`entry#n`).
fn entry_holding<'a>(bank: &'a Bank, line: &str) -> Option<&'a BankEntry> {
    if let Some((entry, n)) = line.rsplit_once('#')
        && n.parse::<usize>().is_ok()
    {
        return entry_of(bank, entry);
    }
    bank.sections
        .iter()
        .flat_map(|s| &s.entries)
        .find(|e| e.bullets.iter().any(|b| b.id == line))
}

fn entry_section(base: &Resume, entry: &str) -> Option<String> {
    base.sections
        .iter()
        .find(|s| s.entries.iter().any(|e| e.id == entry))
        .map(|s| s.id.clone())
}

pub fn group_section(base: &Resume, group: &str) -> Option<String> {
    base.sections
        .iter()
        .find(|s| s.groups.iter().any(|g| g.id == group))
        .map(|s| s.id.clone())
}

/// A bullet's or note line's (`entry#n`) text on the master, and its section.
fn line_of(base: &Resume, line: &str) -> Option<(String, String)> {
    for s in &base.sections {
        for e in &s.entries {
            if let Some(b) = e.bullets.iter().find(|b| b.id == line) {
                return Some((b.text.clone(), s.id.clone()));
            }
            for (i, n) in e.notes.iter().enumerate() {
                if line == format!("{}#{}", e.id, i + 1) {
                    return Some((n.text.clone(), s.id.clone()));
                }
            }
        }
    }
    None
}

/// The master's summary line (the summary section's first entry's first note, else bullet) and its section id;
/// `("", "summary")` when it has none, as `changes_of` names it.
fn summary_of(base: &Resume) -> (String, String) {
    let Some(s) = base
        .sections
        .iter()
        .find(|s| s.kind == Some(SectionKind::Summary))
    else {
        return (String::new(), "summary".to_owned());
    };
    let text = s
        .entries
        .first()
        .and_then(|e| {
            e.notes
                .first()
                .map(|n| n.text.clone())
                .or_else(|| e.bullets.first().map(|b| b.text.clone()))
        })
        .unwrap_or_default();
    (text, s.id.clone())
}

/// The skills line a new skill of `kind` goes on: the one a suggested addition of a same-kind skill used; else the
/// line already stating the most requirement skills of that kind (a tool goes beside Git, not beside Python); else
/// the last skills line, the catch-all (`Tools & Technologies`) more often than the first (`Programming Languages`).
fn best_line(
    r: &Review,
    last: &Last,
    kind: resume_core::requirements::SkillKind,
) -> Option<String> {
    let same_kind = last.changes.iter().find_map(|c| match &c.op {
        Op::SkillAdd { group, .. } if c.origin == Origin::Suggested => {
            let term = c.hits.first()?;
            r.req
                .skills
                .iter()
                .any(|k| &k.term == term && k.kind == kind)
                .then(|| group.clone())
        }
        _ => None,
    });
    let groups: Vec<_> = r.base.sections.iter().flat_map(|s| &s.groups).collect();
    let kin = |item: &str| {
        r.req.skills.iter().any(|k| {
            k.kind == kind
                && std::iter::once(&k.term)
                    .chain(&k.aliases)
                    .any(|t| t.eq_ignore_ascii_case(item.trim()))
        })
    };
    let holding = groups
        .iter()
        .map(|g| (g.items.iter().filter(|i| kin(i)).count(), g))
        .filter(|(n, _)| *n > 0)
        // `max_by_key` keeps the last of equals: ties go to the later, broader line.
        .max_by_key(|(n, _)| *n)
        .map(|(_, g)| g.id.clone());
    same_kind
        .or(holding)
        .or_else(|| groups.last().map(|g| g.id.clone()))
}

fn is_custom(last: &Last, key: &str) -> bool {
    last.draft.custom.iter().any(|c| c.key == key)
}

/// A fresh key for one of your own edits: 16 hex digits, like a suggestion's.
fn new_key() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..16].to_owned()
}

impl From<Decision> for resume_core::change::Decision {
    fn from(d: Decision) -> Self {
        match d {
            Decision::On => Self::On,
            Decision::Off => Self::Off,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use resume_core::change::{Change, Decision as CoreDecision, DraftEvent, Op, Origin, State};
    use resume_core::{Resume, migrate_v1, resolve};
    use resume_llm::instruct::{Edit, EditKind};

    use super::{displaced, merge_edits, place, targets_of, wants_fit};
    use crate::dto::{CustomEdit, Displaced};
    use crate::error::AppError;

    /// The synthetic jane-doe master, resolved.
    fn jane() -> Resume {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/banks/jane-doe.v1.json"
        );
        let v1: Resume = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let m = migrate_v1(&v1);
        resolve(&m.bank, &m.master).unwrap()
    }

    fn edit(kind: EditKind, id: &str, text: &str) -> Edit {
        Edit {
            kind,
            id: id.to_owned(),
            text: text.to_owned(),
            why: "why".to_owned(),
        }
    }

    fn change(key: &str, op: Op) -> Change {
        let mut c = Change::new(
            op,
            Origin::Yours,
            String::new(),
            vec![],
            String::new(),
            1,
            String::new(),
        );
        c.key = key.to_owned();
        c
    }

    fn set(key: &str, line: &str) -> Change {
        change(
            key,
            Op::Set {
                line: line.to_owned(),
                text: "x".to_owned(),
            },
        )
    }

    /// A change maker that numbers its keys and flags the bullet edit, as `custom` would.
    fn maker() -> impl FnMut(CustomEdit) -> super::Result<Change> {
        let mut n = 0;
        move |e| {
            n += 1;
            let mut c = change(
                &format!("k{n}"),
                Op::Summary {
                    text: String::new(),
                },
            );
            if matches!(e, CustomEdit::Bullet { .. }) {
                c.flags = vec!["“9” isn't in your resume".to_owned()];
            }
            Ok(c)
        }
    }

    #[test]
    fn place_maps_each_kind_and_lands_one_pending_batch() {
        let base = jane();
        let mut now = base.clone();
        now.sections[0].entries[0].bullets[0].text = "Shipped a Rust service".to_owned();
        let edits = vec![
            edit(
                EditKind::Line,
                "acme.1",
                " Built a Rust and Postgres service ",
            ),
            edit(EditKind::Summary, "", "Software engineer"),
            edit(EditKind::Bullet, "acme", "Wrote SQL"),
            edit(EditKind::Skill, "languages", "Go"),
        ];
        let p = place(&base, &now, None, &[], edits, maker());
        assert_eq!(p.skipped, vec![]);
        let edits: Vec<_> = p.proposals.iter().map(|p| p.edit.clone()).collect();
        assert_eq!(
            edits,
            [
                CustomEdit::Line {
                    line: "acme.1".into(),
                    text: "Built a Rust and Postgres service".into()
                },
                CustomEdit::Summary {
                    text: "Software engineer".into()
                },
                CustomEdit::Bullet {
                    entry: "acme".into(),
                    text: "Wrote SQL".into()
                },
                CustomEdit::Skill {
                    group: "languages".into(),
                    item: "Go".into()
                },
            ]
        );
        // `was` is the page as it reads now, not the master.
        assert_eq!(
            p.proposals[0].was.as_deref(),
            Some("Shipped a Rust service")
        );
        assert_eq!(p.proposals[1].was, None);
        assert_eq!(p.proposals[2].was, None);
        assert_eq!(p.proposals[2].flags.len(), 1);
        let Some(DraftEvent::Batch { events }) = p.step else {
            panic!("one batch expected, got {:?}", p.step);
        };
        assert_eq!(events.len(), 8);
        for (i, pair) in events.chunks(2).enumerate() {
            let key = format!("k{}", i + 1);
            assert!(matches!(&pair[0], DraftEvent::AddCustom { change } if change.key == key));
            assert!(matches!(
                &pair[1],
                DraftEvent::Decide { key: k, decision: Some(CoreDecision::Off) } if *k == key
            ));
            assert_eq!(p.proposals[i].key, key);
        }
    }

    #[test]
    fn place_skips_what_it_cant_place() {
        let base = jane();
        let before = base.sections[0].entries[0].bullets[1].text.clone();
        let scope = ["acme".to_owned(), "languages".to_owned()];
        let edits = vec![
            edit(EditKind::Line, "acme.9", "New words"),
            edit(EditKind::Line, "tidepool.1", "New words"),
            edit(EditKind::Line, "state-u#1", "New words"),
            edit(EditKind::Line, "acme.2", &before),
            edit(EditKind::Summary, "", "Software engineer"),
            edit(EditKind::Bullet, "tidepool", "Wrote SQL"),
            edit(EditKind::Skill, "languages", "rust"),
            edit(EditKind::Skill, "nowhere", "Go"),
            edit(EditKind::Line, "acme.3", "   "),
            edit(EditKind::Line, "acme.1", "First"),
            edit(EditKind::Line, "acme.1", "Second"),
        ];
        let p = place(&base, &base, None, &scope, edits, maker());
        let why: Vec<_> = p.skipped.iter().map(|s| s.why.as_str()).collect();
        assert_eq!(
            why,
            [
                "Couldn't place an edit for acme.9",
                "tidepool.1 is outside what you picked",
                "state-u#1 is outside what you picked",
                "acme.2 already reads that way",
                "The summary is outside what you picked",
                "tidepool is outside what you picked",
                "languages already lists rust",
                "Couldn't place an edit for nowhere",
                "Couldn't place an edit for acme.3",
                "Another edit already took this line",
            ]
        );
        assert_eq!(p.skipped[0].what, "New words");
        assert_eq!(p.proposals.len(), 1);
        assert!(matches!(&p.step, Some(DraftEvent::Batch { events }) if events.len() == 2));

        // A bullet id in scope allows that bullet only; nothing placed lands nothing.
        let p = place(
            &base,
            &base,
            None,
            &["acme.1".to_owned()],
            vec![edit(EditKind::Line, "acme.2", "New words")],
            maker(),
        );
        assert!(p.step.is_none() && p.proposals.is_empty());

        // A change the maker refuses is skipped with its message.
        let p = place(
            &base,
            &base,
            None,
            &[],
            vec![edit(EditKind::Skill, "languages", "Go")],
            |_| Err(AppError::missing("This skills line isn't on the master")),
        );
        assert_eq!(p.skipped[0].why, "This skills line isn't on the master");
        assert!(p.step.is_none());
    }

    #[test]
    fn place_supports_cut_remove_skill_and_bank_include() {
        let v1: Resume =
            serde_json::from_str(include_str!("../../../fixtures/banks/jane-doe.v1.json")).unwrap();
        let mut migrated = resume_core::migrate_v1(&v1);
        let cert_sec = resume_core::bank_ops::add_section(
            &mut migrated.bank,
            resume_core::bank::SectionKind::Certifications,
            "CERTIFICATIONS",
        )
        .unwrap();
        let cert_id = resume_core::bank_ops::add_entry_full(
            &mut migrated.bank,
            &cert_sec,
            resume_core::bank_ops::EntryDraft {
                name: "CompTIA Security+".into(),
                subtitle: "CompTIA".into(),
                dates: "Dec 2026".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let base = resolve(&migrated.bank, &migrated.master).unwrap();
        let edits = vec![
            edit(EditKind::Cut, "acme.2", ""),
            edit(EditKind::RemoveSkill, "languages", "rust"),
            edit(EditKind::Include, &cert_id, ""),
        ];
        let p = place(&base, &base, Some(&migrated.bank), &[], edits, maker());
        assert_eq!(p.skipped, vec![]);
        let placed_edits: Vec<_> = p.proposals.iter().map(|p| p.edit.clone()).collect();
        assert_eq!(
            placed_edits,
            [
                CustomEdit::Cut {
                    bullet: "acme.2".into()
                },
                CustomEdit::RemoveSkill {
                    group: "languages".into(),
                    item: "Rust".into()
                },
                CustomEdit::Include {
                    entry: cert_id,
                    bullets: vec![]
                },
            ]
        );
        assert!(p.proposals[0].was.is_some());
        assert_eq!(p.proposals[1].was.as_deref(), Some("Rust"));
    }

    #[test]
    fn place_supports_swap_entry_and_exclude() {
        let v1: Resume =
            serde_json::from_str(include_str!("../../../fixtures/banks/jane-doe.v1.json")).unwrap();
        let mut migrated = resume_core::migrate_v1(&v1);
        let chiron_id = resume_core::bank_ops::add_entry_full(
            &mut migrated.bank,
            "projects",
            resume_core::bank_ops::EntryDraft {
                name: "Chiron".into(),
                subtitle: "C#, .NET 10".into(),
                dates: "2026".into(),
                bullets: vec![
                    resume_core::bank_ops::BulletDraft {
                        text: "Built a C# aim trainer".into(),
                        skills: vec!["C#".into()],
                    },
                    resume_core::bank_ops::BulletDraft {
                        text: "Stored history in SQLite".into(),
                        skills: vec!["SQLite".into()],
                    },
                ],
                ..Default::default()
            },
        )
        .unwrap();
        let b1 = format!("{chiron_id}.1");
        let base = resolve(&migrated.bank, &migrated.master).unwrap();
        let edits = vec![
            edit(EditKind::SwapEntry, "tidepool", &format!("{chiron_id}:{b1}")),
            edit(EditKind::Exclude, "library", ""),
        ];
        let p = place(&base, &base, Some(&migrated.bank), &[], edits, maker());
        assert_eq!(p.skipped, vec![]);
        let placed_edits: Vec<_> = p.proposals.iter().map(|p| p.edit.clone()).collect();
        assert_eq!(
            placed_edits,
            [
                CustomEdit::SwapEntry {
                    out: "tidepool".into(),
                    entry: chiron_id,
                    bullets: vec![b1],
                },
                CustomEdit::Exclude {
                    entry: "library".into(),
                },
            ]
        );
        assert_eq!(p.proposals[0].was.as_deref(), Some("Tidepool"));
        assert_eq!(
            p.proposals[1].was.as_deref(),
            Some("Springfield Public Library")
        );
    }

    #[test]
    fn targets_and_place_reflect_swapped_in_entry_instead_of_base() {
        let v1: Resume =
            serde_json::from_str(include_str!("../../../fixtures/banks/jane-doe.v1.json")).unwrap();
        let mut migrated = resume_core::migrate_v1(&v1);
        let chiron_id = resume_core::bank_ops::add_entry_full(
            &mut migrated.bank,
            "projects",
            resume_core::bank_ops::EntryDraft {
                name: "Chiron".into(),
                subtitle: "C#, .NET 10".into(),
                dates: "2026".into(),
                bullets: vec![
                    resume_core::bank_ops::BulletDraft {
                        text: "Built a C# aim trainer".into(),
                        skills: vec!["C#".into()],
                    },
                    resume_core::bank_ops::BulletDraft {
                        text: "Stored history in SQLite".into(),
                        skills: vec!["SQLite".into()],
                    },
                ],
                ..Default::default()
            },
        )
        .unwrap();
        let b1 = format!("{chiron_id}.1");
        let b2 = format!("{chiron_id}.2");
        let base = resolve(&migrated.bank, &migrated.master).unwrap();
        let swap = Change::new(
            Op::SwapEntry {
                out: "tidepool".into(),
                entry: chiron_id.clone(),
                bullets: vec![],
            },
            Origin::Yours,
            "Tidepool".into(),
            vec![],
            String::new(),
            1,
            "bank".into(),
        );
        let now = resume_core::apply::apply(&migrated.bank, &migrated.master, &[&swap]).unwrap();

        // `targets_of` shows Chiron (currently on the page), not the swapped-out Tidepool.
        let targets = targets_of(&now);
        assert!(
            targets.entries.iter().any(|t| t.id == chiron_id && t.label == "Chiron · C#, .NET 10"),
            "entries: {:?}",
            targets.entries
        );
        assert!(
            targets.entries.iter().all(|t| t.id != "tidepool"),
            "swapped-out entry must not appear in targets: {:?}",
            targets.entries
        );

        // `place` scoped to the swapped-in entry accepts line, cut, and bullet edits on it, and skips the swapped-out entry.
        let p = place(
            &base,
            &now,
            Some(&migrated.bank),
            std::slice::from_ref(&chiron_id),
            vec![
                edit(EditKind::Line, &b1, "Built a C#/.NET 10 aim trainer"),
                edit(EditKind::Cut, &b2, ""),
                edit(EditKind::Bullet, &chiron_id, "Added replay playback"),
                edit(EditKind::Line, "tidepool.1", "Stale edit"),
            ],
            maker(),
        );
        assert_eq!(p.proposals.len(), 3, "skipped: {:?}", p.skipped);
        assert_eq!(p.proposals[0].was.as_deref(), Some("Built a C# aim trainer"));
        assert_eq!(
            p.proposals[1].edit,
            CustomEdit::Cut { bullet: b2 }
        );
        assert_eq!(
            p.proposals[2].edit,
            CustomEdit::Bullet {
                entry: chiron_id.clone(),
                text: "Added replay playback".into()
            }
        );
        assert_eq!(p.skipped.len(), 1);
        assert_eq!(p.skipped[0].why, "Couldn't place an edit for tidepool.1");

        // Swapping or excluding the swapped-in entry itself is also placeable.
        let p = place(
            &base,
            &now,
            Some(&migrated.bank),
            std::slice::from_ref(&chiron_id),
            vec![edit(EditKind::SwapEntry, &chiron_id, "tidepool")],
            maker(),
        );
        assert_eq!(p.skipped, vec![]);
        assert_eq!(p.proposals[0].was.as_deref(), Some("Chiron"));
        assert_eq!(
            p.proposals[0].edit,
            CustomEdit::SwapEntry {
                out: chiron_id,
                entry: "tidepool".into(),
                bullets: vec![],
            }
        );
    }

    #[test]
    fn place_supports_note_lines_subtitles_reordering_skill_moves_and_exclusions() {
        let base = jane();
        let edits = vec![
            edit(EditKind::Line, "state-u#1", "Operating Systems, Databases"),
            edit(EditKind::Subtitle, "tidepool", "Rust, SQLite"),
            edit(EditKind::RenameSkill, "languages", "Rust => Rust (async)"),
            edit(EditKind::MoveSkill, "tools", "languages: SQL"),
            edit(EditKind::ExcludeSkillLine, "tools", ""),
            edit(EditKind::ExcludeSection, "education", ""),
        ];
        let p = place(&base, &base, None, &[], edits, maker());
        // `tools` may not contain `SQL` in jane-doe; check the rest placed cleanly.
        let placed_edits: Vec<_> = p.proposals.iter().map(|p| p.edit.clone()).collect();
        assert!(placed_edits.contains(&CustomEdit::Line {
            line: "state-u#1".into(),
            text: "Operating Systems, Databases".into(),
        }));
        assert!(placed_edits.contains(&CustomEdit::Subtitle {
            entry: "tidepool".into(),
            text: "Rust, SQLite".into(),
        }));
        assert!(placed_edits.contains(&CustomEdit::RenameSkill {
            group: "languages".into(),
            from: "Rust".into(),
            to: "Rust (async)".into(),
        }));
        assert!(placed_edits.contains(&CustomEdit::ExcludeGroup {
            group: "tools".into(),
        }));
        assert!(placed_edits.contains(&CustomEdit::ExcludeSection {
            section: "education".into(),
        }));

        // Cutting a note line is also placeable.
        let cut_note = place(
            &base,
            &base,
            None,
            &["state-u".to_owned()],
            vec![edit(EditKind::Cut, "state-u#1", "")],
            maker(),
        );
        assert_eq!(cut_note.skipped, vec![]);
        assert_eq!(
            cut_note.proposals[0].edit,
            CustomEdit::Cut {
                bullet: "state-u#1".into()
            }
        );

        // `wants_fit` and `merge_edits` helpers.
        assert!(wants_fit("tighten bullets to fit on one page"));
        assert!(!wants_fit("mention PostgreSQL in Vaultair"));
        let merged = merge_edits(
            vec![
                edit(EditKind::Line, "acme.1", "First version"),
                edit(EditKind::Line, "acme.2", "Keep me"),
            ],
            vec![
                edit(EditKind::Line, "acme.1", "Tighter version"),
                edit(EditKind::Cut, "acme.3", ""),
            ],
        );
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].text, "Tighter version");
        assert_eq!(merged[1].text, "Keep me");
        assert_eq!(merged[2].id, "acme.3");
    }

    #[test]
    fn accept_displaces_only_changes_on_the_page_holding_the_same_line() {
        let changes = vec![
            set("mine", "acme.1"),
            change(
                "rewrite",
                Op::Rewrite {
                    bullet: "acme.1".into(),
                    text: "x".into(),
                },
            ),
            change(
                "cut",
                Op::Cut {
                    bullet: "acme.1".into(),
                },
            ),
            set("off", "acme.1"),
            set("other", "acme.2"),
            change("sum-a", Op::Summary { text: "a".into() }),
            change("sum-b", Op::Summary { text: "b".into() }),
            change(
                "skill",
                Op::SkillAdd {
                    group: "languages".into(),
                    item: "Go".into(),
                },
            ),
        ];
        let states: BTreeMap<String, State> = [
            ("mine", State::Off),
            ("rewrite", State::In),
            ("cut", State::Forced { warning: None }),
            ("off", State::Off),
            ("other", State::In),
            ("sum-a", State::Off),
            ("sum-b", State::In),
            ("skill", State::In),
        ]
        .into_iter()
        .map(|(k, s)| (k.to_owned(), s))
        .collect();
        let d = |key: &str, by: &str| Displaced {
            key: key.into(),
            by: by.into(),
        };
        assert_eq!(
            displaced(
                &changes,
                &states,
                &["mine".into(), "sum-a".into(), "skill".into()]
            )
            .unwrap(),
            [d("rewrite", "mine"), d("cut", "mine"), d("sum-b", "sum-a")]
        );
        // Accepted together, two changes on one line don't displace each other.
        assert_eq!(
            displaced(&changes, &states, &["mine".into(), "rewrite".into()]).unwrap(),
            [d("cut", "mine")]
        );
        assert!(displaced(&changes, &states, &["gone".into()]).is_err());
    }

    #[tokio::test]
    async fn synced_job_reuses_requirements_and_analysis_across_different_models_offline() {
        use std::sync::Arc;

        use resume_core::change::Mode as CoreMode;
        use resume_core::suggestions::Suggestions;
        use resume_core::{Posting, Requirements, migrate_v1};
        use resume_llm::suggest::SuggestInput;
        use resume_pipeline::{extract_key, suggest_key};
        use resume_store::{NewAnalysis, Store};

        use super::start_review;
        use crate::jobs;
        use crate::state::App;

        // Device A: extract with `sonnet`, suggest with `sonnet`, upload logo, export GitHub snapshot.
        let device_a = Store::open_in_memory().unwrap();
        let v1: Resume = serde_json::from_str(include_str!(
            "../../../fixtures/banks/jane-doe.v1.json"
        ))
        .unwrap();
        let migrated = migrate_v1(&v1);
        let bank_rev = device_a.put_bank(&migrated.bank).unwrap();
        let master_rev = device_a.put_master(&migrated.master).unwrap();

        let posting = Posting::pasted("Junior SWE at Northwind. Rust, Postgres, Git.".into());
        let posting_id = device_a.put_posting(&posting).unwrap();
        let req: Requirements = serde_json::from_str(include_str!(
            "../../../fixtures/requirements/sonnet/northwind-jr-swe.json"
        ))
        .unwrap();
        let sug: Suggestions = serde_json::from_str(include_str!(
            "../../../fixtures/suggestions/jane-doe/northwind-jr-swe.json"
        ))
        .unwrap();
        let ext_key = extract_key(&posting);
        device_a
            .put_requirements(&posting_id, &ext_key, "sonnet", &req, 6_000)
            .unwrap();
        let resume = resolve(&migrated.bank, &migrated.master).unwrap();
        let candidates =
            resume_pipeline::candidates(&migrated.bank, &migrated.master, &req, CoreMode::BankAware);
        let sug_key = suggest_key(
            &SuggestInput {
                posting: &posting,
                requirements: &req,
                resume: &resume,
                bank: &migrated.bank,
                candidates: &candidates,
            },
            CoreMode::BankAware,
        );
        let analysis = device_a
            .put_analysis(&NewAnalysis {
                posting_id: &posting_id,
                bank_rev: &bank_rev,
                master_id: &migrated.master.id,
                master_rev: &master_rev,
                mode: CoreMode::BankAware,
                key: &sug_key,
                model: "sonnet",
                agent: "claude",
                suggestions: &sug,
                latency_ms: 12_000,
            })
            .unwrap();
        device_a
            .put_logo("northwind_traders", b"<svg/>", "image/svg+xml")
            .unwrap();

        let snap = resume_sync::export(&device_a).unwrap();

        // Device B: restore into a fresh store and configure a completely different model + bogus agent binary path
        // so ANY attempt to call an LLM would immediately fail.
        let device_b = Store::open_in_memory().unwrap();
        resume_sync::import(&device_b, &snap, resume_sync::ImportMode::Replace).unwrap();
        let app = Arc::new(App::new(device_b, Box::new(|_| {})).unwrap());
        let mut settings = app.settings();
        settings.agents.claude.path = Some("/nonexistent/claude-must-not-run".into());
        settings.agents.claude.models.read = "different-read-model".into();
        settings.agents.claude.models.tailor = "different-tailor-model".into();
        app.put_settings(&settings).unwrap();

        // Opening the synced job and starting its review must succeed offline with zero LLM calls!
        let opened = jobs::open_job(&app, &posting_id).await.unwrap();
        assert_eq!(opened.head.company, req.company);

        let review_view = start_review(&app, &posting_id, None, false).await.unwrap();
        assert_eq!(review_view.id, analysis.id);
        assert_eq!(review_view.model, "sonnet");

        // Logo also arrived cleanly without network calls.
        let synced_logos = crate::logo::logos(&app).unwrap();
        assert!(synced_logos.iter().any(|l| l.key == "northwind_traders"));

        // Even when a synced analysis has a mismatched `suggest_key` (e.g. restored from an older backup before
        // `requirements` synced, or across a prompt tweak), `analysis_for_revs` still reuses it offline as long as
        // the posting, bank revision, master revision, and mode match.
        let device_c = Store::open_in_memory().unwrap();
        resume_sync::import(&device_c, &snap, resume_sync::ImportMode::Replace).unwrap();
        device_c
            .conn()
            .execute(
                "UPDATE analyses SET key = 'older-suggest-key' WHERE id = ?1",
                [&analysis.id],
            )
            .unwrap();
        let app_c = Arc::new(App::new(device_c, Box::new(|_| {})).unwrap());
        let mut s_c = app_c.settings();
        s_c.agents.claude.path = Some("/nonexistent/claude-must-not-run".into());
        app_c.put_settings(&s_c).unwrap();
        let rev_c = start_review(&app_c, &posting_id, None, false).await.unwrap();
        assert_eq!(rev_c.id, analysis.id);
    }
}
