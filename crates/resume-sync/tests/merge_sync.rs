//! End-to-end S3 tests for two-way `sync_now`, structural `Bank` / `Application` / `Story` merges, deletion
//! semantics, direct GitHub human edits concurrent with local edits, and `ConflictChoice` resolution (`KeepBoth`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use resume_core::bank::{Fact, FactKind, FactSource};
use resume_core::story::{Story, StoryKind, StorySource, StoryTheme};
use resume_core::{Bank, Master, Posting, Requirements, Resume, migrate_v1};
use resume_store::{AppStatus, Application, LogoFound, LogoSource, Prep, Round, RoundState, Store};
use resume_sync::{
    ConflictChoice, HeadCheck, ImportMode, Remote, RemoteTree, RepoInfo, RepoRef, SyncError,
    SyncOutcome, TreeUpdate, connect_existing_repo, connect_new_repo, content_hash, export,
    pull_restore, sync_now, to_canonical_json,
};

const V1: &str = include_str!("../../../fixtures/banks/jane-doe.v1.json");

fn jane() -> (Bank, Master) {
    let v1: Resume = serde_json::from_str(V1).unwrap();
    let m = migrate_v1(&v1);
    (m.bank, m.master)
}

#[derive(Default)]
struct MockCommit {
    tree_sha: String,
    parents: Vec<String>,
}

struct MockRepo {
    owner: String,
    name: String,
    default_branch: String,
    private: bool,
    refs: HashMap<String, String>,
    blobs: HashMap<String, Vec<u8>>,
    trees: HashMap<String, BTreeMap<String, String>>,
    commits: HashMap<String, MockCommit>,
    seq: u64,
}

impl MockRepo {
    fn new(owner: &str, name: &str) -> Self {
        let mut repo = Self {
            owner: owner.into(),
            name: name.into(),
            default_branch: "main".into(),
            private: true,
            refs: HashMap::new(),
            blobs: HashMap::new(),
            trees: HashMap::new(),
            commits: HashMap::new(),
            seq: 0,
        };
        let readme = b"# gliide-data\n".to_vec();
        let blob_sha = content_hash(&readme);
        repo.blobs.insert(blob_sha.clone(), readme);
        let mut entries = BTreeMap::new();
        entries.insert("README.md".into(), blob_sha);
        let tree_sha = repo.next_sha("tree");
        repo.trees.insert(tree_sha.clone(), entries);
        let commit_sha = repo.next_sha("commit");
        repo.commits.insert(
            commit_sha.clone(),
            MockCommit {
                tree_sha,
                parents: vec![],
            },
        );
        repo.refs.insert("main".into(), commit_sha);
        repo
    }

    fn next_sha(&mut self, prefix: &str) -> String {
        self.seq += 1;
        format!("{prefix}-{:06}", self.seq)
    }

    fn commit_file(&mut self, path: &str, bytes: Vec<u8>) -> String {
        let parent = self.refs.get("main").cloned();
        let mut entries = parent
            .as_ref()
            .and_then(|c| self.commits.get(c))
            .and_then(|c| self.trees.get(&c.tree_sha))
            .cloned()
            .unwrap_or_default();
        let blob_sha = content_hash(&bytes);
        self.blobs.insert(blob_sha.clone(), bytes);
        entries.insert(path.into(), blob_sha);
        let tree_sha = self.next_sha("tree");
        self.trees.insert(tree_sha.clone(), entries);
        let commit_sha = self.next_sha("commit");
        self.commits.insert(
            commit_sha.clone(),
            MockCommit {
                tree_sha,
                parents: parent.into_iter().collect(),
            },
        );
        self.refs.insert("main".into(), commit_sha.clone());
        commit_sha
    }
}

#[derive(Default)]
struct MockRemote {
    repos: Mutex<HashMap<(String, String), MockRepo>>,
}

impl MockRemote {
    fn human_edit(&self, owner: &str, name: &str, path: &str, bytes: Vec<u8>) -> String {
        let mut repos = self.repos.lock().unwrap();
        repos
            .get_mut(&(owner.into(), name.into()))
            .unwrap()
            .commit_file(path, bytes)
    }
}

impl Remote for MockRemote {
    async fn repo_info(&self, owner: &str, name: &str) -> Result<RepoInfo, SyncError> {
        let repos = self.repos.lock().unwrap();
        let r = repos
            .get(&(owner.into(), name.into()))
            .ok_or_else(|| SyncError::NotFound(format!("{owner}/{name}")))?;
        Ok(RepoInfo {
            owner: r.owner.clone(),
            name: r.name.clone(),
            default_branch: r.default_branch.clone(),
            private: r.private,
            html_url: format!("https://github.com/{}/{}", r.owner, r.name),
            empty: r.refs.is_empty(),
        })
    }

    async fn create_private_repo(
        &self,
        name: &str,
        _description: Option<&str>,
    ) -> Result<RepoInfo, SyncError> {
        {
            let mut repos = self.repos.lock().unwrap();
            repos.insert(("jane".into(), name.into()), MockRepo::new("jane", name));
        }
        self.repo_info("jane", name).await
    }

    async fn check_head(
        &self,
        repo: &RepoRef,
        etag: Option<&str>,
    ) -> Result<HeadCheck, SyncError> {
        let repos = self.repos.lock().unwrap();
        let r = repos
            .get(&(repo.owner.clone(), repo.name.clone()))
            .ok_or_else(|| SyncError::NotFound(format!("{}/{}", repo.owner, repo.name)))?;
        let Some(sha) = r.refs.get(&repo.branch) else {
            return Ok(HeadCheck::EmptyRepo);
        };
        let current_etag = format!("\"etag-{sha}\"");
        if etag == Some(current_etag.as_str()) {
            return Ok(HeadCheck::NotModified);
        }
        Ok(HeadCheck::Head {
            commit_sha: sha.clone(),
            etag: Some(current_etag),
        })
    }

    async fn get_tree(&self, repo: &RepoRef, commit_sha: &str) -> Result<RemoteTree, SyncError> {
        let repos = self.repos.lock().unwrap();
        let r = repos.get(&(repo.owner.clone(), repo.name.clone())).unwrap();
        let commit = &r.commits[commit_sha];
        Ok(RemoteTree {
            commit_sha: commit_sha.into(),
            tree_sha: commit.tree_sha.clone(),
            entries: r.trees[&commit.tree_sha].clone(),
        })
    }

    async fn get_blob(&self, repo: &RepoRef, blob_sha: &str) -> Result<Vec<u8>, SyncError> {
        let repos = self.repos.lock().unwrap();
        let r = repos.get(&(repo.owner.clone(), repo.name.clone())).unwrap();
        r.blobs
            .get(blob_sha)
            .cloned()
            .ok_or_else(|| SyncError::NotFound(blob_sha.into()))
    }

    async fn create_blob(&self, repo: &RepoRef, bytes: &[u8]) -> Result<String, SyncError> {
        let mut repos = self.repos.lock().unwrap();
        let r = repos.get_mut(&(repo.owner.clone(), repo.name.clone())).unwrap();
        let sha = content_hash(bytes);
        r.blobs.insert(sha.clone(), bytes.to_vec());
        Ok(sha)
    }

    async fn create_tree(
        &self,
        repo: &RepoRef,
        base_tree: Option<&str>,
        updates: &[TreeUpdate],
    ) -> Result<String, SyncError> {
        let mut repos = self.repos.lock().unwrap();
        let r = repos.get_mut(&(repo.owner.clone(), repo.name.clone())).unwrap();
        let mut entries = base_tree
            .and_then(|b| r.trees.get(b))
            .cloned()
            .unwrap_or_default();
        for u in updates {
            match u {
                TreeUpdate::Upsert { path, blob_sha } => {
                    entries.insert(path.clone(), blob_sha.clone());
                }
                TreeUpdate::Delete { path } => {
                    entries.remove(path);
                }
            }
        }
        let sha = r.next_sha("tree");
        r.trees.insert(sha.clone(), entries);
        Ok(sha)
    }

    async fn create_commit(
        &self,
        repo: &RepoRef,
        _message: &str,
        tree_sha: &str,
        parents: &[String],
    ) -> Result<String, SyncError> {
        let mut repos = self.repos.lock().unwrap();
        let r = repos.get_mut(&(repo.owner.clone(), repo.name.clone())).unwrap();
        let sha = r.next_sha("commit");
        r.commits.insert(
            sha.clone(),
            MockCommit {
                tree_sha: tree_sha.into(),
                parents: parents.to_vec(),
            },
        );
        Ok(sha)
    }

    async fn update_ref(
        &self,
        repo: &RepoRef,
        commit_sha: &str,
        create: bool,
    ) -> Result<(), SyncError> {
        let mut repos = self.repos.lock().unwrap();
        let r = repos.get_mut(&(repo.owner.clone(), repo.name.clone())).unwrap();
        if !create
            && let Some(current) = r.refs.get(&repo.branch)
            && !r.commits[commit_sha].parents.contains(current)
        {
            return Err(SyncError::FastForwardRejected);
        }
        r.refs.insert(repo.branch.clone(), commit_sha.into());
        Ok(())
    }

    async fn seed_empty_repo(
        &self,
        repo: &RepoRef,
        path: &str,
        bytes: &[u8],
        _message: &str,
    ) -> Result<String, SyncError> {
        let mut repos = self.repos.lock().unwrap();
        let r = repos.get_mut(&(repo.owner.clone(), repo.name.clone())).unwrap();
        Ok(r.commit_file(path, bytes.to_vec()))
    }
}

fn story(id: &str, title: &str, result: &str) -> Story {
    Story {
        id: id.into(),
        title: title.into(),
        entry: None,
        bullets: vec![],
        facts: vec![],
        situation: "Team faced scaling pressure.".into(),
        task: "Improve reliability.".into(),
        action: "Built automated tests.".into(),
        result: result.into(),
        skills: vec!["Rust".into()],
        themes: vec![StoryTheme::Impact],
        source: StorySource {
            kind: StoryKind::Edit,
            at: "2026-12-01T00:00:00Z".into(),
            from: None,
        },
        updated_at: "2026-12-01T00:00:00Z".into(),
    }
}

fn app(id: &str, company: &str, status: AppStatus) -> Application {
    Application {
        id: id.into(),
        posting_id: None,
        analysis_id: None,
        date: "2026-12-01".into(),
        company: company.into(),
        role: "Software Engineer".into(),
        url: None,
        status,
        now: Some(65.0),
        projected: Some(80.0),
        on_file: None,
        resume_path: None,
        cover_path: None,
        notes: String::new(),
        updated_at: String::new(),
    }
}

/// Sets up two synchronized devices (`mac_a`, `mac_b`) connected to the same private repo with identical initial state.
async fn synced_pair() -> (MockRemote, Store, Store) {
    let remote = MockRemote::default();
    let mac_a = Store::open_in_memory().unwrap();
    let (bank, master) = jane();
    mac_a.put_bank(&bank).unwrap();
    mac_a.put_master(&master).unwrap();
    mac_a
        .put_story(&story("story-1", "Scaling story", "Cut p99 by 40%."))
        .unwrap();
    mac_a
        .put_application(&app("app-northwind", "Northwind", AppStatus::Applied))
        .unwrap();

    connect_new_repo(&mac_a, &remote, "gliide-data", None)
        .await
        .unwrap();

    let mac_b = Store::open_in_memory().unwrap();
    connect_existing_repo(&mac_b, &remote, "jane", "gliide-data", None)
        .await
        .unwrap();
    pull_restore(&mac_b, &remote, ImportMode::Replace)
        .await
        .unwrap();

    (remote, mac_a, mac_b)
}

#[tokio::test]
async fn concurrent_edits_across_different_files_and_bank_bullets_auto_merge() {
    let (remote, mac_a, mac_b) = synced_pair().await;
    let empty = BTreeMap::new();

    // Mac B edits bullet 0, adds a fact, adds a new application, and pushes.
    let (_, mut bank_b) = mac_b.bank().unwrap().unwrap();
    let exp_b = bank_b
        .sections
        .iter_mut()
        .find(|s| !s.entries.is_empty() && s.entries[0].bullets.len() >= 2)
        .unwrap();
    exp_b.entries[0].bullets[0].text = "Bullet 0 edited on Mac B".into();
    let entry_id = exp_b.entries[0].id.clone();
    exp_b.entries[0].facts.push(Fact {
        id: format!("{entry_id}~1"),
        text: "Handled 2,000 requests/sec".into(),
        skills: vec!["Rust".into()],
        source: FactSource {
            kind: FactKind::Edit,
            at: "2026-12-14T10:00:00Z".into(),
            posting: None,
            company: None,
        },
    });
    mac_b.put_bank(&bank_b).unwrap();
    mac_b
        .put_application(&app("app-contoso", "Contoso", AppStatus::Saved))
        .unwrap();
    assert!(matches!(
        sync_now(&mac_b, &remote, &empty, "mac b edits").await.unwrap(),
        SyncOutcome::Pushed { .. }
    ));

    // Meanwhile Mac A (still at base!) edits bullet 1 of the SAME entry and adds a new story.
    let (_, mut bank_a) = mac_a.bank().unwrap().unwrap();
    let exp_a = bank_a
        .sections
        .iter_mut()
        .find(|s| !s.entries.is_empty() && s.entries[0].bullets.len() >= 2)
        .unwrap();
    exp_a.entries[0].bullets[1].text = "Bullet 1 edited on Mac A".into();
    mac_a.put_bank(&bank_a).unwrap();
    mac_a
        .put_story(&story("story-2", "Incident response", "Restored service in 8m."))
        .unwrap();

    // Mac A runs `sync_now`: auto-merges `bank.json` structurally + unions files with zero conflicts!
    let outcome = sync_now(&mac_a, &remote, &empty, "mac a merge")
        .await
        .unwrap();
    assert!(
        matches!(&outcome, SyncOutcome::MergedAndPushed { auto_merged, .. } if auto_merged.contains(&"bank.json".to_owned())),
        "{outcome:?}"
    );

    // Mac B pulls Mac A's merged commit -> both devices converge byte-identically with EVERY change preserved!
    assert!(matches!(
        sync_now(&mac_b, &remote, &empty, "mac b pull").await.unwrap(),
        SyncOutcome::Pulled { .. }
    ));
    assert_eq!(export(&mac_a).unwrap(), export(&mac_b).unwrap());

    let (_, final_bank) = mac_b.bank().unwrap().unwrap();
    let exp = final_bank
        .sections
        .iter()
        .find(|s| !s.entries.is_empty() && s.entries[0].bullets.len() >= 2)
        .unwrap();
    assert_eq!(exp.entries[0].bullets[0].text, "Bullet 0 edited on Mac B");
    assert_eq!(exp.entries[0].bullets[1].text, "Bullet 1 edited on Mac A");
    assert_eq!(exp.entries[0].facts.len(), 1);
    assert!(mac_b.story("story-2").unwrap().is_some());
    assert!(mac_b.application("app-contoso").unwrap().is_some());
}

#[tokio::test]
async fn concurrent_application_round_and_status_change_auto_merge() {
    let (remote, mac_a, mac_b) = synced_pair().await;
    let empty = BTreeMap::new();

    // Mac B moves `app-northwind` to Interviewing and pushes.
    mac_b
        .set_application_status(&["app-northwind"], AppStatus::Interviewing)
        .unwrap();
    sync_now(&mac_b, &remote, &empty, "status update")
        .await
        .unwrap();

    // Mac A schedules an interview round on `app-northwind` without having pulled yet.
    mac_a
        .put_round(&Round {
            id: "round-1".into(),
            application_id: "app-northwind".into(),
            kind: "technical".into(),
            starts_at: Some("2026-12-20T17:00:00Z".into()),
            minutes: Some(60),
            with: "Alex".into(),
            place: "Meet".into(),
            notes: "Rust systems.".into(),
            state: RoundState::Upcoming,
            debriefed_at: None,
            updated_at: String::new(),
        })
        .unwrap();

    let outcome = sync_now(&mac_a, &remote, &empty, "merge app")
        .await
        .unwrap();
    assert!(
        matches!(&outcome, SyncOutcome::MergedAndPushed { auto_merged, .. } if auto_merged.contains(&"applications/app-northwind.json".to_owned())),
        "{outcome:?}"
    );

    let merged_app = mac_a.application("app-northwind").unwrap().unwrap();
    assert_eq!(merged_app.status, AppStatus::Interviewing);
    assert_eq!(mac_a.rounds("app-northwind").unwrap().len(), 1);
    let history = mac_a.status_history("app-northwind").unwrap();
    assert!(history.iter().any(|h| h.status == AppStatus::Interviewing));
}

#[tokio::test]
async fn deletion_propagates_when_unchanged_and_edit_wins_over_delete() {
    let (remote, mac_a, mac_b) = synced_pair().await;
    let empty = BTreeMap::new();

    // Add a second story and sync both devices.
    mac_a
        .put_story(&story("story-keep", "Will be edited", "Initial result."))
        .unwrap();
    sync_now(&mac_a, &remote, &empty, "add story-keep")
        .await
        .unwrap();
    sync_now(&mac_b, &remote, &empty, "pull story-keep")
        .await
        .unwrap();

    // Mac B deletes BOTH `story-1` and `story-keep`, and pushes.
    mac_b.delete_story("story-1").unwrap();
    mac_b.delete_story("story-keep").unwrap();
    sync_now(&mac_b, &remote, &empty, "delete two stories")
        .await
        .unwrap();

    // Mac A did NOT touch `story-1`, but edited `story-keep`!
    mac_a
        .put_story(&story("story-keep", "Will be edited", "Important updated metric!"))
        .unwrap();

    let outcome = sync_now(&mac_a, &remote, &empty, "merge delete vs edit")
        .await
        .unwrap();
    assert!(matches!(outcome, SyncOutcome::MergedAndPushed { .. }));

    // `story-1` was cleanly deleted; `story-keep` survived because edit wins over delete!
    assert!(mac_a.story("story-1").unwrap().is_none());
    let kept = mac_a.story("story-keep").unwrap().unwrap();
    assert_eq!(kept.result, "Important updated metric!");
}

#[tokio::test]
async fn same_bullet_conflict_surfaces_and_keep_both_saves_variant() {
    let (remote, mac_a, mac_b) = synced_pair().await;
    let empty = BTreeMap::new();

    // Both Mac A and Mac B rewrite the exact same bullet 0 differently.
    let (_, mut bank_b) = mac_b.bank().unwrap().unwrap();
    let exp_b = bank_b
        .sections
        .iter_mut()
        .find(|s| !s.entries.is_empty() && !s.entries[0].bullets.is_empty())
        .unwrap();
    exp_b.entries[0].bullets[0].text = "Mac B phrasing of bullet 0".into();
    mac_b.put_bank(&bank_b).unwrap();
    sync_now(&mac_b, &remote, &empty, "mac b rewrite")
        .await
        .unwrap();

    let (_, mut bank_a) = mac_a.bank().unwrap().unwrap();
    let exp_a = bank_a
        .sections
        .iter_mut()
        .find(|s| !s.entries.is_empty() && !s.entries[0].bullets.is_empty())
        .unwrap();
    exp_a.entries[0].bullets[0].text = "Mac A phrasing of bullet 0".into();
    mac_a.put_bank(&bank_a).unwrap();

    // First sync_now without resolutions pauses cleanly with NeedsResolution.
    let paused = sync_now(&mac_a, &remote, &empty, "merge").await.unwrap();
    let SyncOutcome::NeedsResolution { conflicts, .. } = paused else {
        panic!("expected NeedsResolution, got {paused:?}");
    };
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].path, "bank.json");
    assert!(conflicts[0].supports_keep_both);

    // Resolving with `KeepBoth` keeps Mac A's text AND saves Mac B's wording as a variant!
    let mut choices = BTreeMap::new();
    choices.insert("bank.json".to_owned(), ConflictChoice::KeepBoth);
    let resolved = sync_now(&mac_a, &remote, &choices, "resolve keep both")
        .await
        .unwrap();
    assert!(matches!(resolved, SyncOutcome::MergedAndPushed { .. }));

    let (_, merged_bank) = mac_a.bank().unwrap().unwrap();
    let b0 = &merged_bank
        .sections
        .iter()
        .find(|s| !s.entries.is_empty() && !s.entries[0].bullets.is_empty())
        .unwrap()
        .entries[0]
        .bullets[0];
    assert_eq!(b0.text, "Mac A phrasing of bullet 0");
    assert!(
        b0.variants.contains(&"Mac B phrasing of bullet 0".to_owned()),
        "{:?}",
        b0.variants
    );
}

#[tokio::test]
async fn story_conflict_keep_both_creates_copy_and_human_edit_merges_with_local_work() {
    let (remote, mac_a, mac_b) = synced_pair().await;
    let empty = BTreeMap::new();

    // 1. Both sides edit `story-1` result differently -> KeepBoth creates `story-1-conflict`.
    mac_b
        .put_story(&story("story-1", "Scaling story", "Remote result: 55% faster."))
        .unwrap();
    sync_now(&mac_b, &remote, &empty, "remote story edit")
        .await
        .unwrap();

    mac_a
        .put_story(&story("story-1", "Scaling story", "Local result: 42% faster."))
        .unwrap();
    let paused = sync_now(&mac_a, &remote, &empty, "merge story")
        .await
        .unwrap();
    assert!(matches!(
        paused,
        SyncOutcome::NeedsResolution { ref conflicts, .. }
            if conflicts.len() == 1 && conflicts[0].path == "stories/story-1.json" && conflicts[0].supports_keep_both
    ));

    let mut choices = BTreeMap::new();
    choices.insert("stories/story-1.json".to_owned(), ConflictChoice::KeepBoth);
    sync_now(&mac_a, &remote, &choices, "keep both stories")
        .await
        .unwrap();
    assert_eq!(
        mac_a.story("story-1").unwrap().unwrap().result,
        "Local result: 42% faster."
    );
    let copy = mac_a.story("story-1-conflict").unwrap().unwrap();
    assert_eq!(copy.result, "Remote result: 55% faster.");
    assert!(copy.title.contains("(GitHub copy)"));

    // 2. Direct human edit on GitHub to `bank.json` while Mac A adds a new app -> merges cleanly!
    let (_, mut human_bank) = mac_a.bank().unwrap().unwrap();
    human_bank.name = "Jane Doe (GitHub Edit)".into();
    remote.human_edit(
        "jane",
        "gliide-data",
        "bank.json",
        to_canonical_json(&human_bank).unwrap(),
    );
    mac_a
        .put_application(&app("app-fabrikam", "Fabrikam", AppStatus::Saved))
        .unwrap();

    let merged = sync_now(&mac_a, &remote, &empty, "merge human edit")
        .await
        .unwrap();
    assert!(matches!(merged, SyncOutcome::MergedAndPushed { .. }));
    assert_eq!(mac_a.bank().unwrap().unwrap().1.name, "Jane Doe (GitHub Edit)");
    assert!(mac_a.application("app-fabrikam").unwrap().is_some());

    // 3. Broken human edit on GitHub while Mac A has unsynced work -> rejected before touching SQLite!
    remote.human_edit("jane", "gliide-data", "bank.json", b"{ broken".to_vec());
    mac_a
        .put_application(&app("app-local-safe", "SafeCo", AppStatus::Saved))
        .unwrap();
    let err = sync_now(&mac_a, &remote, &empty, "should fail")
        .await
        .unwrap_err();
    assert!(matches!(&err, SyncError::Validation { path, .. } if path == "bank.json"));
    // Local unsynced app is still completely intact!
    assert!(mac_a.application("app-local-safe").unwrap().is_some());
}

#[tokio::test]
async fn logos_requirements_and_preps_merge_cleanly_across_devices() {
    let (remote, mac_a, mac_b) = synced_pair().await;
    let empty = BTreeMap::new();

    // Seed a shared posting + application + round + initial fetched logo on Mac A, then pull onto Mac B.
    let posting_id = mac_a
        .put_posting(&Posting::pasted("Rust Engineer at Northwind.".to_owned()))
        .unwrap();
    mac_a
        .put_application(&Application {
            posting_id: Some(posting_id.clone()),
            ..app("app-nw", "Northwind", AppStatus::Interviewing)
        })
        .unwrap();
    mac_a
        .put_round(&Round {
            id: "round-nw-1".into(),
            application_id: "app-nw".into(),
            kind: "technical".into(),
            starts_at: Some("2026-12-20T16:00:00Z".into()),
            minutes: Some(45),
            with: "Alex".into(),
            place: "Zoom".into(),
            notes: String::new(),
            state: RoundState::Upcoming,
            debriefed_at: None,
            updated_at: String::new(),
        })
        .unwrap();
    mac_a
        .put_fetched_logo("northwind", b"FETCHED-V1", "image/png", LogoSource::Freehire)
        .unwrap();
    sync_now(&mac_a, &remote, &empty, "seed posting and logo")
        .await
        .unwrap();
    sync_now(&mac_b, &remote, &empty, "pull seed")
        .await
        .unwrap();
    assert_eq!(mac_b.logo("northwind").unwrap().unwrap().bytes, b"FETCHED-V1");

    // Diverge!
    // Mac B: uploads a custom (`yours`) logo for Northwind, adds a logo for Acme, extracts requirements with
    // `gpt-6-luna`, and writes a round prep `prep-b`.
    let req_base: Requirements = serde_json::from_str(include_str!(
        "../../../fixtures/requirements/sonnet/northwind-jr-swe.json"
    ))
    .unwrap();
    mac_b
        .put_logo("northwind", b"<svg>custom</svg>", "image/svg+xml")
        .unwrap();
    mac_b.put_logo("acme", b"ACME-PNG", "image/png").unwrap();
    mac_b
        .put_requirements(&posting_id, "k-extract", "gpt-6-luna", &req_base, 8_000)
        .unwrap();
    mac_b
        .put_prep(&Prep {
            key: "prep-b".into(),
            round_id: "round-nw-1".into(),
            json: serde_json::json!({ "focus": "From Mac B", "questions": [], "gaps": [], "ask_them": [] })
                .to_string(),
            model: "gpt-6-luna".into(),
            at: String::new(),
        })
        .unwrap();
    sync_now(&mac_b, &remote, &empty, "mac b updates")
        .await
        .unwrap();

    // Mac A (before pulling Mac B): refreshes fetched logo for Northwind (should lose to Mac B's `yours`!),
    // adds a logo for Globex, records a `removed` tombstone for BadCo, extracts requirements with `sonnet`,
    // and writes a round prep `prep-a`.
    mac_a
        .put_fetched_logo("northwind", b"FETCHED-V2", "image/png", LogoSource::Site)
        .unwrap();
    mac_a
        .put_logo("globex", b"GLOBEX-PNG", "image/png")
        .unwrap();
    mac_a
        .put_logo_lookup("badco", LogoFound::Removed)
        .unwrap();
    mac_a
        .put_requirements(&posting_id, "k-extract", "sonnet", &req_base, 6_000)
        .unwrap();
    mac_a
        .put_prep(&Prep {
            key: "prep-a".into(),
            round_id: "round-nw-1".into(),
            json: serde_json::json!({ "focus": "From Mac A", "questions": [], "gaps": [], "ask_them": [] })
                .to_string(),
            model: "sonnet".into(),
            at: String::new(),
        })
        .unwrap();

    let merged = sync_now(&mac_a, &remote, &empty, "merge logos reqs preps")
        .await
        .unwrap();
    assert!(matches!(merged, SyncOutcome::MergedAndPushed { .. }));

    // Mac A has Mac B's `yours` SVG for Northwind (beating Mac A's fetched update), both Acme and Globex logos,
    // BadCo's removed tombstone, BOTH models' requirements, and BOTH round preps!
    let nw = mac_a.logo("northwind").unwrap().unwrap();
    assert_eq!(nw.source, LogoSource::Yours);
    assert_eq!(nw.media_type, "image/svg+xml");
    assert_eq!(nw.bytes, b"<svg>custom</svg>");
    assert_eq!(mac_a.logo("acme").unwrap().unwrap().bytes, b"ACME-PNG");
    assert_eq!(mac_a.logo("globex").unwrap().unwrap().bytes, b"GLOBEX-PNG");
    assert_eq!(
        mac_a.logo_lookup("badco").unwrap().unwrap().found,
        LogoFound::Removed
    );
    assert!(
        mac_a
            .requirements("k-extract", "sonnet")
            .unwrap()
            .is_some()
    );
    assert!(
        mac_a
            .requirements("k-extract", "gpt-6-luna")
            .unwrap()
            .is_some()
    );
    assert!(mac_a.prep("prep-a").unwrap().is_some());
    assert!(mac_a.prep("prep-b").unwrap().is_some());

    // Pull onto Mac B and verify everything converged, then delete the last logo and confirm deletion propagates!
    sync_now(&mac_b, &remote, &empty, "pull merged")
        .await
        .unwrap();
    assert_eq!(mac_b.logo("globex").unwrap().unwrap().bytes, b"GLOBEX-PNG");
    assert_eq!(
        mac_b.logo_lookup("badco").unwrap().unwrap().found,
        LogoFound::Removed
    );
    assert!(mac_b.requirements("k-extract", "sonnet").unwrap().is_some());
    assert!(mac_b.prep("prep-a").unwrap().is_some());

    // Remove every logo on Mac B and push; Mac A pulling must prune them cleanly.
    mac_b.remove_logo("northwind").unwrap();
    mac_b.remove_logo("acme").unwrap();
    mac_b.remove_logo("globex").unwrap();
    sync_now(&mac_b, &remote, &empty, "remove all logos")
        .await
        .unwrap();
    sync_now(&mac_a, &remote, &empty, "pull logo deletions")
        .await
        .unwrap();
    assert!(mac_a.logo("northwind").unwrap().is_none());
    assert!(mac_a.logo("acme").unwrap().is_none());
    assert!(mac_a.logo("globex").unwrap().is_none());
}
