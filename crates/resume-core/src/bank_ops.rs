//! Whole-bank mutations: adding sections (such as Certifications), adding full entries with bullets and metadata,
//! editing entry fields (including links and tags), managing skills lines and items (cascading removals to masters so
//! every master keeps resolving), setting the summary, and updating contact lines.

use std::collections::HashSet;

use crate::apply::position_ci;
use crate::bank::{
    Bank, BankBullet, BankEntry, BankGroup, BankSection, Contact, Note, SectionKind,
};
use crate::dates::parse_range;
use crate::import::{entry_id, slug, unique};
use crate::master::Master;
use crate::validate::same_text;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BankOpError {
    #[error("A section needs a title")]
    EmptyTitle,
    #[error("Your bank has no section `{0}`")]
    Section(String),
    #[error("Section `{0}` doesn't hold entries")]
    NotEntrySection(String),
    #[error("Section `{0}` doesn't hold skills lines")]
    NotSkillsSection(String),
    #[error("Your bank has no entry `{0}`")]
    Entry(String),
    #[error("An entry needs a name")]
    EmptyName,
    #[error("A line under the entry needs its text")]
    EmptyNote,
    #[error("A skills line needs a label")]
    EmptyLabel,
    #[error("Your bank has no skills line `{0}`")]
    Group(String),
    #[error("A summary can't be empty")]
    EmptySummary,
    #[error("A contact item needs its text")]
    EmptyContact,
}

/// A bullet to attach when creating a full entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BulletDraft {
    pub text: String,
    pub skills: Vec<String>,
}

/// Everything for a new bank entry created in one step (in no master until included via `master_ops`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryDraft {
    pub name: String,
    pub subtitle: String,
    pub place: String,
    pub dates: String,
    pub url: String,
    pub tags: Vec<String>,
    pub notes: Vec<Note>,
    pub bullets: Vec<BulletDraft>,
}

/// Partial update to an existing bank entry: only `Some` fields change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryPatch {
    pub name: Option<String>,
    pub subtitle: Option<String>,
    pub place: Option<String>,
    pub dates: Option<String>,
    pub url: Option<String>,
    pub tags: Option<Vec<String>>,
    pub notes: Option<Vec<Note>>,
}

/// Where [`add_skills`] adds items: an existing group id, or a label (creating the group/section if absent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillTarget<'a> {
    Group(&'a str),
    ByLabel {
        section: Option<&'a str>,
        label: &'a str,
    },
}

/// Adds a new section of `kind` titled `title` to `bank`: its unique slugged id. Summary sections insert at the start;
/// all other sections append at the end.
pub fn add_section(bank: &mut Bank, kind: SectionKind, title: &str) -> Result<String, BankOpError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(BankOpError::EmptyTitle);
    }
    let taken: HashSet<&str> = bank.sections.iter().map(|s| s.id.as_str()).collect();
    let base = slug(title, section_fallback(kind));
    let id = unique(&base, |cand| taken.contains(cand));
    let section = BankSection {
        id: id.clone(),
        kind,
        title: title.to_owned(),
        entries: vec![],
        groups: vec![],
    };
    if kind == SectionKind::Summary {
        bank.sections.insert(0, section);
    } else {
        bank.sections.push(section);
    }
    Ok(id)
}

/// Renames bank section `section_id`'s printed heading to `title` (the default for every master that doesn't set its
/// own override).
pub fn rename_section(
    bank: &mut Bank,
    section_id: &str,
    title: &str,
) -> Result<(), BankOpError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(BankOpError::EmptyTitle);
    }
    let sec = bank
        .sections
        .iter_mut()
        .find(|s| s.id == section_id)
        .ok_or_else(|| BankOpError::Section(section_id.to_owned()))?;
    sec.title = title.to_owned();
    Ok(())
}

/// Removes section `section_id` from `bank` and every master that shows it so every master keeps resolving cleanly.
pub fn remove_section(
    bank: &mut Bank,
    masters: &mut [Master],
    section_id: &str,
) -> Result<(), BankOpError> {
    let pos = bank
        .sections
        .iter()
        .position(|s| s.id == section_id)
        .ok_or_else(|| BankOpError::Section(section_id.to_owned()))?;
    bank.sections.remove(pos);
    for m in masters {
        m.sections.retain(|s| s.id != section_id);
    }
    Ok(())
}

/// Removes entry `entry_id` from `bank` and every master that shows it, pruning master sections that become empty so
/// every master keeps resolving cleanly.
pub fn remove_entry(
    bank: &mut Bank,
    masters: &mut [Master],
    entry_id: &str,
) -> Result<(), BankOpError> {
    let mut found = false;
    for sec in &mut bank.sections {
        let before = sec.entries.len();
        sec.entries.retain(|e| e.id != entry_id);
        if sec.entries.len() != before {
            found = true;
            break;
        }
    }
    if !found {
        return Err(BankOpError::Entry(entry_id.to_owned()));
    }
    for m in masters {
        for ms in &mut m.sections {
            ms.entries.retain(|e| e.id != entry_id);
        }
        m.sections
            .retain(|s| !s.entries.is_empty() || !s.groups.is_empty());
    }
    Ok(())
}

/// Adds a full entry (details, notes, tags, url, and initial bullets) at the end of entry-holding `section`: its id.
/// No master shows it until explicitly included via [`crate::master_ops`].
pub fn add_entry_full(
    bank: &mut Bank,
    section: &str,
    draft: EntryDraft,
) -> Result<String, BankOpError> {
    let name = draft.name.trim();
    if name.is_empty() {
        return Err(BankOpError::EmptyName);
    }
    let notes = clean_notes(&draft.notes)?;
    let sec_idx = bank
        .sections
        .iter()
        .position(|s| s.id == section)
        .ok_or_else(|| BankOpError::Section(section.to_owned()))?;
    if matches!(
        bank.sections[sec_idx].kind,
        SectionKind::Skills | SectionKind::Summary
    ) {
        return Err(BankOpError::NotEntrySection(section.to_owned()));
    }

    let id = entry_id(bank, name);
    let dates = draft.dates.trim().to_owned();
    let (start, end) = parse_range(&dates).unzip();
    let tags = clean_list(&draft.tags);

    let mut bullets: Vec<BankBullet> = Vec::new();
    let mut seen_texts: Vec<String> = Vec::new();
    for bd in draft.bullets {
        let text = collapse_ws(&bd.text);
        if text.is_empty() || seen_texts.iter().any(|t| same_text(t, &text)) {
            continue;
        }
        seen_texts.push(text.clone());
        let bid = format!("{id}.{}", bullets.len() + 1);
        bullets.push(BankBullet {
            id: bid,
            text,
            variants: vec![],
            skills: clean_list(&bd.skills),
        });
    }

    bank.sections[sec_idx].entries.push(BankEntry {
        id: id.clone(),
        name: name.to_owned(),
        url: draft.url.trim().to_owned(),
        place: draft.place.trim().to_owned(),
        dates,
        start,
        end,
        subtitle: draft.subtitle.trim().to_owned(),
        tags,
        notes,
        bullets,
        facts: vec![],
    });
    Ok(id)
}

/// Applies non-`None` fields of `patch` to entry `entry`. Changing `dates` re-parses `start` and `end`.
pub fn edit_entry_partial(
    bank: &mut Bank,
    entry: &str,
    patch: EntryPatch,
) -> Result<(), BankOpError> {
    if let Some(name) = &patch.name
        && name.trim().is_empty()
    {
        return Err(BankOpError::EmptyName);
    }
    let notes = match &patch.notes {
        Some(ns) => Some(clean_notes(ns)?),
        None => None,
    };
    let e = bank
        .sections
        .iter_mut()
        .flat_map(|s| &mut s.entries)
        .find(|e| e.id == entry)
        .ok_or_else(|| BankOpError::Entry(entry.to_owned()))?;
    if let Some(name) = patch.name {
        e.name = name.trim().to_owned();
    }
    if let Some(subtitle) = patch.subtitle {
        e.subtitle = subtitle.trim().to_owned();
    }
    if let Some(place) = patch.place {
        e.place = place.trim().to_owned();
    }
    if let Some(url) = patch.url {
        e.url = url.trim().to_owned();
    }
    if let Some(dates) = patch.dates {
        let dates = dates.trim().to_owned();
        if dates != e.dates {
            (e.start, e.end) = parse_range(&dates).unzip();
            e.dates = dates;
        }
    }
    if let Some(tags) = patch.tags {
        e.tags = clean_list(&tags);
    }
    if let Some(notes) = notes {
        e.notes = notes;
    }
    Ok(())
}

/// Adds a new skills line (`BankGroup`) with `label` and `items` to `section` (or the first `Skills` section, creating
/// `SKILLS` if none exists): its unique bank-wide group id.
pub fn add_skill_group(
    bank: &mut Bank,
    section: Option<&str>,
    label: &str,
    items: &[String],
) -> Result<String, BankOpError> {
    let label = label.trim();
    if label.is_empty() {
        return Err(BankOpError::EmptyLabel);
    }
    let sec_idx = resolve_skills_section(bank, section)?;
    let id = unique_group_id(bank, label);
    bank.sections[sec_idx].groups.push(BankGroup {
        id: id.clone(),
        label: label.to_owned(),
        items: clean_list(items),
    });
    Ok(id)
}

/// Adds deduplicated `items` to a skills line in `bank`, returning `(group_id, actually_added)`.
/// With [`SkillTarget::ByLabel`], reuses an existing skills line with the same label (ignoring case) or creates one
/// (and a `SKILLS` section if the bank has none).
pub fn add_skills(
    bank: &mut Bank,
    target: SkillTarget<'_>,
    items: &[String],
) -> Result<(String, Vec<String>), BankOpError> {
    let clean = clean_list(items);
    let group_id = match target {
        SkillTarget::Group(id) => {
            if find_group_mut(bank, id).is_none() {
                return Err(BankOpError::Group(id.to_owned()));
            }
            id.to_owned()
        }
        SkillTarget::ByLabel { section, label } => {
            let label = label.trim();
            if label.is_empty() {
                return Err(BankOpError::EmptyLabel);
            }
            let existing = bank
                .sections
                .iter()
                .filter(|s| s.kind == SectionKind::Skills && section.is_none_or(|id| s.id == id))
                .flat_map(|s| &s.groups)
                .find(|g| g.label.eq_ignore_ascii_case(label))
                .map(|g| g.id.clone());
            match existing {
                Some(id) => id,
                None => add_skill_group(bank, section, label, &[])?,
            }
        }
    };

    let g = find_group_mut(bank, &group_id).expect("group exists");
    let mut added = Vec::new();
    for item in clean {
        if position_ci(&g.items, &item).is_none() {
            g.items.push(item.clone());
            added.push(item);
        }
    }
    Ok((group_id, added))
}

/// Removes `items` (ignoring case) from skills line `group` in `bank`, and cascades the removal to every master that
/// shows `group` so every master keeps resolving cleanly. Returns the items actually removed from the bank.
pub fn remove_skills(
    bank: &mut Bank,
    masters: &mut [Master],
    group: &str,
    items: &[String],
) -> Result<Vec<String>, BankOpError> {
    let g = find_group_mut(bank, group).ok_or_else(|| BankOpError::Group(group.to_owned()))?;
    let mut removed = Vec::new();
    for item in items {
        let item = collapse_ws(item);
        if item.is_empty() {
            continue;
        }
        if let Some(i) = position_ci(&g.items, &item) {
            removed.push(g.items.remove(i));
        }
    }
    if !removed.is_empty() {
        for m in masters {
            for ms in &mut m.sections {
                for mg in &mut ms.groups {
                    if mg.id == group {
                        mg.items.retain(|it| position_ci(&removed, it).is_none());
                    }
                }
                ms.groups.retain(|g| !g.items.is_empty());
            }
            m.sections
                .retain(|s| !s.entries.is_empty() || !s.groups.is_empty());
        }
    }
    Ok(removed)
}

/// Renames skills line `group` in `bank` to `label` (every master showing `group` picks up the new label).
pub fn rename_skill_group(
    bank: &mut Bank,
    group: &str,
    label: &str,
) -> Result<(), BankOpError> {
    let label = label.trim();
    if label.is_empty() {
        return Err(BankOpError::EmptyLabel);
    }
    let g = find_group_mut(bank, group).ok_or_else(|| BankOpError::Group(group.to_owned()))?;
    g.label = label.to_owned();
    Ok(())
}

/// Removes skills line `group` from `bank` and every master that shows it, pruning master sections that become empty
/// so every master keeps resolving cleanly.
pub fn remove_skill_group(
    bank: &mut Bank,
    masters: &mut [Master],
    group: &str,
) -> Result<(), BankOpError> {
    let mut found = false;
    for sec in &mut bank.sections {
        let before = sec.groups.len();
        sec.groups.retain(|g| g.id != group);
        if sec.groups.len() != before {
            found = true;
            break;
        }
    }
    if !found {
        return Err(BankOpError::Group(group.to_owned()));
    }
    for m in masters {
        for ms in &mut m.sections {
            ms.groups.retain(|g| g.id != group);
        }
        m.sections
            .retain(|s| !s.entries.is_empty() || !s.groups.is_empty());
    }
    Ok(())
}

/// Sets the bank's summary text, creating a `Summary` section (at index 0) and its single entry with an unlabeled note
/// if the bank doesn't hold one yet: returns `(section_id, entry_id)`.
pub fn set_summary(bank: &mut Bank, text: &str) -> Result<(String, String), BankOpError> {
    let text = collapse_ws(text);
    if text.is_empty() {
        return Err(BankOpError::EmptySummary);
    }
    let sec_idx = match bank
        .sections
        .iter()
        .position(|s| s.kind == SectionKind::Summary)
    {
        Some(i) => i,
        None => {
            add_section(bank, SectionKind::Summary, "SUMMARY")?;
            0
        }
    };
    let sec_id = bank.sections[sec_idx].id.clone();
    if bank.sections[sec_idx].entries.is_empty() {
        let eid = entry_id(bank, "summary");
        bank.sections[sec_idx].entries.push(BankEntry {
            id: eid.clone(),
            name: String::new(),
            url: String::new(),
            place: String::new(),
            dates: String::new(),
            start: None,
            end: None,
            subtitle: String::new(),
            tags: vec![],
            notes: vec![Note {
                label: String::new(),
                text,
            }],
            bullets: vec![],
            facts: vec![],
        });
        return Ok((sec_id, eid));
    }
    let e = &mut bank.sections[sec_idx].entries[0];
    if let Some(note) = e.notes.first_mut() {
        note.text = text;
    } else if let Some(bullet) = e.bullets.first_mut() {
        bullet.text = text;
    } else {
        e.notes.push(Note {
            label: String::new(),
            text,
        });
    }
    Ok((sec_id, e.id.clone()))
}

/// Updates matching contact items (by non-empty URL or case-insensitive text) or appends new ones.
pub fn upsert_contact(bank: &mut Bank, items: &[Contact]) -> Result<(), BankOpError> {
    let mut cleaned = Vec::with_capacity(items.len());
    for c in items {
        let text = c.text.trim();
        if text.is_empty() {
            return Err(BankOpError::EmptyContact);
        }
        cleaned.push(Contact {
            text: text.to_owned(),
            url: c.url.trim().to_owned(),
        });
    }
    for item in cleaned {
        let existing = bank.contact.iter_mut().find(|c| {
            (!item.url.is_empty() && c.url.eq_ignore_ascii_case(&item.url))
                || c.text.eq_ignore_ascii_case(&item.text)
        });
        match existing {
            Some(slot) => *slot = item,
            None => bank.contact.push(item),
        }
    }
    Ok(())
}

/// Removes a contact item matching `query` by text or URL (ignoring case): whether one was removed.
pub fn remove_contact(bank: &mut Bank, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return false;
    }
    let before = bank.contact.len();
    bank.contact
        .retain(|c| !c.text.eq_ignore_ascii_case(q) && !c.url.eq_ignore_ascii_case(q));
    bank.contact.len() != before
}

fn resolve_skills_section(bank: &mut Bank, section: Option<&str>) -> Result<usize, BankOpError> {
    if let Some(id) = section {
        let idx = bank
            .sections
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| BankOpError::Section(id.to_owned()))?;
        if bank.sections[idx].kind != SectionKind::Skills {
            return Err(BankOpError::NotSkillsSection(id.to_owned()));
        }
        return Ok(idx);
    }
    if let Some(idx) = bank
        .sections
        .iter()
        .position(|s| s.kind == SectionKind::Skills)
    {
        return Ok(idx);
    }
    let id = add_section(bank, SectionKind::Skills, "SKILLS")?;
    Ok(bank
        .sections
        .iter()
        .position(|s| s.id == id)
        .expect("section just added"))
}

fn unique_group_id(bank: &Bank, label: &str) -> String {
    let taken: HashSet<&str> = bank
        .sections
        .iter()
        .flat_map(|s| &s.groups)
        .map(|g| g.id.as_str())
        .collect();
    let base = slug(label, "skills");
    unique(&base, |cand| taken.contains(cand))
}

fn find_group_mut<'a>(bank: &'a mut Bank, id: &str) -> Option<&'a mut BankGroup> {
    bank.sections
        .iter_mut()
        .flat_map(|s| &mut s.groups)
        .find(|g| g.id == id)
}

fn section_fallback(kind: SectionKind) -> &'static str {
    match kind {
        SectionKind::Summary => "summary",
        SectionKind::Experience => "experience",
        SectionKind::Projects => "projects",
        SectionKind::Education => "education",
        SectionKind::Skills => "skills",
        SectionKind::Certifications => "certifications",
        SectionKind::Custom => "section",
    }
}

fn clean_notes(notes: &[Note]) -> Result<Vec<Note>, BankOpError> {
    notes
        .iter()
        .map(|n| match n.text.trim() {
            "" => Err(BankOpError::EmptyNote),
            text => Ok(Note {
                label: n.label.trim().to_owned(),
                text: text.to_owned(),
            }),
        })
        .collect()
}

fn clean_list(items: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(items.len());
    for s in items {
        let s = collapse_ws(s);
        if !s.is_empty() && position_ci(&out, &s).is_none() {
            out.push(s);
        }
    }
    out
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
