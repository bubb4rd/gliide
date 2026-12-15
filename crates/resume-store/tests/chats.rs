use resume_core::{Resume, migrate_v1};
use resume_store::Store;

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
