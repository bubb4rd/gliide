//! `ez sync`: back up, restore, and two-way sync gliide's SQLite store with a private GitHub repository.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use clap::{Subcommand, ValueEnum};
use resume_store::Store;
use resume_sync::{
    ConflictChoice, GitHubClient, ImportMode, ImportReport, PullOutcome, PushOutcome, RepoKind,
    RepoSnapshot, SyncOutcome, connect_existing_repo, connect_new_repo, load_sync_state,
    pull_restore, push_backup, sync_now,
};

use super::job;

const IDENTIFIER: &str = "dev.bubb4rd.gliide";
const STORE_FILE: &str = "gliide.sqlite";

#[derive(clap::Args)]
pub struct Args {
    /// Path to `gliide.sqlite` (defaults to `$GLIIDE_DATA_DIR/gliide.sqlite` or the platform app data folder).
    #[arg(long, global = true)]
    pub db: Option<PathBuf>,

    /// GitHub personal access token (defaults to `GITHUB_TOKEN`, `GH_TOKEN`, or `gh auth token`).
    #[arg(long, global = true)]
    pub token: Option<String>,

    #[command(subcommand)]
    pub command: SyncCommand,
}

#[derive(Subcommand)]
pub enum SyncCommand {
    /// Show local store path, linked GitHub repo, and a summary of portable records.
    Status,
    /// Create a new private GitHub repository, link this store to it, and push the initial backup.
    #[command(visible_alias = "create")]
    Init {
        /// Repository name to create under your GitHub account (e.g. `gliide-data`).
        #[arg(default_value = "gliide-data")]
        name: String,
        /// Optional repository description.
        #[arg(long)]
        description: Option<String>,
    },
    /// Link this store to an existing private GitHub repository (`owner/repo`).
    Connect {
        /// Repository slug (`owner/repo`).
        repo: String,
        /// Branch override (defaults to the repository's default branch).
        #[arg(long)]
        branch: Option<String>,
    },
    /// Push local changes atomically to the linked private GitHub repository.
    Push {
        /// Commit message.
        #[arg(short, long)]
        message: Option<String>,
    },
    /// Pull and validate the latest snapshot from the linked private GitHub repository into this store.
    Pull {
        /// How to handle local synced records absent from the remote snapshot.
        #[arg(long, value_enum, default_value_t = CliImportMode::Replace)]
        mode: CliImportMode,
    },
    /// Two-way sync: fast-forward pull, fast-forward push, or three-way structural merge + push.
    #[command(visible_alias = "run")]
    Now {
        /// Commit message when pushing local or merged changes.
        #[arg(short, long)]
        message: Option<String>,
        /// Resolve a specific conflicting path (`<path>=<local|remote|both>`). May be repeated.
        #[arg(long = "resolve")]
        resolutions: Vec<String>,
        /// Resolve all remaining conflicts with one choice (`local`, `remote`, or `both`).
        #[arg(long, value_enum)]
        choose: Option<CliConflictChoice>,
    },
    /// Export the canonical `resume-sync` JSON snapshot to a local folder (offline).
    Export {
        /// Output directory to write canonical JSON files into.
        dir: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum CliImportMode {
    Replace,
    Upsert,
}

impl From<CliImportMode> for ImportMode {
    fn from(value: CliImportMode) -> Self {
        match value {
            CliImportMode::Replace => Self::Replace,
            CliImportMode::Upsert => Self::Upsert,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum CliConflictChoice {
    Local,
    Remote,
    Both,
}

impl From<CliConflictChoice> for ConflictChoice {
    fn from(value: CliConflictChoice) -> Self {
        match value {
            CliConflictChoice::Local => Self::KeepLocal,
            CliConflictChoice::Remote => Self::KeepRemote,
            CliConflictChoice::Both => Self::KeepBoth,
        }
    }
}

pub fn run(args: Args) -> anyhow::Result<()> {
    let db_path = resolve_db_path(args.db)?;

    match args.command {
        SyncCommand::Status => cmd_status(&db_path),
        SyncCommand::Export { dir } => cmd_export(&db_path, &dir),
        SyncCommand::Init { name, description } => {
            let client = github_client(args.token.as_deref())?;
            let store = open_existing_store(&db_path)?;
            let res = job::runtime()?.block_on(connect_new_repo(
                &store,
                &client,
                &name,
                description.as_deref(),
            ))?;
            println!(
                "Connected private repository {}/{} (branch: {})",
                res.info.owner, res.info.name, res.branch
            );
            println!("URL: {}", res.info.html_url);
            print_push_outcome(&res.push);
            Ok(())
        }
        SyncCommand::Connect { repo, branch } => {
            let (owner, name) = parse_repo_slug(&repo)?;
            let client = github_client(args.token.as_deref())?;
            let store = open_or_create_store(&db_path)?;
            let probe = job::runtime()?.block_on(connect_existing_repo(
                &store,
                &client,
                owner,
                name,
                branch.as_deref(),
            ))?;
            println!(
                "Linked {}/{} (branch: {}, private: true)",
                probe.info.owner, probe.info.name, probe.branch
            );
            println!("URL: {}", probe.info.html_url);
            match probe.kind {
                RepoKind::Empty => {
                    println!("Remote status: empty repository. Run `ez sync push` to back up this device.");
                }
                RepoKind::GliideRepo => {
                    println!(
                        "Remote status: existing gliide data repo{}.",
                        probe
                            .head_sha
                            .as_deref()
                            .map(|s| format!(" (HEAD {})", short_sha(s)))
                            .unwrap_or_default()
                    );
                    println!(
                        "Next: run `ez sync pull` to restore onto this device, or `ez sync now` to two-way sync."
                    );
                }
                RepoKind::OtherFiles => {
                    println!(
                        "Warning: remote repository already contains non-gliide files. Inspect it before pushing or pulling."
                    );
                }
            }
            Ok(())
        }
        SyncCommand::Push { message } => {
            let client = github_client(args.token.as_deref())?;
            let store = open_existing_store(&db_path)?;
            let msg = message.unwrap_or_else(default_commit_message);
            let outcome = job::runtime()?.block_on(push_backup(&store, &client, &msg))?;
            print_push_outcome(&outcome);
            Ok(())
        }
        SyncCommand::Pull { mode } => {
            let client = github_client(args.token.as_deref())?;
            let db_existed = db_path.exists();
            let store = open_or_create_store(&db_path)?;
            let import_mode = ImportMode::from(mode);

            if db_existed
                && import_mode == ImportMode::Replace
                && let Some(state) = load_sync_state(store.conn())?
                && state.remote_head_sha.is_none()
            {
                let bak = backup_sqlite(&db_path)?;
                println!("Saved pre-restore local backup: {}", bak.display());
            }

            let outcome = job::runtime()?.block_on(pull_restore(&store, &client, import_mode))?;
            match outcome {
                PullOutcome::UpToDate => println!("Already up to date."),
                PullOutcome::EmptyRemote => println!("Remote repository has no commits yet."),
                PullOutcome::Applied {
                    commit_sha,
                    blobs_downloaded,
                    report,
                } => {
                    ensure_local_settings(&store)?;
                    println!(
                        "Pulled {} ({} blob{} downloaded).",
                        short_sha(&commit_sha),
                        blobs_downloaded,
                        plural(blobs_downloaded)
                    );
                    print_import_report(&report);
                }
            }
            Ok(())
        }
        SyncCommand::Now {
            message,
            resolutions,
            choose,
        } => {
            let client = github_client(args.token.as_deref())?;
            let store = open_or_create_store(&db_path)?;
            let msg = message.unwrap_or_else(default_commit_message);
            let mut map = BTreeMap::new();
            for spec in &resolutions {
                let (path, choice) = parse_resolution(spec)?;
                map.insert(path, choice);
            }

            let rt = job::runtime()?;
            let mut outcome = rt.block_on(sync_now(&store, &client, &map, &msg))?;
            if let (SyncOutcome::NeedsResolution { conflicts, .. }, Some(bulk)) = (&outcome, choose)
            {
                let bulk_choice = ConflictChoice::from(bulk);
                for c in conflicts {
                    if bulk_choice == ConflictChoice::KeepBoth && !c.supports_keep_both {
                        bail!(
                            "conflict on `{}` does not support `--choose both`; resolve it explicitly with `--resolve {}=local` or `--resolve {}=remote`",
                            c.path,
                            c.path,
                            c.path
                        );
                    }
                    map.entry(c.path.clone()).or_insert(bulk_choice);
                }
                outcome = rt.block_on(sync_now(&store, &client, &map, &msg))?;
            }

            match outcome {
                SyncOutcome::UpToDate => println!("Already up to date."),
                SyncOutcome::Pulled {
                    commit_sha,
                    blobs_downloaded,
                    report,
                } => {
                    ensure_local_settings(&store)?;
                    println!(
                        "Pulled {} ({} blob{} downloaded).",
                        short_sha(&commit_sha),
                        blobs_downloaded,
                        plural(blobs_downloaded)
                    );
                    print_import_report(&report);
                }
                SyncOutcome::Pushed {
                    commit_sha,
                    blobs_uploaded,
                    files_deleted,
                } => {
                    println!(
                        "Pushed {} ({} file{} uploaded, {} deleted).",
                        short_sha(&commit_sha),
                        blobs_uploaded,
                        plural(blobs_uploaded),
                        files_deleted
                    );
                }
                SyncOutcome::MergedAndPushed {
                    commit_sha,
                    blobs_downloaded,
                    blobs_uploaded,
                    files_deleted,
                    auto_merged,
                    report,
                } => {
                    ensure_local_settings(&store)?;
                    println!(
                        "Merged and pushed {} ({} downloaded, {} uploaded, {} deleted).",
                        short_sha(&commit_sha),
                        blobs_downloaded,
                        blobs_uploaded,
                        files_deleted
                    );
                    if !auto_merged.is_empty() {
                        println!("Auto-merged: {}", auto_merged.join(", "));
                    }
                    print_import_report(&report);
                }
                SyncOutcome::NeedsResolution {
                    remote_commit_sha,
                    conflicts,
                    auto_merged,
                } => {
                    println!(
                        "Sync paused against remote {} — {} conflict{} need resolution:",
                        short_sha(&remote_commit_sha),
                        conflicts.len(),
                        plural(conflicts.len())
                    );
                    if !auto_merged.is_empty() {
                        println!("Auto-merged cleanly: {}", auto_merged.join(", "));
                    }
                    for c in &conflicts {
                        let both_hint = if c.supports_keep_both {
                            "|both"
                        } else {
                            ""
                        };
                        println!("  - {} — {} (options: local|remote{})", c.path, c.summary, both_hint);
                    }
                    println!(
                        "Re-run with `--resolve <path>=<local|remote|both>` (or `--choose local|remote`)."
                    );
                    bail!("sync requires conflict resolution");
                }
            }
            Ok(())
        }
    }
}

fn cmd_status(db_path: &Path) -> anyhow::Result<()> {
    println!("Store: {}", db_path.display());
    if !db_path.exists() {
        println!("Status: store does not exist yet on this device.");
        return Ok(());
    }
    let store = Store::open(db_path).with_context(|| format!("opening {}", db_path.display()))?;
    match load_sync_state(store.conn())? {
        None => println!("GitHub sync: not connected"),
        Some(s) => {
            println!("GitHub sync: {}/{} (branch: {})", s.repo_owner, s.repo_name, s.branch);
            println!(
                "Last synced commit: {}",
                s.remote_head_sha
                    .as_deref()
                    .map(short_sha)
                    .unwrap_or("none")
            );
            println!(
                "Last synced at: {}",
                s.last_synced_at.as_deref().unwrap_or("never")
            );
            println!("Dirty flag: {}", s.dirty);
        }
    }
    let snap = resume_sync::export(&store)?;
    print_snapshot_summary(&snap);
    Ok(())
}

fn cmd_export(db_path: &Path, dir: &Path) -> anyhow::Result<()> {
    let store = open_existing_store(db_path)?;
    let snap = resume_sync::export(&store)?;
    for (rel, bytes) in &snap {
        super::write(&dir.join(rel), bytes)?;
    }
    println!("Exported {} files to {}", snap.len(), dir.display());
    print_snapshot_summary(&snap);
    Ok(())
}

fn resolve_db_path(override_path: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(p) = override_path {
        return Ok(p);
    }
    if let Some(dir) = std::env::var_os("GLIIDE_DATA_DIR").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir).join(STORE_FILE));
    }
    let base = dirs::data_dir()
        .context("cannot determine platform app data directory; pass --db <path>")?;
    Ok(base.join(IDENTIFIER).join(STORE_FILE))
}

fn open_existing_store(path: &Path) -> anyhow::Result<Store> {
    if !path.exists() {
        bail!(
            "gliide store not found at {} (pass --db <path> or set GLIIDE_DATA_DIR)",
            path.display()
        );
    }
    Store::open(path).with_context(|| format!("opening {}", path.display()))
}

fn open_or_create_store(path: &Path) -> anyhow::Result<Store> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    Store::open(path).with_context(|| format!("opening {}", path.display()))
}

fn github_client(explicit_token: Option<&str>) -> anyhow::Result<GitHubClient> {
    let token = resolve_github_token(explicit_token)?;
    GitHubClient::new(token).context("creating GitHub API client")
}

fn resolve_github_token(explicit: Option<&str>) -> anyhow::Result<String> {
    if let Some(tok) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(tok.to_owned());
    }
    for var in ["GITHUB_TOKEN", "GH_TOKEN"] {
        if let Ok(tok) = std::env::var(var) {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_owned());
            }
        }
    }
    if let Ok(out) = Command::new("gh").args(["auth", "token"]).output()
        && out.status.success()
    {
        let tok = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !tok.is_empty() {
            return Ok(tok);
        }
    }
    bail!(
        "no GitHub token found: run `gh auth login`, set GITHUB_TOKEN / GH_TOKEN, or pass --token"
    )
}

fn parse_repo_slug(slug: &str) -> anyhow::Result<(&str, &str)> {
    let trimmed = slug.trim().trim_end_matches(".git");
    let stripped = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("git@github.com:"))
        .unwrap_or(trimmed);
    let mut parts = stripped.split('/');
    let owner = parts.next().unwrap_or("");
    let name = parts.next().unwrap_or("");
    if owner.is_empty() || name.is_empty() || parts.next().is_some() {
        bail!("expected repository as `owner/repo` (got `{slug}`)");
    }
    Ok((owner, name))
}

fn parse_resolution(spec: &str) -> anyhow::Result<(String, ConflictChoice)> {
    let Some((path, choice_raw)) = spec.rsplit_once('=') else {
        bail!("expected `--resolve <path>=<local|remote|both>` (got `{spec}`)");
    };
    let path = path.trim();
    if path.is_empty() {
        bail!("empty path in `--resolve {spec}`");
    }
    let choice = match choice_raw.trim().to_ascii_lowercase().as_str() {
        "local" | "keep_local" => ConflictChoice::KeepLocal,
        "remote" | "keep_remote" => ConflictChoice::KeepRemote,
        "both" | "keep_both" => ConflictChoice::KeepBoth,
        other => bail!("invalid conflict choice `{other}` (use `local`, `remote`, or `both`)"),
    };
    Ok((path.to_owned(), choice))
}

fn default_commit_message() -> String {
    format!("sync: backup gliide data ({})", std::env::consts::OS)
}

fn default_export_dir() -> PathBuf {
    dirs::document_dir()
        .map(|d| d.join("Resumes"))
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents").join("Resumes")))
        .unwrap_or_else(|| PathBuf::from("Resumes"))
}

/// Ensures restored portable settings carry a valid machine-local `exportDir`, so a fresh gliide install
/// (including v0.14.0) can load `Settings` without failing on a missing `exportDir` field.
fn ensure_local_settings(store: &Store) -> anyhow::Result<()> {
    let Some(mut val) = store.setting::<serde_json::Value>("settings")? else {
        return Ok(());
    };
    let Some(obj) = val.as_object_mut() else {
        return Ok(());
    };
    let missing_export_dir = !matches!(
        obj.get("exportDir"),
        Some(serde_json::Value::String(s)) if !s.trim().is_empty()
    );
    if missing_export_dir {
        obj.insert(
            "exportDir".to_owned(),
            serde_json::Value::String(default_export_dir().display().to_string()),
        );
        store.put_setting("settings", &val)?;
    }
    Ok(())
}

fn backup_sqlite(db_path: &Path) -> anyhow::Result<PathBuf> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let file_name = db_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(STORE_FILE);
    let backup = db_path.with_file_name(format!("{file_name}.pre-pull-{ts}.bak"));
    std::fs::copy(db_path, &backup)
        .with_context(|| format!("backing up {} to {}", db_path.display(), backup.display()))?;
    Ok(backup)
}

fn short_sha(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn print_push_outcome(outcome: &PushOutcome) {
    match outcome {
        PushOutcome::UpToDate => println!("Already up to date."),
        PushOutcome::Pushed {
            commit_sha,
            blobs_uploaded,
            files_deleted,
        } => {
            println!(
                "Pushed {} ({} file{} uploaded, {} deleted).",
                short_sha(commit_sha),
                blobs_uploaded,
                plural(*blobs_uploaded),
                files_deleted
            );
        }
    }
}

fn print_import_report(r: &ImportReport) {
    println!(
        "Restored: bank={}, masters={}, stories={}, applications={}, rounds={}, preps={}, debriefs={}, postings={}, requirements={}, analyses={}, logos={}, practice={}, dig_answers={}, revisions={}",
        if r.has_bank { "yes" } else { "no" },
        r.masters,
        r.stories,
        r.applications,
        r.rounds,
        r.preps,
        r.debriefs,
        r.postings,
        r.requirements,
        r.analyses,
        r.logos,
        r.practice,
        r.dig_answers,
        r.historical_revisions
    );
}

fn print_snapshot_summary(snap: &RepoSnapshot) {
    let has_bank = snap.contains_key("bank.json");
    let has_settings = snap.contains_key("settings.json");
    let count_prefix = |prefix: &str| snap.keys().filter(|k| k.starts_with(prefix)).count();
    let logo_files = snap
        .keys()
        .filter(|k| k.starts_with("logos/") && k.as_str() != "logos/index.json")
        .count();
    println!(
        "Portable snapshot ({} files): bank={}, settings={}, masters={}, stories={}, applications={}, postings={}, analyses={}, logos={}, practice={}, digs={}, revisions={}",
        snap.len(),
        if has_bank { "yes" } else { "no" },
        if has_settings { "yes" } else { "no" },
        count_prefix("masters/"),
        count_prefix("stories/"),
        count_prefix("applications/"),
        count_prefix("postings/"),
        count_prefix("analyses/"),
        logo_files,
        count_prefix("practice/"),
        count_prefix("digs/"),
        count_prefix("revisions/"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_repo_slugs_and_urls() {
        assert_eq!(parse_repo_slug("bubb4rd/gliide-data").unwrap(), ("bubb4rd", "gliide-data"));
        assert_eq!(
            parse_repo_slug("https://github.com/bubb4rd/gliide-data.git").unwrap(),
            ("bubb4rd", "gliide-data")
        );
        assert_eq!(
            parse_repo_slug("git@github.com:bubb4rd/gliide-data.git").unwrap(),
            ("bubb4rd", "gliide-data")
        );
        assert!(parse_repo_slug("gliide-data").is_err());
        assert!(parse_repo_slug("a/b/c").is_err());
    }

    #[test]
    fn parses_conflict_resolutions() {
        assert_eq!(
            parse_resolution("bank.json=local").unwrap(),
            ("bank.json".to_owned(), ConflictChoice::KeepLocal)
        );
        assert_eq!(
            parse_resolution("stories/s1.json=both").unwrap(),
            ("stories/s1.json".to_owned(), ConflictChoice::KeepBoth)
        );
        assert!(parse_resolution("bank.json").is_err());
        assert!(parse_resolution("bank.json=neither").is_err());
    }

    #[test]
    fn ensure_local_settings_fills_missing_export_dir_without_overwriting_existing() {
        let store = Store::open_in_memory().unwrap();
        store
            .put_setting("settings", &serde_json::json!({ "theme": "dark" }))
            .unwrap();
        ensure_local_settings(&store).unwrap();
        let after: serde_json::Value = store.setting("settings").unwrap().unwrap();
        assert_eq!(after["theme"], "dark");
        let export_dir = after["exportDir"].as_str().unwrap();
        assert!(!export_dir.is_empty());

        // Existing custom exportDir must not be overwritten.
        store
            .put_setting(
                "settings",
                &serde_json::json!({ "theme": "light", "exportDir": "/custom/Resumes" }),
            )
            .unwrap();
        ensure_local_settings(&store).unwrap();
        let kept: serde_json::Value = store.setting("settings").unwrap().unwrap();
        assert_eq!(kept["exportDir"], "/custom/Resumes");
    }

    #[test]
    fn offline_export_writes_canonical_files() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("gliide.sqlite");
        let _store = Store::open(&db).unwrap();
        let out = tmp.path().join("snapshot");
        cmd_export(&db, &out).unwrap();
        assert!(out.join("gliide.json").exists());
        assert!(out.join("README.md").exists());
    }
}
