//! End-to-end S1 verification for `resume-sync`:
//! - Lossless, byte-identical round-trip (`export -> fresh Store -> import -> export`) across every synced table
//! - Allowlist & secret stripping (`apifyToken`, `exportDir`, agent paths, local file paths, local caches)
//! - Local-field & local-table preservation on import (`Upsert` and `Replace`)
//! - Direct human edits to `bank.json` and `masters/*.json` (valid edits ingest; invalid edits fail atomically)
//! - Local `sync_state` and `sync_tree` persistence without altering `PRAGMA user_version`

use std::collections::BTreeMap;

use resume_core::change::{Decision, DraftEvent, Mode};
use resume_core::feed::{FeedJob, Origin as FeedOrigin};
use resume_core::salary::{Period, Salary};
use resume_core::story::{Story, StoryKind, StorySource, StoryTheme};
use resume_core::suggestions::Suggestions;
use resume_core::{Bank, Master, Posting, Requirements, Resume, migrate_v1, resolve};
use resume_store::{
    AppStatus, Application, DigAnswers, FeedState, LiveKind, LiveTurnRow, LogoFound, LogoSource,
    NewAnalysis, NewFeedJob, Notified, PracticeRow, Prep, Rev, Round, RoundState, Spoken, Store,
    UsageRow,
};
use resume_sync::{
    FORMAT_VERSION, ImportMode, SyncError, SyncState, TreeEntry, content_hash, export, import,
    load_sync_state, load_sync_tree, mark_dirty, replace_sync_tree, save_sync_state,
    to_canonical_json,
};
use serde_json::{Value, json};

const V1: &str = include_str!("../../../fixtures/banks/jane-doe.v1.json");
const REQUIREMENTS: &str =
    include_str!("../../../fixtures/requirements/sonnet/northwind-jr-swe.json");
const SUGGESTIONS: &str =
    include_str!("../../../fixtures/suggestions/jane-doe/northwind-jr-swe.json");

fn jane() -> (Bank, Master) {
    let v1: Resume = serde_json::from_str(V1).unwrap();
    let m = migrate_v1(&v1);
    (m.bank, m.master)
}

fn requirements() -> Requirements {
    serde_json::from_str(REQUIREMENTS).unwrap()
}

fn suggestions() -> Suggestions {
    serde_json::from_str(SUGGESTIONS).unwrap()
}

/// Builds a richly populated `Store` containing both synced tables (including historical revisions referenced by an
/// analysis) and local-only tables/fields that must never be exported.
fn populated_store() -> Store {
    let store = Store::open_in_memory().unwrap();
    let (mut bank, mut master) = jane();

    // Save v1 of bank and master, then create an analysis pointing at v1, then evolve bank & master to v2 so
    // `revisions/bank/<hash>.json` and `revisions/masters/<id>/<hash>.json` are exercised.
    let bank_v1 = store.put_bank(&bank).unwrap();
    let master_v1 = store.put_master(&master).unwrap();

    let posting_id = store
        .put_posting(&Posting::pasted(
            "Backend Engineer at Northwind. Rust, Postgres, distributed systems.".to_owned(),
        ))
        .unwrap();
    store
        .set_posting_salary(
            &posting_id,
            Some(&Salary {
                min_cents: Some(15_000_000),
                max_cents: Some(19_000_000),
                currency: "USD".to_owned(),
                period: Period::Year,
            }),
        )
        .unwrap();
    store
        .set_posting_url(&posting_id, Some("https://northwind.example/jobs/42"))
        .unwrap();

    // A second posting with salary explicitly removed (`Some(None)` -> `kind: "removed"`).
    let mut contoso_posting = Posting::pasted("Systems Engineer at Contoso.".to_owned());
    contoso_posting.company = Some("Contoso".to_owned());
    let posting_removed_salary = store.put_posting(&contoso_posting).unwrap();
    store
        .set_posting_salary(&posting_removed_salary, None)
        .unwrap();

    // Extracted requirements on the synced Northwind posting (must sync inside `postings/<id>.json`).
    store
        .put_requirements(&posting_id, "k-extract-nw", "sonnet", &requirements(), 6_100)
        .unwrap();

    let sug = suggestions();
    let analysis = store
        .put_analysis(&NewAnalysis {
            posting_id: &posting_id,
            bank_rev: &bank_v1,
            master_id: &master.id,
            master_rev: &master_v1,
            mode: Mode::BankAware,
            key: "k-northwind",
            model: "sonnet",
            agent: "claude",
            suggestions: &sug,
            latency_ms: 14_200,
        })
        .unwrap();
    store.set_projected(&analysis.id, 84.5).unwrap();
    store
        .push_draft_event(
            &analysis.id,
            &DraftEvent::Decide {
                key: "k1".into(),
                decision: Some(Decision::Off),
            },
        )
        .unwrap();
    store
        .put_cover(
            &analysis.id,
            "Dear Northwind team,",
            &["First paragraph.".to_owned(), "Second paragraph.".to_owned()],
            "Best, Jane",
        )
        .unwrap();

    // Evolve bank and master to v2 so v1 becomes a historical revision.
    bank.name = "Jane Q. Doe (Updated)".to_owned();
    let _bank_v2 = store.put_bank(&bank).unwrap();
    master.title = "Backend & Systems Engineering".to_owned();
    let _master_v2 = store.put_master(&master).unwrap();

    // Application with local paths (must NOT sync), sent resume, status history, round, debrief, live run, practice.
    let app_id = "app-northwind".to_owned();
    store
        .put_application(&Application {
            id: app_id.clone(),
            posting_id: Some(posting_id.clone()),
            analysis_id: Some(analysis.id.clone()),
            date: "2026-12-01".into(),
            company: "Northwind".into(),
            role: "Backend Engineer".into(),
            url: Some("https://northwind.example/jobs/42".into()),
            status: AppStatus::Saved,
            now: Some(61.0),
            projected: Some(84.5),
            on_file: Some(84.0),
            resume_path: Some("/Users/jane/Documents/Resumes/northwind.pdf".into()),
            cover_path: Some("/Users/jane/Documents/Resumes/northwind_cover.pdf".into()),
            notes: "Referred by Alex.".into(),
            updated_at: String::new(),
        })
        .unwrap();
    store
        .set_application_status(&[app_id.as_str()], AppStatus::Applied)
        .unwrap();
    let sent_resume = resolve(&bank, &master).unwrap();
    store
        .put_sent(
            &app_id,
            &serde_json::to_string(&sent_resume).unwrap(),
            "classic-serif",
        )
        .unwrap();

    let round = store
        .put_round(&Round {
            id: "round-tech-1".into(),
            application_id: app_id.clone(),
            kind: "technical".into(),
            starts_at: Some("2026-12-10T18:00:00Z".into()),
            minutes: Some(60),
            with: "Sam".into(),
            place: "Zoom".into(),
            notes: "System design + Rust.".into(),
            state: RoundState::Upcoming,
            debriefed_at: None,
            updated_at: String::new(),
        })
        .unwrap();
    let debrief = store
        .put_debrief(
            &round.id,
            &json!({ "asked": ["Distributed queues"], "stuck_on": ["CRDTs"], "notes": "Good chat." }).to_string(),
        )
        .unwrap();
    store
        .put_debrief_read(
            &round.id,
            &debrief.at,
            &json!({ "model": "sonnet", "digs": [], "notes": ["Review CRDTs"] }).to_string(),
        )
        .unwrap();
    store
        .put_prep(&Prep {
            key: "prep-key-tech-1".into(),
            round_id: round.id.clone(),
            json: json!({
                "focus": "Rust concurrency and Postgres indexing.",
                "questions": [{ "id": "q1", "group": "resume", "text": "Walk through your Rust service.", "why": "Core role skill", "lines": ["acme.1"], "story": null }],
                "gaps": [],
                "ask_them": ["How do you handle migrations?"]
            })
            .to_string(),
            model: "sonnet".into(),
            at: String::new(),
        })
        .unwrap();

    let live = store.add_live_run(&round.id, 3).unwrap();
    store
        .add_live_turn(
            &live.id,
            &LiveTurnRow {
                seq: 0,
                question: "q1".into(),
                kind: LiveKind::Ask,
                asked: "Tell me about a production incident.".into(),
                picked: None,
                answer: Some("We fixed a queue stall in 20 minutes.".into()),
                skipped: false,
                spoken: Some(Spoken {
                    ms: 12_500,
                    words: 28,
                }),
                at: "2026-12-10T18:05:00Z".into(),
            },
        )
        .unwrap();
    store.end_live_run(&live.id, Some(45_000)).unwrap();

    store
        .add_practice(&PracticeRow {
            id: "prac-round-1".into(),
            round_id: Some(round.id.clone()),
            story_id: Some("story-1".into()),
            live_id: Some(live.id.clone()),
            question: "q1".into(),
            asked: "Tell me about a production incident.".into(),
            answer: "We fixed a queue stall in 20 minutes.".into(),
            feedback: json!({ "note": "Clear result." }).to_string(),
            spoken: Some(Spoken {
                ms: 12_500,
                words: 28,
            }),
            at: "2026-12-10T18:10:00Z".into(),
        })
        .unwrap();

    // Standalone story telling (`round_id: None`).
    store
        .add_practice(&PracticeRow {
            id: "prac-story-1".into(),
            round_id: None,
            story_id: Some("story-1".into()),
            live_id: None,
            question: "story-1".into(),
            asked: "Tell a story about impact.".into(),
            answer: "Caught 14 regressions before release.".into(),
            feedback: json!({ "note": "Strong metric." }).to_string(),
            spoken: None,
            at: "2026-12-09T12:00:00Z".into(),
        })
        .unwrap();

    // Story + Dig answers.
    let dig = store
        .add_dig_answers(&DigAnswers {
            id: "dig-1".into(),
            entry: "acme".into(),
            json: json!({ "answers": [{ "q": "d1", "a": "14 regressions" }] }).to_string(),
            at: "2026-12-08T10:00:00Z".into(),
        })
        .unwrap();
    store
        .put_story(&Story {
            id: "story-1".into(),
            title: "Catching regressions in CI".into(),
            entry: Some("acme".into()),
            bullets: vec![],
            facts: vec![],
            situation: "Orders API had frequent regressions.".into(),
            task: "Add automated coverage.".into(),
            action: "Built GitHub Actions integration tests.".into(),
            result: "Caught 14 regressions before release.".into(),
            skills: vec!["GitHub Actions".into()],
            themes: vec![StoryTheme::Impact],
            source: StorySource {
                kind: StoryKind::Dig,
                at: "2026-12-08T10:05:00Z".into(),
                from: Some(dig.id),
            },
            updated_at: "2026-12-08T10:05:00Z".into(),
        })
        .unwrap();

    // Settings: mix of portable preferences + secrets/machine-local paths.
    store
        .put_setting(
            "settings",
            &json!({
                "theme": "dark",
                "backdrop": "none",
                "suggestionsFrom": "bank_aware",
                "routes": { "reading": "claude", "tailoring": "claude", "writing": "claude", "coaching": "claude" },
                "agents": {
                    "claude": {
                        "enabled": true,
                        "path": "/opt/homebrew/bin/claude",
                        "models": { "reading": "sonnet", "tailoring": "sonnet", "writing": "sonnet", "coaching": "sonnet" }
                    }
                },
                "exportDir": "/Users/jane/Documents/Resumes",
                "onboarded": true,
                "checkUpdates": true,
                "notifications": { "enabled": true }
            }),
        )
        .unwrap();
    store
        .put_setting(
            "feed",
            &json!({
                "enabled": true,
                "threshold": 45.0,
                "watchlist": ["https://boards.greenhouse.io/northwind"],
                "apifyToken": "apify_secret_do_not_leak",
                "background": true
            }),
        )
        .unwrap();
    store.put_setting("whats_new_seen", &"0.13.2").unwrap();
    store
        .put_setting("feed_state", &json!({ "foundAt": "2026-12-14T00:00:00Z" }))
        .unwrap();

    // Local-only data that must NOT be exported: unopened feed job + posting, logo, place, usage, notified.
    let feed_posting_id = store
        .put_posting(&Posting::pasted("Unopened feed job at Fabrikam.".to_owned()))
        .unwrap();
    store
        .add_feed_jobs(&[NewFeedJob {
            job: FeedJob {
                slug: "fabrikam-1".into(),
                origin: FeedOrigin::Freehire,
                title: "Engineer".into(),
                company: "Fabrikam".into(),
                company_slug: Some("fabrikam".into()),
                location: Some("Remote".into()),
                url: "https://fabrikam.example/1".into(),
                source: "greenhouse".into(),
                external_id: None,
                skills: vec![],
                posted_at: None,
                found_at: "2026-12-14T00:00:00Z".into(),
                seniority: None,
                employment_type: None,
                work_mode: None,
                years_min: None,
                salary: None,
                description: None,
            },
            state: FeedState::Checked,
            overlap: 0.6,
            reason: None,
        }])
        .unwrap();
    store
        .set_feed_posting("fabrikam-1", &feed_posting_id)
        .unwrap();
    // Synced logos: `northwind` (yours), `contoso` (fetched and referenced by a synced posting), plus a `removed`
    // tombstone (`badco`). Unreferenced feed-only fetched logo (`fabrikam`) must NOT be exported.
    store
        .put_logo("northwind", b"PNG-BYTES", "image/png")
        .unwrap();
    store
        .put_fetched_logo("contoso", b"<svg/>", "image/svg+xml", LogoSource::Site)
        .unwrap();
    store
        .put_fetched_logo(
            "fabrikam",
            b"FEED-ONLY-LOGO",
            "image/png",
            LogoSource::Freehire,
        )
        .unwrap();
    store
        .put_logo_lookup("badco", LogoFound::Removed)
        .unwrap();
    store
        .put_place_lookup("Seattle, WA", Some(r#"{"name":"Seattle"}"#))
        .unwrap();
    store.mark_notified(&round.id, Notified::Day).unwrap();
    store
        .record_usage(&UsageRow {
            at: String::new(),
            day: "2026-12-14".into(),
            feature: "extract".into(),
            agent: "claude".into(),
            model: "sonnet".into(),
            input_tokens: 100,
            output_tokens: 50,
            cache_write_tokens: 0,
            cache_read_tokens: 0,
            cost_usd: Some(0.01),
            latency_ms: Some(1200),
        })
        .unwrap();

    store
}

#[test]
fn lossless_byte_identical_roundtrip_and_allowlist_filtering() {
    let source = populated_store();
    let snap1 = export(&source).unwrap();

    // Expected top-level files and folders exist.
    assert!(snap1.contains_key("README.md"));
    assert!(snap1.contains_key("gliide.json"));
    assert!(snap1.contains_key("bank.json"));
    assert!(snap1.contains_key("settings.json"));
    assert!(snap1.keys().any(|k| k.starts_with("masters/")));
    assert!(snap1.keys().any(|k| k.starts_with("stories/")));
    assert!(snap1.keys().any(|k| k.starts_with("applications/")));
    assert!(snap1.keys().any(|k| k.starts_with("postings/")));
    assert!(snap1.keys().any(|k| k.starts_with("analyses/")));
    assert!(snap1.contains_key("logos/index.json"));
    assert!(snap1.contains_key("logos/northwind.png"));
    assert!(snap1.contains_key("logos/contoso.svg"));
    assert!(!snap1.contains_key("logos/fabrikam.png"));
    assert!(snap1.keys().any(|k| k.starts_with("practice/")));
    assert!(snap1.keys().any(|k| k.starts_with("digs/")));
    assert!(snap1.keys().any(|k| k.starts_with("revisions/bank/")));
    assert!(snap1.keys().any(|k| k.starts_with("revisions/masters/")));

    // Secret & local-only stripping checks.
    let all_text: String = snap1
        .values()
        .map(|b| String::from_utf8_lossy(b))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!all_text.contains("apify_secret_do_not_leak"));
    assert!(!all_text.contains("/Users/jane/Documents/Resumes"));
    assert!(!all_text.contains("/opt/homebrew/bin/claude"));
    assert!(!all_text.contains("whats_new_seen"));
    assert!(!all_text.contains("feed_state"));
    assert!(!all_text.contains("Unopened feed job at Fabrikam."));
    assert!(!all_text.contains("FEED-ONLY-LOGO"));
    assert!(!all_text.contains("Seattle, WA"));

    // Restore into a completely fresh Store and re-export: must be byte-for-byte identical.
    let restored = Store::open_in_memory().unwrap();
    let report = import(&restored, &snap1, ImportMode::Replace).unwrap();
    assert!(report.has_bank);
    assert_eq!(report.masters, 1);
    assert_eq!(report.stories, 1);
    assert_eq!(report.applications, 1);
    assert_eq!(report.rounds, 1);
    assert_eq!(report.debriefs, 1);
    assert_eq!(report.preps, 1);
    assert_eq!(report.postings, 2);
    assert_eq!(report.requirements, 1);
    assert_eq!(report.analyses, 1);
    assert_eq!(report.practice, 2);
    assert_eq!(report.dig_answers, 1);
    assert_eq!(report.historical_revisions, 2);
    assert_eq!(report.logos, 2);

    // Verify logos, removed tombstone, requirements, and preps restored cleanly.
    let nw_logo = restored.logo("northwind").unwrap().unwrap();
    assert_eq!(nw_logo.bytes, b"PNG-BYTES");
    assert_eq!(nw_logo.source, LogoSource::Yours);
    let contoso_logo = restored.logo("contoso").unwrap().unwrap();
    assert_eq!(contoso_logo.bytes, b"<svg/>");
    assert_eq!(contoso_logo.source, LogoSource::Site);
    assert_eq!(
        restored.logo_lookup("contoso").unwrap().unwrap().found,
        LogoFound::Site
    );
    assert_eq!(
        restored.logo_lookup("badco").unwrap().unwrap().found,
        LogoFound::Removed
    );
    assert!(restored.logo("fabrikam").unwrap().is_none());
    assert!(
        restored
            .requirements("k-extract-nw", "sonnet")
            .unwrap()
            .is_some()
    );
    assert!(restored.prep("prep-key-tech-1").unwrap().is_some());

    let snap2 = export(&restored).unwrap();
    assert_eq!(
        snap1.keys().collect::<Vec<_>>(),
        snap2.keys().collect::<Vec<_>>(),
        "file sets match"
    );
    for (path, bytes1) in &snap1 {
        let bytes2 = &snap2[path];
        assert_eq!(
            String::from_utf8_lossy(bytes1),
            String::from_utf8_lossy(bytes2),
            "mismatch on {path}"
        );
    }

    // Verify `Some(None)` salary removal round-tripped distinctly from SQL `NULL`.
    let postings = restored.postings().unwrap();
    let contoso = postings
        .iter()
        .find(|p| p.posting.text.contains("Contoso"))
        .unwrap();
    assert_eq!(contoso.your_salary, Some(None));
}

#[test]
fn import_preserves_machine_local_settings_paths_and_tables() {
    let source = populated_store();
    let snap = export(&source).unwrap();

    // Target machine already has its own Windows paths, Apify token, local exported resume path, and company logo.
    let target = Store::open_in_memory().unwrap();
    target
        .put_setting(
            "settings",
            &json!({
                "theme": "light",
                "exportDir": "C:\\Users\\jane\\Documents\\Resumes",
                "onboarded": true,
                "agents": {
                    "claude": {
                        "enabled": true,
                        "path": "C:\\Users\\jane\\.local\\bin\\claude.exe",
                        "models": { "reading": "haiku" }
                    }
                }
            }),
        )
        .unwrap();
    target
        .put_setting(
            "feed",
            &json!({
                "enabled": false,
                "apifyToken": "target_machine_token",
                "background": false
            }),
        )
        .unwrap();
    target
        .put_application(&Application {
            id: "app-northwind".into(),
            posting_id: None,
            analysis_id: None,
            date: "2026-12-01".into(),
            company: "Northwind".into(),
            role: "Backend Engineer".into(),
            url: None,
            status: AppStatus::Saved,
            now: None,
            projected: None,
            on_file: None,
            resume_path: Some("C:\\Users\\jane\\Documents\\Resumes\\northwind.pdf".into()),
            cover_path: None,
            notes: String::new(),
            updated_at: String::new(),
        })
        .unwrap();
    target
        .put_fetched_logo(
            "localfeed",
            b"LOCAL-FEED-LOGO",
            "image/png",
            LogoSource::Freehire,
        )
        .unwrap();

    import(&target, &snap, ImportMode::Replace).unwrap();

    // Portable fields updated from snapshot, local fields preserved untouched.
    let s: Value = target.setting("settings").unwrap().unwrap();
    assert_eq!(s["theme"], "dark");
    assert_eq!(s["exportDir"], "C:\\Users\\jane\\Documents\\Resumes");
    assert_eq!(s["onboarded"], true);
    assert_eq!(s["agents"]["claude"]["path"], "C:\\Users\\jane\\.local\\bin\\claude.exe");
    assert_eq!(s["agents"]["claude"]["models"]["reading"], "sonnet");

    let f: Value = target.setting("feed").unwrap().unwrap();
    assert_eq!(f["enabled"], true);
    assert_eq!(f["threshold"], 45.0);
    assert_eq!(f["apifyToken"], "target_machine_token");
    assert_eq!(f["background"], false);

    // Local application PDF path survived Replace; unreferenced local feed logo survived while synced logos arrived.
    let app = target.application("app-northwind").unwrap().unwrap();
    assert_eq!(
        app.resume_path.as_deref(),
        Some("C:\\Users\\jane\\Documents\\Resumes\\northwind.pdf")
    );
    assert_eq!(app.status, AppStatus::Applied);
    assert!(target.logo("localfeed").unwrap().is_some());
    assert_eq!(target.logo("northwind").unwrap().unwrap().bytes, b"PNG-BYTES");
}

#[test]
fn legacy_snapshot_without_logo_index_preserves_local_logos_and_invalid_logos_fail_atomically() {
    let source = populated_store();
    let mut legacy = export(&source).unwrap();
    legacy.retain(|path, _| !path.starts_with("logos/"));

    let target = Store::open_in_memory().unwrap();
    target.put_logo("keepme", b"KEEP-BYTES", "image/png").unwrap();
    import(&target, &legacy, ImportMode::Replace).unwrap();
    assert_eq!(target.logo("keepme").unwrap().unwrap().bytes, b"KEEP-BYTES");

    // Missing logo blob referenced by `logos/index.json` must fail validation without mutating SQLite.
    let mut broken = export(&source).unwrap();
    broken.remove("logos/northwind.png");
    let err = import(&target, &broken, ImportMode::Replace).unwrap_err();
    assert!(matches!(&err, SyncError::Validation { path, .. } if path == "logos/northwind.png"));
    assert_eq!(target.logo("keepme").unwrap().unwrap().bytes, b"KEEP-BYTES");

    // Path-traversal key in `logos/index.json` must be rejected.
    let mut bad_key = export(&source).unwrap();
    bad_key.insert(
        "logos/index.json".into(),
        br#"{"logos":{"../escape":{"file":"../escape.png","media_type":"image/png","source":"yours","updated_at":"2026-12-20T00:00:00Z"}}}"#.to_vec(),
    );
    let err = import(&target, &bad_key, ImportMode::Replace).unwrap_err();
    assert!(matches!(&err, SyncError::Validation { path, .. } if path == "logos/index.json"));
}

#[test]
fn valid_human_edit_ingests_and_invalid_edit_fails_atomically() {
    let store = populated_store();
    let mut snap = export(&store).unwrap();
    let (original_rev, _) = store.bank().unwrap().unwrap();

    // 1. Valid direct human edit to `bank.json` creates a new current revision while keeping old revisions intact.
    let mut edited_bank: Bank = serde_json::from_slice(&snap["bank.json"]).unwrap();
    edited_bank.name = "Jane Hand-Edited".to_owned();
    snap.insert("bank.json".to_owned(), to_canonical_json(&edited_bank).unwrap());

    import(&store, &snap, ImportMode::Upsert).unwrap();
    let (new_rev, loaded) = store.bank().unwrap().unwrap();
    assert_eq!(loaded.name, "Jane Hand-Edited");
    assert_ne!(new_rev, original_rev);
    assert!(store.bank_at(&original_rev).unwrap().is_some());

    // 2. Duplicate bullet ID in `bank.json` fails validation naming `bank.json` and leaves store untouched.
    let mut broken_bank = edited_bank.clone();
    let first_section = broken_bank
        .sections
        .iter_mut()
        .find(|s| !s.entries.is_empty() && !s.entries[0].bullets.is_empty())
        .unwrap();
    let dup = first_section.entries[0].bullets[0].clone();
    first_section.entries[0].bullets.push(dup);
    broken_bank.name = "Should Never Land".to_owned();
    let mut bad_snap = snap.clone();
    bad_snap.insert("bank.json".to_owned(), to_canonical_json(&broken_bank).unwrap());

    let err = import(&store, &bad_snap, ImportMode::Replace).unwrap_err();
    assert!(
        matches!(&err, SyncError::Validation { path, message } if path == "bank.json" && message.contains("duplicate bullet id")),
        "{err:?}"
    );
    assert_eq!(store.bank().unwrap().unwrap().1.name, "Jane Hand-Edited");

    // 3. Dangling master -> bank bullet reference fails validation naming `masters/<id>.json`.
    let master_path = snap
        .keys()
        .find(|k| k.starts_with("masters/"))
        .unwrap()
        .clone();
    let mut broken_master: Master = serde_json::from_slice(&snap[&master_path]).unwrap();
    broken_master.sections[0].id = "nonexistent-section".to_owned();
    let mut bad_master_snap = snap.clone();
    bad_master_snap.insert(
        master_path.clone(),
        to_canonical_json(&broken_master).unwrap(),
    );
    let err = import(&store, &bad_master_snap, ImportMode::Upsert).unwrap_err();
    assert!(
        matches!(&err, SyncError::Validation { path, message } if path == &master_path && message.contains("unknown section")),
        "{err:?}"
    );

    // 4. Newer manifest format version fails with `UnsupportedFormat`.
    let mut future_snap = snap.clone();
    future_snap.insert(
        "gliide.json".to_owned(),
        format!("{{\"format\": {}}}\n", FORMAT_VERSION + 1).into_bytes(),
    );
    let err = import(&store, &future_snap, ImportMode::Upsert).unwrap_err();
    assert!(matches!(err, SyncError::UnsupportedFormat { found, .. } if found == FORMAT_VERSION + 1));
}

#[test]
fn sync_state_and_tree_roundtrip_without_changing_user_version() {
    let store = Store::open_in_memory().unwrap();
    let version_before: i64 = store
        .conn()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();

    assert!(load_sync_state(store.conn()).unwrap().is_none());

    let state = SyncState {
        repo_owner: "jane".into(),
        repo_name: "gliide-data".into(),
        branch: "main".into(),
        remote_head_sha: Some("abc123".into()),
        remote_tree_sha: Some("def456".into()),
        etag: Some("\"etag-1\"".into()),
        last_synced_at: Some("2026-12-14T21:00:00Z".into()),
        dirty: false,
    };
    save_sync_state(store.conn(), &state).unwrap();
    assert_eq!(load_sync_state(store.conn()).unwrap(), Some(state.clone()));

    mark_dirty(store.conn(), true).unwrap();
    assert!(load_sync_state(store.conn()).unwrap().unwrap().dirty);

    let mut tree = BTreeMap::new();
    tree.insert(
        "bank.json".to_owned(),
        TreeEntry {
            blob_sha: "blob1".into(),
            content_hash: content_hash(b"{}"),
        },
    );
    replace_sync_tree(store.conn(), &tree).unwrap();
    assert_eq!(load_sync_tree(store.conn()).unwrap(), tree);

    let version_after: i64 = store
        .conn()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version_before, version_after);

    // Ensure `Rev::of` hashes match across canonical JSON serialization.
    let (bank, _) = jane();
    let canon = to_canonical_json(&bank).unwrap();
    let parsed: Bank = serde_json::from_slice(&canon).unwrap();
    assert_eq!(Rev::of(&bank).unwrap(), Rev::of(&parsed).unwrap());
}
