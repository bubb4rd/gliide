//! Master resume composition: creating masters, including/excluding/reordering sections, entries, bullets, variants,
//! and skills lines on a master without tailoring to a job posting. Every mutation preserves [`crate::resolve`]'s
//! invariants so `resolve(bank, master)` always succeeds.

use std::collections::HashSet;

use crate::apply::position_ci;
use crate::bank::{Bank, BankEntry, BankGroup, BankSection, SectionKind};
use crate::import::{slug, unique};
use crate::master::{Master, MasterBullet, MasterEntry, MasterGroup, MasterSection};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MasterOpError {
    #[error("A resume needs a title")]
    EmptyTitle,
    #[error("A resume needs a template")]
    EmptyTemplate,
    #[error("A resume takes 1 or 2 pages")]
    InvalidPageLimit,
    #[error("Your bank has no section `{0}`")]
    Section(String),
    #[error("Your bank has no entry `{0}`")]
    Entry(String),
    #[error("This resume doesn't show section `{0}`")]
    MasterSection(String),
    #[error("This resume doesn't show entry `{0}`")]
    MasterEntry(String),
    #[error("Your bank has no bullet `{0}`")]
    Bullet(String),
    #[error("Bullet `{bullet}` isn't in entry `{entry}`")]
    BulletWrongEntry { entry: String, bullet: String },
    #[error("Bullet `{bullet}` has no variant {variant} (it has {count})")]
    Variant {
        bullet: String,
        variant: usize,
        count: usize,
    },
    #[error("Your bank has no skills line `{0}`")]
    Group(String),
    #[error("Skills line `{group}` in your bank doesn't hold “{item}”")]
    Skill { group: String, item: String },
}

/// Creates a new master titled `title` with a unique slugged id (not in `existing_ids`), cloning sections from
/// `copy_from` when given or starting empty.
pub fn create_master(
    existing_ids: &[String],
    title: &str,
    template: &str,
    page_limit: u32,
    copy_from: Option<&Master>,
) -> Result<Master, MasterOpError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(MasterOpError::EmptyTitle);
    }
    let template = template.trim();
    if template.is_empty() {
        return Err(MasterOpError::EmptyTemplate);
    }
    if !(1..=2).contains(&page_limit) {
        return Err(MasterOpError::InvalidPageLimit);
    }
    let taken: HashSet<&str> = existing_ids.iter().map(String::as_str).collect();
    let base = slug(title, "resume");
    let id = unique(&base, |cand| taken.contains(cand));
    Ok(Master {
        id,
        title: title.to_owned(),
        template: template.to_owned(),
        page_limit,
        sections: copy_from.map(|m| m.sections.clone()).unwrap_or_default(),
    })
}

/// Renames `master`'s track title to `title`.
pub fn rename_master(master: &mut Master, title: &str) -> Result<(), MasterOpError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(MasterOpError::EmptyTitle);
    }
    master.title = title.to_owned();
    Ok(())
}

/// Sets (or clears when `title` is `None` or empty) a per-master section heading override on `section_id`.
/// When cleared, the master falls back to the bank section's title.
pub fn set_section_title(
    master: &mut Master,
    section_id: &str,
    title: Option<&str>,
) -> Result<(), MasterOpError> {
    let ms = master
        .sections
        .iter_mut()
        .find(|s| s.id == section_id)
        .ok_or_else(|| MasterOpError::MasterSection(section_id.to_owned()))?;
    ms.title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok(())
}

/// Ensures bank section `section_id` is on `master`. When absent, inserts it after `after_section_id` (if on the
/// master), at the start for a `Summary` section, or where the bank's section order puts it. When already present and
/// `after_section_id` is given, moves it right after that section.
pub fn include_section(
    bank: &Bank,
    master: &mut Master,
    section_id: &str,
    after_section_id: Option<&str>,
) -> Result<(), MasterOpError> {
    let bs = bank
        .sections
        .iter()
        .find(|s| s.id == section_id)
        .ok_or_else(|| MasterOpError::Section(section_id.to_owned()))?;

    if let Some(cur) = master.sections.iter().position(|s| s.id == section_id) {
        if let Some(after) = after_section_id
            && after != section_id
            && master.sections.iter().any(|s| s.id == after)
        {
            let sec = master.sections.remove(cur);
            let target = master
                .sections
                .iter()
                .position(|s| s.id == after)
                .map_or(master.sections.len(), |i| i + 1);
            master.sections.insert(target, sec);
        }
        return Ok(());
    }

    let at = if let Some(after) = after_section_id
        && let Some(i) = master.sections.iter().position(|s| s.id == after)
    {
        i + 1
    } else if bs.kind == SectionKind::Summary {
        0
    } else {
        let rank = |id: &str| bank.sections.iter().position(|s| s.id == id);
        let mine = rank(&bs.id);
        master
            .sections
            .iter()
            .position(|s| rank(&s.id) > mine)
            .unwrap_or(master.sections.len())
    };
    master.sections.insert(
        at,
        MasterSection {
            id: bs.id.clone(),
            title: None,
            entries: vec![],
            groups: vec![],
        },
    );
    Ok(())
}

/// Removes section `section_id` from `master`: whether it was present.
pub fn exclude_section(master: &mut Master, section_id: &str) -> bool {
    let before = master.sections.len();
    master.sections.retain(|s| s.id != section_id);
    master.sections.len() != before
}

/// Includes bank entry `entry_id` on `master` (creating its section on the master if absent, positioned after
/// `after_section_id` when given). When `bullets` is `None`, includes all bullets of the bank entry (with their main
/// text) on a newly added entry, or keeps existing bullets when updating position only.
pub fn include_entry(
    bank: &Bank,
    master: &mut Master,
    entry_id: &str,
    bullets: Option<&[MasterBullet]>,
    after_section_id: Option<&str>,
    after_entry_id: Option<&str>,
) -> Result<(), MasterOpError> {
    let (bs, be) = find_entry(bank, entry_id)
        .ok_or_else(|| MasterOpError::Entry(entry_id.to_owned()))?;
    let validated = match bullets {
        Some(list) => Some(validate_bullets(be, list)?),
        None => None,
    };

    include_section(bank, master, &bs.id, after_section_id)?;
    let ms = master
        .sections
        .iter_mut()
        .find(|s| s.id == bs.id)
        .expect("section included");

    if let Some(cur) = ms.entries.iter().position(|e| e.id == entry_id) {
        if let Some(new_bullets) = validated {
            ms.entries[cur].bullets = new_bullets;
        }
        if let Some(after) = after_entry_id
            && after != entry_id
            && ms.entries.iter().any(|e| e.id == after)
        {
            let entry = ms.entries.remove(cur);
            let target = ms
                .entries
                .iter()
                .position(|e| e.id == after)
                .map_or(ms.entries.len(), |i| i + 1);
            ms.entries.insert(target, entry);
        }
        return Ok(());
    }

    let picked = validated.unwrap_or_else(|| {
        be.bullets
            .iter()
            .map(|b| MasterBullet {
                id: b.id.clone(),
                variant: None,
            })
            .collect()
    });
    let at = after_entry_id
        .and_then(|after| ms.entries.iter().position(|e| e.id == after).map(|i| i + 1))
        .unwrap_or(ms.entries.len());
    ms.entries.insert(
        at,
        MasterEntry {
            id: be.id.clone(),
            bullets: picked,
        },
    );
    Ok(())
}

/// Removes entry `entry_id` from `master`, pruning its section if it now holds no entries or skills lines: whether it
/// was present.
pub fn exclude_entry(master: &mut Master, entry_id: &str) -> bool {
    let mut removed = false;
    for ms in &mut master.sections {
        let before = ms.entries.len();
        ms.entries.retain(|e| e.id != entry_id);
        if ms.entries.len() != before {
            removed = true;
        }
    }
    if removed {
        master
            .sections
            .retain(|s| !s.entries.is_empty() || !s.groups.is_empty());
    }
    removed
}

/// Sets the bullets (and variants) shown for entry `entry_id` on `master`.
pub fn set_entry_bullets(
    bank: &Bank,
    master: &mut Master,
    entry_id: &str,
    bullets: &[MasterBullet],
) -> Result<(), MasterOpError> {
    let (_, be) = find_entry(bank, entry_id)
        .ok_or_else(|| MasterOpError::Entry(entry_id.to_owned()))?;
    let validated = validate_bullets(be, bullets)?;
    let me = master
        .sections
        .iter_mut()
        .flat_map(|s| &mut s.entries)
        .find(|e| e.id == entry_id)
        .ok_or_else(|| MasterOpError::MasterEntry(entry_id.to_owned()))?;
    me.bullets = validated;
    Ok(())
}

/// Shows `bullet_id` (with `variant`, or its main text when `None`) on `master`. If its entry isn't on the master yet,
/// includes the entry with this bullet; if the bullet is already shown, updates its variant.
pub fn include_bullet(
    bank: &Bank,
    master: &mut Master,
    bullet_id: &str,
    variant: Option<usize>,
) -> Result<(), MasterOpError> {
    let (bs, be, bb) = find_bullet(bank, bullet_id)
        .ok_or_else(|| MasterOpError::Bullet(bullet_id.to_owned()))?;
    if let Some(v) = variant
        && v >= bb.variants.len()
    {
        return Err(MasterOpError::Variant {
            bullet: bb.id.clone(),
            variant: v,
            count: bb.variants.len(),
        });
    }
    if !master
        .sections
        .iter()
        .flat_map(|s| &s.entries)
        .any(|e| e.id == be.id)
    {
        return include_entry(
            bank,
            master,
            &be.id,
            Some(&[MasterBullet {
                id: bb.id.clone(),
                variant,
            }]),
            None,
            None,
        );
    }
    let ms = master
        .sections
        .iter_mut()
        .find(|s| s.id == bs.id)
        .expect("section holds entry");
    let me = ms
        .entries
        .iter_mut()
        .find(|e| e.id == be.id)
        .expect("entry present");
    if let Some(mb) = me.bullets.iter_mut().find(|b| b.id == bb.id) {
        mb.variant = variant;
    } else {
        me.bullets.push(MasterBullet {
            id: bb.id.clone(),
            variant,
        });
    }
    Ok(())
}

/// Removes `bullet_id` from `master`: whether it was shown.
pub fn exclude_bullet(master: &mut Master, bullet_id: &str) -> bool {
    let mut removed = false;
    for me in master.sections.iter_mut().flat_map(|s| &mut s.entries) {
        let before = me.bullets.len();
        me.bullets.retain(|b| b.id != bullet_id);
        if me.bullets.len() != before {
            removed = true;
        }
    }
    removed
}

/// Adds `add_items` and removes `remove_items` on skills line `group_id` of `master`. Every added item must exist in
/// the bank's skills line (matched ignoring case, stored in the bank's exact casing). Prunes empty skills lines and
/// empty sections.
pub fn set_master_skills(
    bank: &Bank,
    master: &mut Master,
    group_id: &str,
    add_items: &[String],
    remove_items: &[String],
    after_section_id: Option<&str>,
) -> Result<(), MasterOpError> {
    let (bs, bg) = find_group(bank, group_id)
        .ok_or_else(|| MasterOpError::Group(group_id.to_owned()))?;

    let mut canonical_add = Vec::new();
    for raw in add_items {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        let idx = position_ci(&bg.items, item).ok_or_else(|| MasterOpError::Skill {
            group: bg.id.clone(),
            item: item.to_owned(),
        })?;
        let exact = &bg.items[idx];
        if position_ci(&canonical_add, exact).is_none() {
            canonical_add.push(exact.clone());
        }
    }

    if !canonical_add.is_empty() {
        include_section(bank, master, &bs.id, after_section_id)?;
        let ms = master
            .sections
            .iter_mut()
            .find(|s| s.id == bs.id)
            .expect("skills section included");
        let mg = match ms.groups.iter_mut().find(|g| g.id == group_id) {
            Some(g) => g,
            None => {
                ms.groups.push(MasterGroup {
                    id: group_id.to_owned(),
                    items: vec![],
                });
                ms.groups.last_mut().expect("just pushed")
            }
        };
        for item in canonical_add {
            if position_ci(&mg.items, &item).is_none() {
                mg.items.push(item);
            }
        }
    }

    if !remove_items.is_empty() {
        let to_drop: Vec<String> = remove_items
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        for ms in &mut master.sections {
            for mg in &mut ms.groups {
                if mg.id == group_id {
                    mg.items.retain(|it| position_ci(&to_drop, it).is_none());
                }
            }
            ms.groups.retain(|g| !g.items.is_empty());
        }
        master
            .sections
            .retain(|s| !s.entries.is_empty() || !s.groups.is_empty());
    }
    Ok(())
}

/// Reorders `master.sections` so sections named in `order` appear first in that order, followed by any remaining
/// sections in their prior order. Unknown ids are ignored.
pub fn reorder_sections(master: &mut Master, order: &[String]) {
    let mut out = Vec::with_capacity(master.sections.len());
    for id in order {
        if let Some(i) = master.sections.iter().position(|s| s.id == *id) {
            out.push(master.sections.remove(i));
        }
    }
    out.append(&mut master.sections);
    master.sections = out;
}

/// Reorders entries within `section_id` on `master` so entries named in `order` appear first in that order, followed
/// by any remaining entries in their prior order.
pub fn reorder_entries(
    master: &mut Master,
    section_id: &str,
    order: &[String],
) -> Result<(), MasterOpError> {
    let ms = master
        .sections
        .iter_mut()
        .find(|s| s.id == section_id)
        .ok_or_else(|| MasterOpError::MasterSection(section_id.to_owned()))?;
    let mut out = Vec::with_capacity(ms.entries.len());
    for id in order {
        if let Some(i) = ms.entries.iter().position(|e| e.id == *id) {
            out.push(ms.entries.remove(i));
        }
    }
    out.append(&mut ms.entries);
    ms.entries = out;
    Ok(())
}

/// Reorders skills lines within `section_id` on `master` so groups named in `order` appear first in that order,
/// followed by any remaining groups in their prior order.
pub fn reorder_groups(
    master: &mut Master,
    section_id: &str,
    order: &[String],
) -> Result<(), MasterOpError> {
    let ms = master
        .sections
        .iter_mut()
        .find(|s| s.id == section_id)
        .ok_or_else(|| MasterOpError::MasterSection(section_id.to_owned()))?;
    let mut out = Vec::with_capacity(ms.groups.len());
    for id in order {
        if let Some(i) = ms.groups.iter().position(|g| g.id == *id) {
            out.push(ms.groups.remove(i));
        }
    }
    out.append(&mut ms.groups);
    ms.groups = out;
    Ok(())
}

fn validate_bullets(
    be: &BankEntry,
    bullets: &[MasterBullet],
) -> Result<Vec<MasterBullet>, MasterOpError> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(bullets.len());
    for mb in bullets {
        if !seen.insert(mb.id.as_str()) {
            continue;
        }
        let bb = be
            .bullets
            .iter()
            .find(|b| b.id == mb.id)
            .ok_or_else(|| MasterOpError::BulletWrongEntry {
                entry: be.id.clone(),
                bullet: mb.id.clone(),
            })?;
        if let Some(v) = mb.variant
            && v >= bb.variants.len()
        {
            return Err(MasterOpError::Variant {
                bullet: bb.id.clone(),
                variant: v,
                count: bb.variants.len(),
            });
        }
        out.push(mb.clone());
    }
    Ok(out)
}

fn find_entry<'a>(bank: &'a Bank, id: &str) -> Option<(&'a BankSection, &'a BankEntry)> {
    bank.sections
        .iter()
        .find_map(|s| s.entries.iter().find(|e| e.id == id).map(|e| (s, e)))
}

fn find_bullet<'a>(
    bank: &'a Bank,
    id: &str,
) -> Option<(&'a BankSection, &'a BankEntry, &'a crate::bank::BankBullet)> {
    bank.sections.iter().find_map(|s| {
        s.entries
            .iter()
            .find_map(|e| e.bullets.iter().find(|b| b.id == id).map(|b| (s, e, b)))
    })
}

fn find_group<'a>(bank: &'a Bank, id: &str) -> Option<(&'a BankSection, &'a BankGroup)> {
    bank.sections
        .iter()
        .find_map(|s| s.groups.iter().find(|g| g.id == id).map(|g| (s, g)))
}
