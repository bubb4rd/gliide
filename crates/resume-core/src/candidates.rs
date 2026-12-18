//! Bank candidates (ARCHITECTURE.md §2, "Master only or the whole bank"): the bank entries a master doesn't show,
//! ranked by how much of the posting they state, computed in code before the Suggest call.

use std::collections::BTreeSet;

use crate::bank::{Bank, BankBullet, BankEntry};
use crate::master::Master;
use crate::matcher::{self, Page, Status};
use crate::requirements::Requirements;
use crate::resolve::resolve;

/// Bonus weight when a requirement is missing from the master (so niche-skill bank entries outrank redundant ones).
const MISSING_BOOST: f64 = 2.0;
/// Residual weight when a requirement is already literally covered by the master.
const COVERED_SCALE: f64 = 0.5;

/// Up to `n` ids of bank entries outside `master`, best first: each scored by the requirement skills its text states
/// (weighting skills missing from `master` much higher than ones already covered) plus job-title terms and
/// certifications. Entries that state none are left out; equal scores keep the bank's order.
pub fn bank_candidates(bank: &Bank, master: &Master, req: &Requirements, n: usize) -> Vec<String> {
    let shown: BTreeSet<&str> = master
        .sections
        .iter()
        .flat_map(|s| &s.entries)
        .map(|e| e.id.as_str())
        .collect();
    let master_page = resolve(bank, master).ok().map(|r| Page::of_resume(&r));
    let mut scored: Vec<(&str, f64)> = bank
        .sections
        .iter()
        .flat_map(|s| &s.entries)
        .filter(|e| !shown.contains(e.id.as_str()))
        .map(|e| (e.id.as_str(), overlap(e, req, master_page.as_ref())))
        .filter(|&(_, w)| w > 0.0)
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored
        .into_iter()
        .take(n)
        .map(|(id, _)| id.to_owned())
        .collect()
}

/// Requirement-term relevance of a single bullet `b` against `req`, prioritizing skills not yet covered by `covered`.
pub fn bullet_relevance(b: &BankBullet, req: &Requirements, covered: Option<&Page>) -> f64 {
    let mut parts = vec![b.text.as_str()];
    parts.extend(b.skills.iter().map(String::as_str));
    let page = Page::of_text(&parts.join("\n"));
    page_overlap(&page, req, covered)
}

/// Picks up to `limit` bullet ids of `e` (in bank order) that best match `req` relative to `covered`.
/// Returns an empty `Vec` when `e` already fits within `limit` (meaning "show all bullets").
pub fn best_bullets(
    e: &BankEntry,
    req: &Requirements,
    covered: Option<&Page>,
    limit: usize,
) -> Vec<String> {
    let keep = limit.max(1);
    if e.bullets.len() <= keep {
        return Vec::new();
    }
    let mut ranked: Vec<(usize, f64, usize)> = e
        .bullets
        .iter()
        .enumerate()
        .map(|(idx, b)| (idx, bullet_relevance(b, req, covered), b.text.chars().count()))
        .collect();
    // Keep highest relevance first; among ties, prefer shorter (more compact) and earlier (lead) bullets.
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.2.cmp(&b.2)).then_with(|| a.0.cmp(&b.0)));
    let mut chosen: Vec<usize> = ranked.into_iter().take(keep).map(|(idx, _, _)| idx).collect();
    chosen.sort_unstable();
    chosen.into_iter().map(|i| e.bullets[i].id.clone()).collect()
}

/// Removes the single least-relevant bullet from `current` (if `current` is empty, starts from all bullets of `e`),
/// preserving bank order. Returns `None` when `1` or fewer bullets would remain.
pub fn trim_one_bullet(
    e: &BankEntry,
    current: &[String],
    req: &Requirements,
    covered: Option<&Page>,
) -> Option<Vec<String>> {
    let active: Vec<&BankBullet> = if current.is_empty() {
        e.bullets.iter().collect()
    } else {
        current
            .iter()
            .filter_map(|id| e.bullets.iter().find(|b| b.id == *id))
            .collect()
    };
    if active.len() <= 1 {
        return None;
    }
    // Drop lowest relevance first; among ties, drop the longest (frees the most wrapped lines), then the latest.
    let drop_pos = active
        .iter()
        .enumerate()
        .min_by(|&(ia, a), &(ib, b)| {
            bullet_relevance(a, req, covered)
                .total_cmp(&bullet_relevance(b, req, covered))
                .then_with(|| b.text.chars().count().cmp(&a.text.chars().count()))
                .then_with(|| ib.cmp(&ia))
        })
        .map(|(i, _)| i)?;
    Some(
        active
            .into_iter()
            .enumerate()
            .filter(|&(i, _)| i != drop_pos)
            .map(|(_, b)| b.id.clone())
            .collect(),
    )
}

/// Weighted requirement-term overlap of entry `e`'s text with `req` (skills, title terms, and certifications).
fn overlap(e: &BankEntry, req: &Requirements, covered: Option<&Page>) -> f64 {
    let page = Page::of_text(&entry_text(e));
    page_overlap(&page, req, covered)
}

fn page_overlap(page: &Page, req: &Requirements, covered: Option<&Page>) -> f64 {
    let scale = |already_on_master: bool| {
        if covered.is_none() {
            1.0
        } else if already_on_master {
            COVERED_SCALE
        } else {
            MISSING_BOOST
        }
    };
    let skills: f64 = req
        .skills
        .iter()
        .map(|s| {
            let w = matcher::weight(s.priority, s.required);
            let hit = match matcher::find_requirement(page, &s.term, &s.aliases).0 {
                Status::Exact | Status::Alias => w,
                Status::Near => w / 2.0,
                Status::Missing => 0.0,
            };
            if hit == 0.0 {
                return 0.0;
            }
            let on_master = covered.is_some_and(|m| {
                matcher::find_requirement(m, &s.term, &s.aliases)
                    .0
                    .literal()
            });
            hit * scale(on_master)
        })
        .sum();
    let titles: f64 = req
        .title_terms
        .iter()
        .filter(|t| matcher::find_literal(page, t, &[]).is_some())
        .map(|t| {
            let on_master = covered.is_some_and(|m| matcher::find_literal(m, t, &[]).is_some());
            scale(on_master)
        })
        .sum();
    // Matching a requested certification weighs like a priority-1 required skill (`3.0 * 1.5 = 4.5`) so bank
    // certifications aren't dropped when Extract records them under `certifications` instead of `skills`.
    let certs: f64 = req
        .certifications
        .iter()
        .map(|c| {
            let hit = match matcher::find_requirement(page, c, &[]).0 {
                Status::Exact | Status::Alias => 4.5,
                Status::Near => 2.25,
                Status::Missing => 0.0,
            };
            if hit == 0.0 {
                return 0.0;
            }
            let on_master =
                covered.is_some_and(|m| matcher::find_requirement(m, c, &[]).0.literal());
            hit * scale(on_master)
        })
        .sum();
    skills + titles + certs
}

/// What an entry says: its name, subtitle, notes, bullets with their variants, the skills you tagged them with, and its
/// facts.
fn entry_text(e: &BankEntry) -> String {
    let mut lines = vec![e.name.clone(), e.subtitle.clone()];
    lines.extend(e.notes.iter().map(|n| format!("{}: {}", n.label, n.text)));
    for b in &e.bullets {
        lines.push(b.text.clone());
        lines.extend(b.variants.iter().cloned());
        lines.extend(b.skills.iter().cloned());
    }
    lines.extend(e.fact_lines().map(str::to_owned));
    lines.join("\n")
}
