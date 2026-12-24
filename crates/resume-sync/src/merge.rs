//! Pure, deterministic three-way merge engine for gliide snapshots (`docs/github-sync.md`, S3).
//!
//! Operates on `(base, local, remote)` [`RepoSnapshot`]s with zero I/O:
//! - File-level three-way merge (cleanly handles additions, edits, deletions, and edit-over-delete).
//! - Structural merge for `bank.json` (by section/entry/bullet/fact/group ID), `applications/<id>.json`
//!   (`status_changes` union, `rounds`/`live_runs`/`practice` by ID, scalar LWW), `stories/<id>.json`, and
//!   `settings.json` (by key).
//! - Typed [`Conflict`] descriptors and [`apply_resolutions`] (including `KeepBoth` saving conflicting bullet
//!   wording as a `variant` and conflicting stories as a copy).

use std::collections::{BTreeMap, BTreeSet};

use resume_core::bank::{Bank, BankBullet, BankEntry, BankGroup, BankSection, Fact};
use resume_core::story::Story;
use resume_store::LogoSource;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::format::{FORMAT_VERSION, LogoIndex, LogoMeta, Manifest, to_canonical_json};
use crate::{RepoSnapshot, SyncError};

/// A file whose concurrent local and remote edits could not be merged automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub path: String,
    pub summary: String,
    pub base_bytes: Option<Vec<u8>>,
    pub local_bytes: Vec<u8>,
    pub remote_bytes: Vec<u8>,
    /// True for `bank.json` (conflicting bullet wordings kept as variants) and `stories/<id>.json` (remote kept as a
    /// separate copy).
    pub supports_keep_both: bool,
}

/// How the user chooses to resolve a [`Conflict`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictChoice {
    KeepLocal,
    KeepRemote,
    KeepBoth,
}

/// Output of [`three_way_merge`].
#[derive(Debug, Clone)]
pub struct MergeResult {
    pub merged: RepoSnapshot,
    pub conflicts: Vec<Conflict>,
    pub auto_merged_paths: Vec<String>,
}

/// Performs a deterministic three-way merge of `(base, local, remote)` snapshots.
pub fn three_way_merge(
    base: &RepoSnapshot,
    local: &RepoSnapshot,
    remote: &RepoSnapshot,
) -> Result<MergeResult, SyncError> {
    let mut all_paths = BTreeSet::new();
    all_paths.extend(base.keys().cloned());
    all_paths.extend(local.keys().cloned());
    all_paths.extend(remote.keys().cloned());

    let mut merged = RepoSnapshot::new();
    let mut conflicts = Vec::new();
    let mut auto_merged_paths = Vec::new();
    let mut saw_logos = false;

    for path in all_paths {
        if path.starts_with("logos/") {
            saw_logos = true;
            continue;
        }
        let b = base.get(&path);
        let l = local.get(&path);
        let r = remote.get(&path);

        match (b, l, r) {
            // Identical on both sides (converged, unchanged, or both deleted).
            (_, Some(lv), Some(rv)) if lv == rv => {
                merged.insert(path, lv.clone());
            }
            (_, None, None) => {}

            // Unchanged on one side, edited on the other.
            (Some(bv), Some(lv), Some(rv)) if lv == bv => {
                merged.insert(path, rv.clone());
            }
            (Some(bv), Some(lv), Some(rv)) if rv == bv => {
                merged.insert(path, lv.clone());
            }

            // Added on only one side.
            (None, Some(lv), None) => {
                merged.insert(path, lv.clone());
            }
            (None, None, Some(rv)) => {
                merged.insert(path, rv.clone());
            }

            // Deleted on one side, unchanged on the other -> delete.
            (Some(bv), None, Some(rv)) if rv == bv => {}
            (Some(bv), Some(lv), None) if lv == bv => {}

            // Deleted on one side, edited on the other -> edit wins over delete.
            (Some(_), Some(lv), None) => {
                merged.insert(path.clone(), lv.clone());
                auto_merged_paths.push(path);
            }
            (Some(_), None, Some(rv)) => {
                merged.insert(path.clone(), rv.clone());
                auto_merged_paths.push(path);
            }

            // Both sides changed (or added) the same path with different bytes.
            (bv, Some(lv), Some(rv)) => {
                match merge_divergent_file(&path, bv.map(Vec::as_slice), lv, rv)? {
                    FileMerge::Merged(bytes) => {
                        merged.insert(path.clone(), bytes);
                        auto_merged_paths.push(path);
                    }
                    FileMerge::Conflict {
                        summary,
                        supports_keep_both,
                    } => {
                        conflicts.push(Conflict {
                            path,
                            summary,
                            base_bytes: bv.cloned(),
                            local_bytes: lv.clone(),
                            remote_bytes: rv.clone(),
                            supports_keep_both,
                        });
                    }
                }
            }
        }
    }

    if saw_logos {
        merge_logos_bundle(base, local, remote, &mut merged, &mut auto_merged_paths)?;
    }

    Ok(MergeResult {
        merged,
        conflicts,
        auto_merged_paths,
    })
}

/// Applies user-supplied [`ConflictChoice`]s to a [`MergeResult`], producing a conflict-free [`RepoSnapshot`].
pub fn apply_resolutions(
    mut merge: MergeResult,
    choices: &BTreeMap<String, ConflictChoice>,
) -> Result<RepoSnapshot, SyncError> {
    for conflict in merge.conflicts {
        let Some(&choice) = choices.get(&conflict.path) else {
            return Err(SyncError::Validation {
                path: conflict.path,
                message: "missing conflict resolution".into(),
            });
        };
        match choice {
            ConflictChoice::KeepLocal => {
                merge.merged.insert(conflict.path, conflict.local_bytes);
            }
            ConflictChoice::KeepRemote => {
                merge.merged.insert(conflict.path, conflict.remote_bytes);
            }
            ConflictChoice::KeepBoth => {
                apply_keep_both(&mut merge.merged, &conflict)?;
            }
        }
    }
    Ok(merge.merged)
}

fn apply_keep_both(merged: &mut RepoSnapshot, conflict: &Conflict) -> Result<(), SyncError> {
    if conflict.path == "bank.json" {
        let base_bank: Option<Bank> = conflict
            .base_bytes
            .as_deref()
            .map(serde_json::from_slice)
            .transpose()?;
        let local_bank: Bank = serde_json::from_slice(&conflict.local_bytes)?;
        let remote_bank: Bank = serde_json::from_slice(&conflict.remote_bytes)?;
        let combined = merge_bank_keep_both(base_bank.as_ref(), &local_bank, &remote_bank);
        merged.insert(conflict.path.clone(), to_canonical_json(&combined)?);
        return Ok(());
    }

    if conflict.path.starts_with("stories/") && conflict.path.ends_with(".json") {
        let local_story: Story = serde_json::from_slice(&conflict.local_bytes)?;
        let mut remote_story: Story = serde_json::from_slice(&conflict.remote_bytes)?;
        let copy_id = unique_story_copy_id(&remote_story.id, merged);
        remote_story.id = copy_id.clone();
        if !remote_story.title.ends_with("(GitHub copy)") {
            remote_story.title = format!("{} (GitHub copy)", remote_story.title);
        }
        merged.insert(conflict.path.clone(), to_canonical_json(&local_story)?);
        merged.insert(
            format!("stories/{copy_id}.json"),
            to_canonical_json(&remote_story)?,
        );
        return Ok(());
    }

    // Fallback for file types that don't support structural KeepBoth: keep local.
    merged.insert(conflict.path.clone(), conflict.local_bytes.clone());
    Ok(())
}

fn unique_story_copy_id(base_id: &str, snap: &RepoSnapshot) -> String {
    let first = format!("{base_id}-conflict");
    if !snap.contains_key(&format!("stories/{first}.json")) {
        return first;
    }
    let mut n = 2u32;
    loop {
        let candidate = format!("{base_id}-conflict-{n}");
        if !snap.contains_key(&format!("stories/{candidate}.json")) {
            return candidate;
        }
        n += 1;
    }
}

enum FileMerge {
    Merged(Vec<u8>),
    Conflict {
        summary: String,
        supports_keep_both: bool,
    },
}

fn merge_divergent_file(
    path: &str,
    base: Option<&[u8]>,
    local: &[u8],
    remote: &[u8],
) -> Result<FileMerge, SyncError> {
    if path == "README.md" {
        return Ok(FileMerge::Merged(local.to_vec()));
    }
    if path == "gliide.json" {
        let lm: Manifest = serde_json::from_slice(local)?;
        let rm: Manifest = serde_json::from_slice(remote)?;
        let format = lm.format.max(rm.format).min(FORMAT_VERSION);
        return Ok(FileMerge::Merged(to_canonical_json(&Manifest { format })?));
    }
    if path.starts_with("revisions/") || path.starts_with("digs/") {
        // Content-addressed or immutable records; keep local.
        return Ok(FileMerge::Merged(local.to_vec()));
    }
    if path == "bank.json" {
        return merge_bank_file(base, local, remote);
    }
    if path.starts_with("applications/") && path.ends_with(".json") {
        return merge_application_file(base, local, remote);
    }
    if path.starts_with("postings/") && path.ends_with(".json") {
        return merge_posting_file(base, local, remote);
    }
    if path.starts_with("stories/") && path.ends_with(".json") {
        return merge_story_file(base, local, remote);
    }
    if path == "settings.json" {
        return merge_settings_file(base, local, remote);
    }
    if path.starts_with("masters/") && path.ends_with(".json") {
        return Ok(FileMerge::Conflict {
            summary: format!("Both this device and GitHub changed `{path}`."),
            supports_keep_both: false,
        });
    }

    Ok(FileMerge::Conflict {
        summary: format!("Both this device and GitHub changed `{path}`."),
        supports_keep_both: false,
    })
}

// --- Structural Bank merge ---

fn merge_bank_file(
    base: Option<&[u8]>,
    local: &[u8],
    remote: &[u8],
) -> Result<FileMerge, SyncError> {
    let base_bank: Option<Bank> = base.map(serde_json::from_slice).transpose()?;
    let local_bank: Bank = serde_json::from_slice(local)?;
    let remote_bank: Bank = serde_json::from_slice(remote)?;

    let mut reasons = Vec::new();
    let merged = merge_bank(base_bank.as_ref(), &local_bank, &remote_bank, false, &mut reasons);
    if reasons.is_empty() {
        Ok(FileMerge::Merged(to_canonical_json(&merged)?))
    } else {
        Ok(FileMerge::Conflict {
            summary: reasons.join("; "),
            supports_keep_both: true,
        })
    }
}

fn merge_bank_keep_both(base: Option<&Bank>, local: &Bank, remote: &Bank) -> Bank {
    let mut ignored = Vec::new();
    merge_bank(base, local, remote, true, &mut ignored)
}

fn merge_bank(
    base: Option<&Bank>,
    local: &Bank,
    remote: &Bank,
    keep_both: bool,
    conflicts: &mut Vec<String>,
) -> Bank {
    let name = merge_scalar(
        base.map(|b| &b.name),
        &local.name,
        &remote.name,
        keep_both,
        "bank name changed on both sides",
        conflicts,
    );
    let contact = merge_scalar(
        base.map(|b| &b.contact),
        &local.contact,
        &remote.contact,
        keep_both,
        "contact info changed on both sides",
        conflicts,
    );

    let base_secs: BTreeMap<&str, &BankSection> = base
        .map(|b| b.sections.iter().map(|s| (s.id.as_str(), s)).collect())
        .unwrap_or_default();
    let local_secs: BTreeMap<&str, &BankSection> =
        local.sections.iter().map(|s| (s.id.as_str(), s)).collect();
    let remote_secs: BTreeMap<&str, &BankSection> =
        remote.sections.iter().map(|s| (s.id.as_str(), s)).collect();

    let sec_ids = ordered_id_union(
        local.sections.iter().map(|s| s.id.as_str()),
        remote.sections.iter().map(|s| s.id.as_str()),
    );

    let mut sections = Vec::new();
    for id in sec_ids {
        let bs = base_secs.get(id).copied();
        let ls = local_secs.get(id).copied();
        let rs = remote_secs.get(id).copied();
        if let Some(sec) = merge_item_3way(bs, ls, rs, |b, l, r| {
            merge_section(b, l, r, keep_both, conflicts)
        }) {
            sections.push(sec);
        }
    }

    Bank {
        schema: local.schema.max(remote.schema),
        name,
        contact,
        sections,
    }
}

fn merge_section(
    base: Option<&BankSection>,
    local: &BankSection,
    remote: &BankSection,
    keep_both: bool,
    conflicts: &mut Vec<String>,
) -> BankSection {
    let title = merge_scalar(
        base.map(|s| &s.title),
        &local.title,
        &remote.title,
        keep_both,
        &format!("section `{}` title changed on both sides", local.id),
        conflicts,
    );
    let kind = merge_scalar(
        base.map(|s| &s.kind),
        &local.kind,
        &remote.kind,
        keep_both,
        &format!("section `{}` kind changed on both sides", local.id),
        conflicts,
    );

    // Entries by id.
    let base_entries: BTreeMap<&str, &BankEntry> = base
        .map(|s| s.entries.iter().map(|e| (e.id.as_str(), e)).collect())
        .unwrap_or_default();
    let local_entries: BTreeMap<&str, &BankEntry> =
        local.entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let remote_entries: BTreeMap<&str, &BankEntry> =
        remote.entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let entry_ids = ordered_id_union(
        local.entries.iter().map(|e| e.id.as_str()),
        remote.entries.iter().map(|e| e.id.as_str()),
    );
    let mut entries = Vec::new();
    for id in entry_ids {
        if let Some(e) = merge_item_3way(
            base_entries.get(id).copied(),
            local_entries.get(id).copied(),
            remote_entries.get(id).copied(),
            |b, l, r| merge_entry(b, l, r, keep_both, conflicts),
        ) {
            entries.push(e);
        }
    }

    // Skill groups by id.
    let base_groups: BTreeMap<&str, &BankGroup> = base
        .map(|s| s.groups.iter().map(|g| (g.id.as_str(), g)).collect())
        .unwrap_or_default();
    let local_groups: BTreeMap<&str, &BankGroup> =
        local.groups.iter().map(|g| (g.id.as_str(), g)).collect();
    let remote_groups: BTreeMap<&str, &BankGroup> =
        remote.groups.iter().map(|g| (g.id.as_str(), g)).collect();
    let group_ids = ordered_id_union(
        local.groups.iter().map(|g| g.id.as_str()),
        remote.groups.iter().map(|g| g.id.as_str()),
    );
    let mut groups = Vec::new();
    for id in group_ids {
        if let Some(g) = merge_item_3way(
            base_groups.get(id).copied(),
            local_groups.get(id).copied(),
            remote_groups.get(id).copied(),
            |b, l, r| merge_group(b, l, r, keep_both, conflicts),
        ) {
            groups.push(g);
        }
    }

    BankSection {
        id: local.id.clone(),
        kind,
        title,
        entries,
        groups,
    }
}

fn merge_group(
    base: Option<&BankGroup>,
    local: &BankGroup,
    remote: &BankGroup,
    keep_both: bool,
    conflicts: &mut Vec<String>,
) -> BankGroup {
    let label = merge_scalar(
        base.map(|g| &g.label),
        &local.label,
        &remote.label,
        keep_both,
        &format!("skills group `{}` label changed on both sides", local.id),
        conflicts,
    );
    let items = merge_string_set(
        base.map(|g| g.items.as_slice()),
        &local.items,
        &remote.items,
    );
    BankGroup {
        id: local.id.clone(),
        label,
        items,
    }
}

fn merge_entry(
    base: Option<&BankEntry>,
    local: &BankEntry,
    remote: &BankEntry,
    keep_both: bool,
    conflicts: &mut Vec<String>,
) -> BankEntry {
    let id = &local.id;
    let name = merge_scalar(
        base.map(|e| &e.name),
        &local.name,
        &remote.name,
        keep_both,
        &format!("entry `{id}` name changed on both sides"),
        conflicts,
    );
    let url = merge_scalar(
        base.map(|e| &e.url),
        &local.url,
        &remote.url,
        keep_both,
        &format!("entry `{id}` url changed on both sides"),
        conflicts,
    );
    let place = merge_scalar(
        base.map(|e| &e.place),
        &local.place,
        &remote.place,
        keep_both,
        &format!("entry `{id}` place changed on both sides"),
        conflicts,
    );
    let dates = merge_scalar(
        base.map(|e| &e.dates),
        &local.dates,
        &remote.dates,
        keep_both,
        &format!("entry `{id}` dates changed on both sides"),
        conflicts,
    );
    let start = merge_scalar(
        base.map(|e| &e.start),
        &local.start,
        &remote.start,
        keep_both,
        &format!("entry `{id}` start date changed on both sides"),
        conflicts,
    );
    let end = merge_scalar(
        base.map(|e| &e.end),
        &local.end,
        &remote.end,
        keep_both,
        &format!("entry `{id}` end date changed on both sides"),
        conflicts,
    );
    let subtitle = merge_scalar(
        base.map(|e| &e.subtitle),
        &local.subtitle,
        &remote.subtitle,
        keep_both,
        &format!("entry `{id}` subtitle changed on both sides"),
        conflicts,
    );
    let tags = merge_string_set(
        base.map(|e| e.tags.as_slice()),
        &local.tags,
        &remote.tags,
    );
    let notes = merge_scalar(
        base.map(|e| &e.notes),
        &local.notes,
        &remote.notes,
        keep_both,
        &format!("entry `{id}` notes changed on both sides"),
        conflicts,
    );

    // Bullets by id.
    let base_bullets: BTreeMap<&str, &BankBullet> = base
        .map(|e| e.bullets.iter().map(|b| (b.id.as_str(), b)).collect())
        .unwrap_or_default();
    let local_bullets: BTreeMap<&str, &BankBullet> =
        local.bullets.iter().map(|b| (b.id.as_str(), b)).collect();
    let remote_bullets: BTreeMap<&str, &BankBullet> =
        remote.bullets.iter().map(|b| (b.id.as_str(), b)).collect();
    let bullet_ids = ordered_id_union(
        local.bullets.iter().map(|b| b.id.as_str()),
        remote.bullets.iter().map(|b| b.id.as_str()),
    );
    let mut bullets = Vec::new();
    for bid in bullet_ids {
        if let Some(b) = merge_item_3way(
            base_bullets.get(bid).copied(),
            local_bullets.get(bid).copied(),
            remote_bullets.get(bid).copied(),
            |b, l, r| merge_bullet(b, l, r, keep_both, conflicts),
        ) {
            bullets.push(b);
        }
    }

    // Facts by id.
    let base_facts: BTreeMap<&str, &Fact> = base
        .map(|e| e.facts.iter().map(|f| (f.id.as_str(), f)).collect())
        .unwrap_or_default();
    let local_facts: BTreeMap<&str, &Fact> =
        local.facts.iter().map(|f| (f.id.as_str(), f)).collect();
    let remote_facts: BTreeMap<&str, &Fact> =
        remote.facts.iter().map(|f| (f.id.as_str(), f)).collect();
    let fact_ids = ordered_id_union(
        local.facts.iter().map(|f| f.id.as_str()),
        remote.facts.iter().map(|f| f.id.as_str()),
    );
    let mut facts = Vec::new();
    for fid in fact_ids {
        if let Some(f) = merge_item_3way(
            base_facts.get(fid).copied(),
            local_facts.get(fid).copied(),
            remote_facts.get(fid).copied(),
            |b, l, r| {
                let text = merge_scalar(
                    b.map(|x| &x.text),
                    &l.text,
                    &r.text,
                    keep_both,
                    &format!("fact `{fid}` text changed on both sides"),
                    conflicts,
                );
                let skills = merge_string_set(
                    b.map(|x| x.skills.as_slice()),
                    &l.skills,
                    &r.skills,
                );
                Fact {
                    id: l.id.clone(),
                    text,
                    skills,
                    source: l.source.clone(),
                }
            },
        ) {
            facts.push(f);
        }
    }

    BankEntry {
        id: local.id.clone(),
        name,
        url,
        place,
        dates,
        start,
        end,
        subtitle,
        tags,
        notes,
        bullets,
        facts,
    }
}

fn merge_bullet(
    base: Option<&BankBullet>,
    local: &BankBullet,
    remote: &BankBullet,
    keep_both: bool,
    conflicts: &mut Vec<String>,
) -> BankBullet {
    let mut variants = merge_string_set(
        base.map(|b| b.variants.as_slice()),
        &local.variants,
        &remote.variants,
    );
    let skills = merge_string_set(
        base.map(|b| b.skills.as_slice()),
        &local.skills,
        &remote.skills,
    );

    let text = if local.text == remote.text {
        local.text.clone()
    } else if base.is_some_and(|b| b.text == local.text) {
        remote.text.clone()
    } else if base.is_some_and(|b| b.text == remote.text) {
        local.text.clone()
    } else if keep_both {
        // Keep local wording as primary `text`, and preserve remote wording as a `variant` so nothing is lost.
        if !variants.contains(&remote.text) {
            variants.push(remote.text.clone());
        }
        local.text.clone()
    } else {
        conflicts.push(format!("bullet `{}` text changed on both sides", local.id));
        local.text.clone()
    };

    BankBullet {
        id: local.id.clone(),
        text,
        variants,
        skills,
    }
}

// --- Structural Application bundle merge ---

fn merge_application_file(
    base: Option<&[u8]>,
    local: &[u8],
    remote: &[u8],
) -> Result<FileMerge, SyncError> {
    let b: Option<Value> = base.map(serde_json::from_slice).transpose()?;
    let l: Value = serde_json::from_slice(local)?;
    let r: Value = serde_json::from_slice(remote)?;
    let (Some(lo), Some(ro)) = (l.as_object(), r.as_object()) else {
        return Ok(FileMerge::Conflict {
            summary: "application JSON is not an object".into(),
            supports_keep_both: false,
        });
    };
    let bo = b.as_ref().and_then(Value::as_object);

    let local_ts = lo.get("updated_at").and_then(Value::as_str).unwrap_or("");
    let remote_ts = ro.get("updated_at").and_then(Value::as_str).unwrap_or("");
    let prefer_remote = remote_ts > local_ts;

    let mut out = Map::new();
    let mut keys = BTreeSet::new();
    keys.extend(lo.keys().cloned());
    keys.extend(ro.keys().cloned());

    for key in keys {
        let bv = bo.and_then(|m| m.get(&key));
        let lv = lo.get(&key);
        let rv = ro.get(&key);

        if key == "status_changes" {
            let merged = union_status_changes(lv, rv);
            if !merged.is_empty() {
                out.insert(key, Value::Array(merged));
            }
            continue;
        }
        if key == "rounds" {
            let merged = merge_rounds_array(bv, lv, rv);
            if !merged.is_empty() {
                out.insert(key, Value::Array(merged));
            }
            continue;
        }
        if key == "notes" {
            let merged_val = match (bv, lv, rv) {
                (_, Some(l), Some(r)) if l == r => l.clone(),
                (Some(b), Some(l), Some(r)) if l == b => r.clone(),
                (Some(b), Some(l), Some(r)) if r == b => l.clone(),
                (_, Some(l), None) => l.clone(),
                (_, None, Some(r)) => r.clone(),
                (_, Some(l), Some(r)) => {
                    let ls = l.as_str().unwrap_or("");
                    let rs = r.as_str().unwrap_or("");
                    if ls.is_empty() {
                        r.clone()
                    } else if rs.is_empty() {
                        l.clone()
                    } else {
                        return Ok(FileMerge::Conflict {
                            summary: "application notes edited on both sides".into(),
                            supports_keep_both: false,
                        });
                    }
                }
                _ => Value::String(String::new()),
            };
            out.insert(key, merged_val);
            continue;
        }

        // Other scalar/metadata fields: 3-way merge, breaking ties by newest `updated_at`.
        let val = match (bv, lv, rv) {
            (_, Some(l), Some(r)) if l == r => Some(l.clone()),
            (Some(b), Some(l), Some(r)) if l == b => Some(r.clone()),
            (Some(b), Some(l), Some(r)) if r == b => Some(l.clone()),
            (Some(b), None, Some(r)) if r == b => None,
            (Some(b), Some(l), None) if l == b => None,
            (_, Some(l), None) => Some(l.clone()),
            (_, None, Some(r)) => Some(r.clone()),
            (_, Some(l), Some(r)) => Some(if prefer_remote { r.clone() } else { l.clone() }),
            _ => None,
        };
        if let Some(v) = val {
            out.insert(key, v);
        }
    }

    Ok(FileMerge::Merged(to_canonical_json(&Value::Object(out))?))
}

fn union_status_changes(lv: Option<&Value>, rv: Option<&Value>) -> Vec<Value> {
    let mut set: BTreeMap<(String, String), Value> = BTreeMap::new();
    for arr in [lv, rv].into_iter().flatten().filter_map(Value::as_array) {
        for item in arr {
            let at = item
                .get("at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let status = item
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            set.insert((at, status), item.clone());
        }
    }
    set.into_values().collect()
}

fn merge_rounds_array(bv: Option<&Value>, lv: Option<&Value>, rv: Option<&Value>) -> Vec<Value> {
    let index = |v: Option<&Value>| -> BTreeMap<String, Value> {
        let mut m = BTreeMap::new();
        if let Some(arr) = v.and_then(Value::as_array) {
            for item in arr {
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    m.insert(id.to_owned(), item.clone());
                }
            }
        }
        m
    };
    let bm = index(bv);
    let lm = index(lv);
    let rm = index(rv);
    let mut ids = BTreeSet::new();
    ids.extend(lm.keys().cloned());
    ids.extend(rm.keys().cloned());

    let mut out = Vec::new();
    for id in ids {
        let b = bm.get(&id);
        let l = lm.get(&id);
        let r = rm.get(&id);
        let merged = match (b, l, r) {
            (_, Some(lv), Some(rv)) if lv == rv => Some(lv.clone()),
            (Some(bv), Some(lv), Some(rv)) if lv == bv => Some(rv.clone()),
            (Some(bv), Some(lv), Some(rv)) if rv == bv => Some(lv.clone()),
            (Some(bv), None, Some(rv)) if rv == bv => None,
            (Some(bv), Some(lv), None) if lv == bv => None,
            (_, Some(lv), None) => Some(lv.clone()),
            (_, None, Some(rv)) => Some(rv.clone()),
            (_, Some(lv), Some(rv)) => Some(merge_round_object(b, lv, rv)),
            _ => None,
        };
        if let Some(v) = merged {
            out.push(v);
        }
    }
    out
}

fn merge_round_object(base: Option<&Value>, local: &Value, remote: &Value) -> Value {
    let (Some(lo), Some(ro)) = (local.as_object(), remote.as_object()) else {
        return local.clone();
    };
    let bo = base.and_then(Value::as_object);
    let lt = lo.get("updated_at").and_then(Value::as_str).unwrap_or("");
    let rt = ro.get("updated_at").and_then(Value::as_str).unwrap_or("");
    let prefer_remote = rt > lt;

    let mut out = Map::new();
    let mut keys = BTreeSet::new();
    keys.extend(lo.keys().cloned());
    keys.extend(ro.keys().cloned());
    for k in keys {
        let bv = bo.and_then(|m| m.get(&k));
        let lv = lo.get(&k);
        let rv = ro.get(&k);
        if k == "practice" || k == "live_runs" {
            let merged = merge_by_id_lww(lv, rv, if k == "practice" { "at" } else { "started_at" });
            if !merged.is_empty() {
                out.insert(k, Value::Array(merged));
            }
            continue;
        }
        if k == "preps" {
            let merged = merge_by_key_lww(lv, rv, "key", "at");
            if !merged.is_empty() {
                out.insert(k, Value::Array(merged));
            }
            continue;
        }
        let val = match (bv, lv, rv) {
            (_, Some(l), Some(r)) if l == r => Some(l.clone()),
            (Some(b), Some(l), Some(r)) if l == b => Some(r.clone()),
            (Some(b), Some(l), Some(r)) if r == b => Some(l.clone()),
            (_, Some(l), None) => Some(l.clone()),
            (_, None, Some(r)) => Some(r.clone()),
            (_, Some(l), Some(r)) => Some(if prefer_remote { r.clone() } else { l.clone() }),
            _ => None,
        };
        if let Some(v) = val {
            out.insert(k, v);
        }
    }
    Value::Object(out)
}

fn merge_by_id_lww(lv: Option<&Value>, rv: Option<&Value>, sort_key: &str) -> Vec<Value> {
    merge_by_key_lww(lv, rv, "id", sort_key)
}

fn merge_by_key_lww(
    lv: Option<&Value>,
    rv: Option<&Value>,
    id_field: &str,
    sort_key: &str,
) -> Vec<Value> {
    let mut by_id: BTreeMap<String, Value> = BTreeMap::new();
    for arr in [lv, rv].into_iter().flatten().filter_map(Value::as_array) {
        for item in arr {
            if let Some(id) = item.get(id_field).and_then(Value::as_str) {
                match by_id.get(id) {
                    Some(prev) => {
                        let pt = prev.get(sort_key).and_then(Value::as_str).unwrap_or("");
                        let nt = item.get(sort_key).and_then(Value::as_str).unwrap_or("");
                        if nt >= pt {
                            by_id.insert(id.to_owned(), item.clone());
                        }
                    }
                    None => {
                        by_id.insert(id.to_owned(), item.clone());
                    }
                }
            }
        }
    }
    let mut vals: Vec<Value> = by_id.into_values().collect();
    vals.sort_by(|a, b| {
        let ka = (
            a.get(sort_key).and_then(Value::as_str).unwrap_or(""),
            a.get(id_field).and_then(Value::as_str).unwrap_or(""),
        );
        let kb = (
            b.get(sort_key).and_then(Value::as_str).unwrap_or(""),
            b.get(id_field).and_then(Value::as_str).unwrap_or(""),
        );
        ka.cmp(&kb)
    });
    vals
}

// --- Structural Posting bundle merge (requirements union + LWW scalar overrides) ---

fn merge_posting_file(
    base: Option<&[u8]>,
    local: &[u8],
    remote: &[u8],
) -> Result<FileMerge, SyncError> {
    let b: Option<Value> = base.map(serde_json::from_slice).transpose()?;
    let l: Value = serde_json::from_slice(local)?;
    let r: Value = serde_json::from_slice(remote)?;
    let (Some(lo), Some(ro)) = (l.as_object(), r.as_object()) else {
        return Ok(FileMerge::Conflict {
            summary: "posting JSON is not an object".into(),
            supports_keep_both: false,
        });
    };
    let bo = b.as_ref().and_then(Value::as_object);
    let local_ts = lo.get("updated_at").and_then(Value::as_str).unwrap_or("");
    let remote_ts = ro.get("updated_at").and_then(Value::as_str).unwrap_or("");
    let prefer_remote = remote_ts > local_ts;

    let mut out = Map::new();
    let mut keys = BTreeSet::new();
    keys.extend(lo.keys().cloned());
    keys.extend(ro.keys().cloned());

    for key in keys {
        let bv = bo.and_then(|m| m.get(&key));
        let lv = lo.get(&key);
        let rv = ro.get(&key);
        if key == "requirements" {
            let merged = merge_requirements_array(lv, rv);
            if !merged.is_empty() {
                out.insert(key, Value::Array(merged));
            }
            continue;
        }
        let val = match (bv, lv, rv) {
            (_, Some(l), Some(r)) if l == r => Some(l.clone()),
            (Some(b), Some(l), Some(r)) if l == b => Some(r.clone()),
            (Some(b), Some(l), Some(r)) if r == b => Some(l.clone()),
            (Some(b), None, Some(r)) if r == b => None,
            (Some(b), Some(l), None) if l == b => None,
            (_, Some(l), None) => Some(l.clone()),
            (_, None, Some(r)) => Some(r.clone()),
            (_, Some(l), Some(r)) => Some(if prefer_remote { r.clone() } else { l.clone() }),
            _ => None,
        };
        if let Some(v) = val {
            out.insert(key, v);
        }
    }

    Ok(FileMerge::Merged(to_canonical_json(&Value::Object(out))?))
}

fn merge_requirements_array(lv: Option<&Value>, rv: Option<&Value>) -> Vec<Value> {
    let mut by_km: BTreeMap<(String, String), Value> = BTreeMap::new();
    for arr in [lv, rv].into_iter().flatten().filter_map(Value::as_array) {
        for item in arr {
            let key = item
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let model = item
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if key.is_empty() || model.is_empty() {
                continue;
            }
            match by_km.get(&(key.clone(), model.clone())) {
                Some(prev) => {
                    let pt = prev.get("updated_at").and_then(Value::as_str).unwrap_or("");
                    let nt = item.get("updated_at").and_then(Value::as_str).unwrap_or("");
                    if nt >= pt {
                        by_km.insert((key, model), item.clone());
                    }
                }
                None => {
                    by_km.insert((key, model), item.clone());
                }
            }
        }
    }
    let mut vals: Vec<Value> = by_km.into_values().collect();
    vals.sort_by(|a, b| {
        let ka = (
            a.get("key").and_then(Value::as_str).unwrap_or(""),
            a.get("model").and_then(Value::as_str).unwrap_or(""),
            a.get("id").and_then(Value::as_str).unwrap_or(""),
        );
        let kb = (
            b.get("key").and_then(Value::as_str).unwrap_or(""),
            b.get("model").and_then(Value::as_str).unwrap_or(""),
            b.get("id").and_then(Value::as_str).unwrap_or(""),
        );
        ka.cmp(&kb)
    });
    vals
}

// --- Cohesive logos/ three-way merge (`logos/index.json` + binary `logos/<key>.<ext>`) ---

#[derive(Clone, PartialEq, Eq)]
struct LogoSideEntry {
    meta: LogoMeta,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct LogoSide {
    logos: BTreeMap<String, LogoSideEntry>,
    removed: BTreeMap<String, String>,
}

fn read_logo_side(snap: &RepoSnapshot) -> Result<LogoSide, SyncError> {
    let Some(index_bytes) = snap.get("logos/index.json") else {
        return Ok(LogoSide::default());
    };
    let index: LogoIndex = serde_json::from_slice(index_bytes)?;
    let mut logos = BTreeMap::new();
    for (key, meta) in index.logos {
        if let Some(bytes) = snap.get(&format!("logos/{}", meta.file)) {
            logos.insert(
                key,
                LogoSideEntry {
                    meta,
                    bytes: bytes.clone(),
                },
            );
        }
    }
    Ok(LogoSide {
        logos,
        removed: index.removed,
    })
}

fn merge_logos_bundle(
    base: &RepoSnapshot,
    local: &RepoSnapshot,
    remote: &RepoSnapshot,
    merged: &mut RepoSnapshot,
    auto_merged_paths: &mut Vec<String>,
) -> Result<(), SyncError> {
    let LogoSide {
        logos: b_logos,
        removed: b_removed,
    } = read_logo_side(base)?;
    let LogoSide {
        logos: l_logos,
        removed: l_removed,
    } = read_logo_side(local)?;
    let LogoSide {
        logos: r_logos,
        removed: r_removed,
    } = read_logo_side(remote)?;

    let mut all_keys = BTreeSet::new();
    all_keys.extend(b_logos.keys().cloned());
    all_keys.extend(l_logos.keys().cloned());
    all_keys.extend(r_logos.keys().cloned());

    let mut out_index = LogoIndex::default();
    let mut diverged = false;

    for key in all_keys {
        let b = b_logos.get(&key);
        let l = l_logos.get(&key);
        let r = r_logos.get(&key);

        let chosen = match (b, l, r) {
            (_, Some(lv), Some(rv)) if lv == rv => Some(lv.clone()),
            (Some(bv), Some(lv), Some(rv)) if lv == bv => Some(rv.clone()),
            (Some(bv), Some(lv), Some(rv)) if rv == bv => Some(lv.clone()),
            (None, Some(lv), None) => Some(lv.clone()),
            (None, None, Some(rv)) => Some(rv.clone()),
            (Some(bv), None, Some(rv)) if rv == bv => None,
            (Some(bv), Some(lv), None) if lv == bv => None,
            (Some(_), Some(lv), None) => {
                diverged = true;
                Some(lv.clone())
            }
            (Some(_), None, Some(rv)) => {
                diverged = true;
                Some(rv.clone())
            }
            (_, Some(lv), Some(rv)) => {
                diverged = true;
                Some(pick_logo_winner(lv, rv))
            }
            (_, None, None) => None,
        };

        if let Some(entry) = chosen {
            let path = format!("logos/{}", entry.meta.file);
            merged.insert(path, entry.bytes);
            out_index.logos.insert(key, entry.meta);
        }
    }

    let mut all_removed = BTreeSet::new();
    all_removed.extend(b_removed.keys().cloned());
    all_removed.extend(l_removed.keys().cloned());
    all_removed.extend(r_removed.keys().cloned());

    for key in all_removed {
        let b = b_removed.get(&key);
        let l = l_removed.get(&key);
        let r = r_removed.get(&key);
        let chosen = match (b, l, r) {
            (_, Some(lv), Some(rv)) if lv == rv => Some(lv.clone()),
            (Some(bv), Some(lv), Some(rv)) if lv == bv => Some(rv.clone()),
            (Some(bv), Some(lv), Some(rv)) if rv == bv => Some(lv.clone()),
            (None, Some(lv), None) => Some(lv.clone()),
            (None, None, Some(rv)) => Some(rv.clone()),
            (Some(bv), None, Some(rv)) if rv == bv => None,
            (Some(bv), Some(lv), None) if lv == bv => None,
            (_, Some(lv), None) => Some(lv.clone()),
            (_, None, Some(rv)) => Some(rv.clone()),
            (_, Some(lv), Some(rv)) => {
                diverged = true;
                Some(if rv > lv { rv.clone() } else { lv.clone() })
            }
            (_, None, None) => None,
        };

        if let Some(tried_at) = chosen {
            // If one side explicitly set/re-uploaded a logo (or updated it more recently than the removal),
            // keep the logo and drop the tombstone; otherwise honor the removal over a stale fetched logo.
            if let Some(existing) = out_index.logos.get(&key) {
                if existing.source == LogoSource::Yours || existing.updated_at.as_str() > tried_at.as_str() {
                    continue;
                }
                let file = existing.file.clone();
                out_index.logos.remove(&key);
                merged.remove(&format!("logos/{file}"));
            }
            out_index.removed.insert(key, tried_at);
        }
    }

    merged.insert(
        "logos/index.json".to_owned(),
        to_canonical_json(&out_index)?,
    );
    if diverged {
        auto_merged_paths.push("logos/index.json".to_owned());
    }
    Ok(())
}

fn pick_logo_winner(local: &LogoSideEntry, remote: &LogoSideEntry) -> LogoSideEntry {
    match (local.meta.source == LogoSource::Yours, remote.meta.source == LogoSource::Yours) {
        (true, false) => local.clone(),
        (false, true) => remote.clone(),
        _ => {
            if remote.meta.updated_at > local.meta.updated_at {
                remote.clone()
            } else {
                local.clone()
            }
        }
    }
}

// --- Structural Story merge ---

fn merge_story_file(
    base: Option<&[u8]>,
    local: &[u8],
    remote: &[u8],
) -> Result<FileMerge, SyncError> {
    let b: Option<Story> = base.map(serde_json::from_slice).transpose()?;
    let l: Story = serde_json::from_slice(local)?;
    let r: Story = serde_json::from_slice(remote)?;
    let mut conflicts = Vec::new();

    let title = merge_scalar(b.as_ref().map(|s| &s.title), &l.title, &r.title, false, "story title", &mut conflicts);
    let entry = merge_scalar(b.as_ref().map(|s| &s.entry), &l.entry, &r.entry, false, "story entry", &mut conflicts);
    let situation = merge_scalar(b.as_ref().map(|s| &s.situation), &l.situation, &r.situation, false, "situation", &mut conflicts);
    let task = merge_scalar(b.as_ref().map(|s| &s.task), &l.task, &r.task, false, "task", &mut conflicts);
    let action = merge_scalar(b.as_ref().map(|s| &s.action), &l.action, &r.action, false, "action", &mut conflicts);
    let result = merge_scalar(b.as_ref().map(|s| &s.result), &l.result, &r.result, false, "result", &mut conflicts);

    if !conflicts.is_empty() {
        return Ok(FileMerge::Conflict {
            summary: format!("story `{}` edited on both sides ({})", l.id, conflicts.join(", ")),
            supports_keep_both: true,
        });
    }

    let bullets = merge_string_set(b.as_ref().map(|s| s.bullets.as_slice()), &l.bullets, &r.bullets);
    let facts = merge_string_set(b.as_ref().map(|s| s.facts.as_slice()), &l.facts, &r.facts);
    let skills = merge_string_set(b.as_ref().map(|s| s.skills.as_slice()), &l.skills, &r.skills);
    let mut themes = l.themes.clone();
    for t in &r.themes {
        if !themes.contains(t) {
            themes.push(*t);
        }
    }
    let updated_at = if r.updated_at > l.updated_at {
        r.updated_at.clone()
    } else {
        l.updated_at.clone()
    };

    let merged = Story {
        id: l.id,
        title,
        entry,
        bullets,
        facts,
        skills,
        themes,
        situation,
        task,
        action,
        result,
        source: l.source,
        updated_at,
    };
    Ok(FileMerge::Merged(to_canonical_json(&merged)?))
}

// --- Settings JSON key-level three-way merge ---

fn merge_settings_file(
    base: Option<&[u8]>,
    local: &[u8],
    remote: &[u8],
) -> Result<FileMerge, SyncError> {
    let b: Option<Value> = base.map(serde_json::from_slice).transpose()?;
    let l: Value = serde_json::from_slice(local)?;
    let r: Value = serde_json::from_slice(remote)?;
    let merged = merge_json_3way(b.as_ref(), &l, &r);
    Ok(FileMerge::Merged(to_canonical_json(&merged)?))
}

fn merge_json_3way(base: Option<&Value>, local: &Value, remote: &Value) -> Value {
    if local == remote {
        return local.clone();
    }
    if base == Some(local) {
        return remote.clone();
    }
    if base == Some(remote) {
        return local.clone();
    }
    if let (Some(lo), Some(ro)) = (local.as_object(), remote.as_object()) {
        let bo = base.and_then(Value::as_object);
        let mut keys = BTreeSet::new();
        keys.extend(lo.keys().cloned());
        keys.extend(ro.keys().cloned());
        let mut out = Map::new();
        for k in keys {
            let bv = bo.and_then(|m| m.get(&k));
            match (bv, lo.get(&k), ro.get(&k)) {
                (_, Some(lv), Some(rv)) => {
                    out.insert(k, merge_json_3way(bv, lv, rv));
                }
                (Some(b), Some(lv), None) if lv == b => {}
                (Some(b), None, Some(rv)) if rv == b => {}
                (_, Some(lv), None) => {
                    out.insert(k, lv.clone());
                }
                (_, None, Some(rv)) => {
                    out.insert(k, rv.clone());
                }
                _ => {}
            }
        }
        return Value::Object(out);
    }
    // Scalar preference conflict: prefer local device's choice.
    local.clone()
}

// --- Generic 3-way helpers ---

fn merge_scalar<T: PartialEq + Clone>(
    base: Option<&T>,
    local: &T,
    remote: &T,
    keep_local_on_conflict: bool,
    reason: &str,
    conflicts: &mut Vec<String>,
) -> T {
    if local == remote {
        return local.clone();
    }
    if base == Some(local) {
        return remote.clone();
    }
    if base == Some(remote) {
        return local.clone();
    }
    if !keep_local_on_conflict {
        conflicts.push(reason.to_owned());
    }
    local.clone()
}

fn merge_item_3way<T: PartialEq + Clone>(
    base: Option<&T>,
    local: Option<&T>,
    remote: Option<&T>,
    merge_fn: impl FnOnce(Option<&T>, &T, &T) -> T,
) -> Option<T> {
    match (base, local, remote) {
        (_, Some(l), Some(r)) if l == r => Some(l.clone()),
        (Some(b), Some(l), Some(r)) if l == b => Some(r.clone()),
        (Some(b), Some(l), Some(r)) if r == b => Some(l.clone()),
        (Some(b), None, Some(r)) if r == b => None,
        (Some(b), Some(l), None) if l == b => None,
        (_, Some(l), None) => Some(l.clone()),
        (_, None, Some(r)) => Some(r.clone()),
        (b, Some(l), Some(r)) => Some(merge_fn(b, l, r)),
        (_, None, None) => None,
    }
}

fn merge_string_set(base: Option<&[String]>, local: &[String], remote: &[String]) -> Vec<String> {
    if local == remote {
        return local.to_vec();
    }
    if base == Some(local) {
        return remote.to_vec();
    }
    if base == Some(remote) {
        return local.to_vec();
    }
    let base_set: BTreeSet<&str> = base
        .unwrap_or(&[])
        .iter()
        .map(String::as_str)
        .collect();
    let local_set: BTreeSet<&str> = local.iter().map(String::as_str).collect();
    let remote_set: BTreeSet<&str> = remote.iter().map(String::as_str).collect();

    let mut out = Vec::new();
    for item in local {
        let deleted_remotely = base_set.contains(item.as_str()) && !remote_set.contains(item.as_str());
        if !deleted_remotely && !out.contains(item) {
            out.push(item.clone());
        }
    }
    for item in remote {
        let deleted_locally = base_set.contains(item.as_str()) && !local_set.contains(item.as_str());
        if !deleted_locally && !out.contains(item) {
            out.push(item.clone());
        }
    }
    out
}

fn ordered_id_union<'a>(
    local: impl Iterator<Item = &'a str>,
    remote: impl Iterator<Item = &'a str>,
) -> Vec<&'a str> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for id in local.chain(remote) {
        if seen.insert(id) {
            out.push(id);
        }
    }
    out
}
