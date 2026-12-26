use resume_core::{Resume, migrate_v1};
use resume_store::{ClippedPage, Store};

#[test]
fn chat_threads_and_turns_lifecycle_and_search() {
    let store = Store::open_in_memory().unwrap();
    assert!(store.chat_threads().unwrap().is_empty());

    let t1 = store.create_chat_thread(None, "New chat").unwrap();
    let t2 = store.create_chat_thread(None, "Skills cleanup").unwrap();
    assert_eq!(t1.turn_count, 0);

    let turn0 = store
        .append_chat_turn(
            &t1.id,
            "Add my AWS SAA cert to Software Engineering",
            "[]",
            "claude",
            "claude-opus-4-6",
            4200,
            "Prepared two edits for your bank and Software Engineering resume.",
            "[{\"id\":\"a0\",\"state\":\"pending\"}]",
            "[]",
            "[\"Want to add a verification link?\"]",
            Some("swe"),
            Some("Add AWS cert to SWE"),
        )
        .unwrap();
    assert_eq!(turn0.seq, 0);
    assert_eq!(turn0.preview_master_id.as_deref(), Some("swe"));

    let turn1 = store
        .append_chat_turn(
            &t1.id,
            "Yes, add the Credly link too",
            "[]",
            "claude",
            "claude-opus-4-6",
            3100,
            "Updated the certification URL.",
            "[]",
            "[]",
            "[]",
            Some("swe"),
            None,
        )
        .unwrap();
    assert_eq!(turn1.seq, 1);

    // Title updated on turn 0, kept on turn 1, t1 sorted before t2 by updated_at.
    let threads = store.chat_threads().unwrap();
    assert_eq!(threads.len(), 2);
    assert_eq!(threads[0].id, t1.id);
    assert_eq!(threads[0].title, "Add AWS cert to SWE");
    assert_eq!(threads[0].turn_count, 2);

    // Pinning t2 floats it to the top.
    store.pin_chat_thread(&t2.id, true).unwrap();
    let threads = store.chat_threads().unwrap();
    assert_eq!(threads[0].id, t2.id);
    assert!(threads[0].pinned);

    // Update turn actions.
    let updated = store
        .update_chat_turn_actions(&turn0.id, "[{\"id\":\"a0\",\"state\":\"accepted\"}]", Some("swe"))
        .unwrap();
    assert!(updated.actions_json.contains("accepted"));

    // Search matches title, ask, and reply case-insensitively.
    assert_eq!(store.search_chat_threads("credly").unwrap().len(), 1);
    assert_eq!(store.search_chat_threads("CLEANUP").unwrap().len(), 1);
    assert_eq!(store.search_chat_threads("nonexistent").unwrap().len(), 0);

    // Rename and cascade delete.
    let renamed = store.rename_chat_thread(&t1.id, "AWS certification").unwrap();
    assert_eq!(renamed.title, "AWS certification");
    assert!(store.delete_chat_thread(&t1.id).unwrap());
    assert!(store.chat_turns(&t1.id).unwrap().is_empty());
    assert!(store.chat_thread(&t1.id).unwrap().is_none());
}

#[test]
fn bank_at_and_delete_master_support_exact_undo() {
    let store = Store::open_in_memory().unwrap();
    let v1: Resume =
        serde_json::from_str(include_str!("../../../fixtures/banks/jane-doe.v1.json")).unwrap();
    let m = migrate_v1(&v1);
    let rev1 = store.put_bank(&m.bank).unwrap();
    store.put_master(&m.master).unwrap();

    let mut edited = m.bank.clone();
    edited.name = "Jane Updated Doe".into();
    let rev2 = store.put_bank(&edited).unwrap();
    assert_ne!(rev1, rev2);

    // Can read historical bank rev1 cleanly and restore it.
    let old = store.bank_at(&rev1).unwrap().expect("rev1 exists");
    assert_eq!(old.name, m.bank.name);
    store.put_bank(&old).unwrap();
    assert_eq!(store.bank().unwrap().unwrap().0, rev1);

    // Deleting a master removes it from live masters().
    assert!(store.delete_master(&m.master.id).unwrap());
    assert!(store.master(&m.master.id).unwrap().is_none());
    assert!(!store.delete_master(&m.master.id).unwrap());
}

#[test]
fn clipped_profiles_upsert_stacks_subpages_and_preserves_main_label() {
    let store = Store::open_in_memory().unwrap();
    assert!(store.clipped_profiles().unwrap().is_empty());

    let (p1, updated) = store
        .upsert_clipped_profile(
            "linkedin",
            "LinkedIn · Jane Doe",
            "https://www.linkedin.com/in/jane-doe",
            ClippedPage {
                section_key: "main".into(),
                url: "https://www.linkedin.com/in/jane-doe/".into(),
                title: "Jane Doe | LinkedIn".into(),
                text: "Jane Doe\nSoftware Engineer".into(),
                truncations: vec!["Show all 24 skills".into()],
                captured_at: String::new(),
            },
        )
        .unwrap();
    assert!(!updated);
    assert_eq!(p1.pages.len(), 1);
    assert_eq!(p1.label, "LinkedIn · Jane Doe");

    // Clipping the skills detail page merges onto the same canonical profile without overwriting its main label.
    let (p2, updated) = store
        .upsert_clipped_profile(
            "linkedin",
            "LinkedIn · Skills",
            "https://www.linkedin.com/in/jane-doe",
            ClippedPage {
                section_key: "details/skills".into(),
                url: "https://www.linkedin.com/in/jane-doe/details/skills/".into(),
                title: "Skills | Jane Doe | LinkedIn".into(),
                text: "Rust\nTypeScript\nCompTIA Security+".into(),
                truncations: vec![],
                captured_at: String::new(),
            },
        )
        .unwrap();
    assert!(updated);
    assert_eq!(p2.id, p1.id);
    assert_eq!(p2.label, "LinkedIn · Jane Doe");
    assert_eq!(p2.pages.len(), 2);
    assert_eq!(p2.pages[0].section_key, "main");
    assert_eq!(p2.pages[1].section_key, "details/skills");

    // Re-clipping skills replaces details/skills in place rather than duplicating it.
    let (p3, updated) = store
        .upsert_clipped_profile(
            "linkedin",
            "LinkedIn · Skills",
            "https://www.linkedin.com/in/jane-doe",
            ClippedPage {
                section_key: "details/skills".into(),
                url: "https://www.linkedin.com/in/jane-doe/details/skills/".into(),
                title: "Skills | Jane Doe | LinkedIn".into(),
                text: "Rust\nTypeScript\nCompTIA Security+\nLinux".into(),
                truncations: vec![],
                captured_at: String::new(),
            },
        )
        .unwrap();
    assert!(updated);
    assert_eq!(p3.pages.len(), 2);
    assert!(p3.pages[1].text.contains("Linux"));

    // Separate profile gets its own row and sorts newest first.
    let (gh, updated) = store
        .upsert_clipped_profile(
            "github",
            "GitHub · janedoe",
            "https://github.com/janedoe",
            ClippedPage {
                section_key: "main".into(),
                url: "https://github.com/janedoe".into(),
                title: "janedoe (Jane Doe)".into(),
                text: "Systems and security developer".into(),
                truncations: vec![],
                captured_at: String::new(),
            },
        )
        .unwrap();
    assert!(!updated);
    let listed = store.clipped_profiles().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, gh.id);
    assert_eq!(listed[1].id, p1.id);

    assert!(store.delete_clipped_profile(&p1.id).unwrap());
    assert!(store.clipped_profile(&p1.id).unwrap().is_none());
    assert_eq!(store.clipped_profiles().unwrap().len(), 1);
}

#[test]
fn migrates_from_retired_v21_dev_store() {
    let dir = std::env::temp_dir().join(format!("gliide-v21-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("gliide.sqlite");

    // Start fresh at latest, then simulate a dev DB left at v21 with old prototype tables.
    drop(Store::open(&path).unwrap());
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE clipped_profiles;
             CREATE TABLE linkedin_profiles (id TEXT PRIMARY KEY);
             CREATE TABLE profile_audits (cache_key TEXT PRIMARY KEY);
             CREATE TABLE profile_fix_states (fix_key TEXT PRIMARY KEY);
             PRAGMA user_version = 21;",
        )
        .unwrap();
    }

    let store = Store::open(&path).unwrap();
    assert!(store.clipped_profiles().unwrap().is_empty());
    drop(store);

    let conn = rusqlite::Connection::open(&path).unwrap();
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 22);
    let old_exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='linkedin_profiles'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(old_exists, 0);
    drop(conn);
    std::fs::remove_dir_all(&dir).unwrap();
}
