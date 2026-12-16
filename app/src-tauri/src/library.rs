//! The bank and masters: what the Library screens list, a master's template and page limit. Importing a resume into
//! the bank is `import`.

use resume_core::bank::{Contact, SectionKind};
use resume_core::bank_ops::{self, SkillTarget};
use resume_core::master::MasterBullet;
use resume_core::master_ops;
use resume_core::{Master, resolve};

use crate::dto::{
    BankEdit, BankSummary, EntryRow, Library, MasterBulletPick, MasterEdit, MasterPreview,
    MasterRow, SectionRow,
};
use crate::error::{AppError, Result};
use crate::state::{App, DEFAULT_TEMPLATE, lock};
use crate::view::sentence_case;

/// The bank's summary and sections, every master with its page count, and the templates.
pub fn library(app: &App) -> Result<Library> {
    let templates = crate::templates::all_rows(app)?;
    let Some(now) = app.masters_now()? else {
        return Ok(Library {
            bank: None,
            masters: vec![],
            sections: vec![],
            templates,
        });
    };
    let (rev, bank) = &now.bank;
    let (bank_at, master_at) = {
        let store = lock(&app.store);
        let master_at = now
            .masters
            .iter()
            .map(|(_, m, _)| store.master_updated_at(&m.id))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        (store.bank_updated_at()?, master_at)
    };
    let entries = bank.sections.iter().map(|s| s.entries.len()).sum::<usize>();
    let bullets = bank
        .sections
        .iter()
        .flat_map(|s| &s.entries)
        .map(|e| e.bullets.len())
        .sum::<usize>();
    let masters = now
        .masters
        .iter()
        .zip(master_at)
        .map(|((_, m, page), at)| MasterRow {
            id: m.id.clone(),
            title: m.title.clone(),
            template: m.template.clone(),
            page_limit: m.page_limit,
            entries: m.sections.iter().map(|s| s.entries.len()).sum::<usize>() as u32,
            pages: page.facts.pages,
            updated_at: at.unwrap_or_default(),
        })
        .collect();
    let shows = |id: &str| -> Vec<String> {
        now.masters
            .iter()
            .filter(|(_, m, _)| {
                m.sections.iter().any(|s| {
                    s.entries.iter().any(|e| e.id == id) || s.groups.iter().any(|g| g.id == id)
                })
            })
            .map(|(_, m, _)| m.id.clone())
            .collect()
    };
    let sections = bank
        .sections
        .iter()
        .map(|s| SectionRow {
            id: s.id.clone(),
            title: sentence_case(&s.title),
            kind: kind_name(s.kind).to_owned(),
            entries: s
                .entries
                .iter()
                .map(|e| EntryRow {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    subtitle: e.subtitle.clone(),
                    place: e.place.clone(),
                    dates: e.dates.clone(),
                    start: e.start.clone(),
                    end: e.end.clone(),
                    items: e.bullets.len() as u32,
                    lead: e.bullets.first().map(|b| b.text.clone()).unwrap_or_default(),
                    variants: e.bullets.iter().map(|b| b.variants.len()).sum::<usize>() as u32,
                    skills: vec![],
                    tags: e.tags.clone(),
                    masters: shows(&e.id),
                })
                .chain(s.groups.iter().map(|g| EntryRow {
                    id: g.id.clone(),
                    name: g.label.clone(),
                    subtitle: String::new(),
                    place: String::new(),
                    dates: String::new(),
                    start: None,
                    end: None,
                    items: g.items.len() as u32,
                    lead: String::new(),
                    variants: 0,
                    skills: g.items.clone(),
                    tags: vec![],
                    masters: shows(&g.id),
                }))
                .collect(),
        })
        .collect();
    Ok(Library {
        bank: Some(BankSummary {
            name: bank.name.clone(),
            rev: rev.to_string(),
            entries: entries as u32,
            bullets: bullets as u32,
            updated_at: bank_at.unwrap_or_default(),
        }),
        masters,
        sections,
        templates,
    })
}

/// Sets `master`'s template and page limit (a new master revision).
pub fn set_master_options(
    app: &App,
    master: &str,
    template: &str,
    page_limit: u32,
) -> Result<Library> {
    if !crate::templates::exists(app, template)? {
        return Err(AppError::other(format!("There's no template “{template}”")));
    }
    if !(1..=2).contains(&page_limit) {
        return Err(AppError::other("A resume takes 1 or 2 pages"));
    }
    {
        let store = lock(&app.store);
        let (_, old) = store
            .master(master)?
            .ok_or_else(|| AppError::missing("This master was deleted"))?;
        store.put_master(&Master {
            template: template.to_owned(),
            page_limit,
            ..old
        })?;
    }
    library(app)
}

/// Applies a whole-bank edit (new section, skills line/items, summary, contact) as a new bank revision, cascading
/// skills removals to affected masters.
pub fn edit_bank(app: &App, edit: BankEdit) -> Result<Library> {
    {
        let store = lock(&app.store);
        let (_, mut bank) = store.bank()?.ok_or_else(AppError::no_bank)?;
        let mut masters: Vec<Master> = store.masters()?.into_iter().map(|(_, m)| m).collect();
        let before = masters.clone();
        match edit {
            BankEdit::AddSection {
                section_kind,
                title,
            } => {
                bank_ops::add_section(&mut bank, section_kind.into(), &title)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::RenameSection { section, title } => {
                bank_ops::rename_section(&mut bank, &section, &title)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::RemoveSection { section } => {
                bank_ops::remove_section(&mut bank, &mut masters, &section)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::RemoveEntry { entry } => {
                bank_ops::remove_entry(&mut bank, &mut masters, &entry)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::AddSkills {
                group,
                section,
                label,
                items,
            } => {
                let target = match group.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(id) => SkillTarget::Group(id),
                    None => SkillTarget::ByLabel {
                        section: section.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                        label: label.as_deref().unwrap_or(""),
                    },
                };
                bank_ops::add_skills(&mut bank, target, &items)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::RenameSkillGroup { group, label } => {
                bank_ops::rename_skill_group(&mut bank, &group, &label)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::RemoveSkillGroup { group } => {
                bank_ops::remove_skill_group(&mut bank, &mut masters, &group)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::RemoveSkills { group, items } => {
                bank_ops::remove_skills(&mut bank, &mut masters, &group, &items)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::SetSummary { text } => {
                bank_ops::set_summary(&mut bank, &text)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::UpsertContact { items } => {
                let contacts: Vec<Contact> = items
                    .into_iter()
                    .map(|c| Contact {
                        text: c.text,
                        url: c.url,
                    })
                    .collect();
                bank_ops::upsert_contact(&mut bank, &contacts)
                    .map_err(|e| AppError::other(e.to_string()))?;
            }
            BankEdit::RemoveContact { query } => {
                bank_ops::remove_contact(&mut bank, &query);
            }
        }
        store.put_bank(&bank)?;
        for (m, was) in masters.iter().zip(&before) {
            if m != was {
                store.put_master(m)?;
            }
        }
    }
    library(app)
}

/// Creates a new master resume track (blank or cloned from `copy_from`).
pub fn create_master(
    app: &App,
    title: &str,
    template: Option<&str>,
    page_limit: u32,
    copy_from: Option<&str>,
) -> Result<Library> {
    let template = template
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_TEMPLATE);
    if !crate::templates::exists(app, template)? {
        return Err(AppError::other(format!("There's no template “{template}”")));
    }
    {
        let store = lock(&app.store);
        let (_, bank) = store.bank()?.ok_or_else(AppError::no_bank)?;
        let existing: Vec<Master> = store.masters()?.into_iter().map(|(_, m)| m).collect();
        let ids: Vec<String> = existing.iter().map(|m| m.id.clone()).collect();
        let source = match copy_from.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => Some(
                existing
                    .iter()
                    .find(|m| m.id == id)
                    .ok_or_else(|| AppError::missing(format!("There's no resume “{id}”")))?,
            ),
            None => None,
        };
        let created = master_ops::create_master(&ids, title, template, page_limit, source)
            .map_err(|e| AppError::other(e.to_string()))?;
        resolve(&bank, &created)?;
        store.put_master(&created)?;
    }
    library(app)
}

/// Edits a master resume's selections and ordering directly without tailoring to a job posting (new master revision).
pub fn edit_master(app: &App, master_id: &str, edit: MasterEdit) -> Result<Library> {
    {
        let store = lock(&app.store);
        let (_, bank) = store.bank()?.ok_or_else(AppError::no_bank)?;
        let (_, mut master) = store
            .master(master_id)?
            .ok_or_else(|| AppError::missing("This master was deleted"))?;
        apply_master_edit(&bank, &mut master, edit)?;
        resolve(&bank, &master)?;
        store.put_master(&master)?;
    }
    library(app)
}

/// Renders a master resume directly to SVG pages for live preview without a job posting.
pub fn preview_master(app: &App, master_id: &str) -> Result<MasterPreview> {
    let (bank, master) = {
        let store = lock(&app.store);
        let (_, bank) = store.bank()?.ok_or_else(AppError::no_bank)?;
        let (_, master) = store
            .master(master_id)?
            .ok_or_else(|| AppError::missing("This master was deleted"))?;
        (bank, master)
    };
    let json = serde_json::to_string(&resolve(&bank, &master)?)?;
    let (pages, page_count) = app.with_renderer(&master, |r| {
        let rendered = r.render(&json, false)?;
        Ok((rendered.svgs(), rendered.metrics.pages))
    })?;
    Ok(MasterPreview {
        master_id: master.id,
        title: master.title,
        template: master.template,
        pages,
        page_count,
        page_limit: master.page_limit,
    })
}

fn apply_master_edit(bank: &resume_core::Bank, master: &mut Master, edit: MasterEdit) -> Result<()> {
    let to_bullets = |bs: Vec<MasterBulletPick>| -> Vec<MasterBullet> {
        bs.into_iter()
            .map(|b| MasterBullet {
                id: b.id,
                variant: b.variant.map(|v| v as usize),
            })
            .collect()
    };
    match edit {
        MasterEdit::Rename { title } => master_ops::rename_master(master, &title),
        MasterEdit::IncludeSection {
            section,
            after_section,
        } => master_ops::include_section(bank, master, &section, after_section.as_deref()),
        MasterEdit::ExcludeSection { section } => {
            master_ops::exclude_section(master, &section);
            Ok(())
        }
        MasterEdit::SetSectionTitle { section, title } => {
            master_ops::set_section_title(master, &section, title.as_deref())
        }
        MasterEdit::IncludeEntry {
            entry,
            bullets,
            after_section,
            after_entry,
        } => {
            let picks = bullets.map(to_bullets);
            master_ops::include_entry(
                bank,
                master,
                &entry,
                picks.as_deref(),
                after_section.as_deref(),
                after_entry.as_deref(),
            )
        }
        MasterEdit::ExcludeEntry { entry } => {
            master_ops::exclude_entry(master, &entry);
            Ok(())
        }
        MasterEdit::SetEntryBullets { entry, bullets } => {
            master_ops::set_entry_bullets(bank, master, &entry, &to_bullets(bullets))
        }
        MasterEdit::IncludeBullet { bullet, variant } => {
            master_ops::include_bullet(bank, master, &bullet, variant.map(|v| v as usize))
        }
        MasterEdit::ExcludeBullet { bullet } => {
            master_ops::exclude_bullet(master, &bullet);
            Ok(())
        }
        MasterEdit::SetSkills {
            group,
            add,
            remove,
            after_section,
        } => master_ops::set_master_skills(
            bank,
            master,
            &group,
            &add,
            &remove,
            after_section.as_deref(),
        ),
        MasterEdit::ReorderSections { order } => {
            master_ops::reorder_sections(master, &order);
            Ok(())
        }
        MasterEdit::ReorderEntries { section, order } => {
            master_ops::reorder_entries(master, &section, &order)
        }
        MasterEdit::ReorderGroups { section, order } => {
            master_ops::reorder_groups(master, &section, &order)
        }
    }
    .map_err(|e| AppError::other(e.to_string()))
}

/// `experience`, `skills`…, as the bank's JSON names the kind.
fn kind_name(k: SectionKind) -> &'static str {
    match k {
        SectionKind::Summary => "summary",
        SectionKind::Experience => "experience",
        SectionKind::Projects => "projects",
        SectionKind::Education => "education",
        SectionKind::Skills => "skills",
        SectionKind::Certifications => "certifications",
        SectionKind::Custom => "custom",
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use resume_core::{Resume, migrate_v1};

    use super::*;
    use crate::dto::{ContactItem, SectionKindDto};
    use crate::entry;
    use crate::export;
    use crate::settings;

    fn seeded_app(name: &str) -> (App, std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("gliide-library-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = App::open(&dir, Box::new(|_| {})).unwrap();

        let export_dir = dir.join("exports");
        let mut s = settings::get_settings(&app);
        s.export_dir = export_dir.display().to_string();
        settings::set_settings(&app, s).unwrap();

        let v1: Resume =
            serde_json::from_str(include_str!("../../../fixtures/banks/jane-doe.v1.json")).unwrap();
        let migrated = migrate_v1(&v1);
        let master_id = migrated.master.id.clone();
        {
            let store = lock(&app.store);
            store.put_bank(&migrated.bank).unwrap();
            store.put_master(&migrated.master).unwrap();
        }
        (app, dir, master_id)
    }

    #[test]
    fn bank_and_master_edits_preview_and_export_master_pdf() {
        let (app, dir, master_id) = seeded_app("e2e");

        // 1. Add Certifications section to bank and an entry inside it.
        let lib = edit_bank(
            &app,
            BankEdit::AddSection {
                section_kind: SectionKindDto::Certifications,
                title: "Certifications".into(),
            },
        )
        .unwrap();
        let cert_sec = lib
            .sections
            .iter()
            .find(|s| s.kind == "certifications")
            .expect("certifications section created")
            .id
            .clone();
        let edu_sec = lib
            .sections
            .iter()
            .find(|s| s.kind == "education")
            .expect("education section present")
            .id
            .clone();

        let cert_entry =
            entry::add_entry(&app, &cert_sec, "AWS Certified Solutions Architect").unwrap();

        // 2. Add skills to bank, update summary and contact.
        let lib = edit_bank(
            &app,
            BankEdit::AddSkills {
                group: None,
                section: None,
                label: Some("Cloud & Infra".into()),
                items: vec!["Terraform".into(), "Kubernetes".into()],
            },
        )
        .unwrap();
        let skills_sec = lib
            .sections
            .iter()
            .find(|s| s.kind == "skills")
            .expect("skills section present");
        let cloud_group = skills_sec
            .entries
            .iter()
            .find(|e| e.name == "Cloud & Infra")
            .expect("new skill group present")
            .id
            .clone();

        edit_bank(
            &app,
            BankEdit::UpsertContact {
                items: vec![ContactItem {
                    text: "github.com/janedoe".into(),
                    url: "https://github.com/janedoe".into(),
                }],
            },
        )
        .unwrap();

        // 3. Include certification entry on master below Education, and add Terraform to master skills.
        edit_master(
            &app,
            &master_id,
            MasterEdit::IncludeEntry {
                entry: cert_entry.clone(),
                bullets: None,
                after_section: Some(edu_sec),
                after_entry: None,
            },
        )
        .unwrap();
        edit_master(
            &app,
            &master_id,
            MasterEdit::SetSkills {
                group: cloud_group.clone(),
                add: vec!["Terraform".into()],
                remove: vec![],
                after_section: None,
            },
        )
        .unwrap();

        // 4. Cascade removal of Terraform from bank removes it cleanly from master too.
        edit_bank(
            &app,
            BankEdit::RemoveSkills {
                group: cloud_group,
                items: vec!["Terraform".into()],
            },
        )
        .unwrap();

        // 5. Clone the master into a second track.
        let lib = create_master(&app, "Cloud Platform", None, 2, Some(&master_id)).unwrap();
        let cloned = lib
            .masters
            .iter()
            .find(|m| m.title == "Cloud Platform")
            .expect("cloned master listed")
            .id
            .clone();

        // 6. Preview the cloned master without any job posting.
        let preview = preview_master(&app, &cloned).unwrap();
        assert_eq!(preview.master_id, cloned);
        assert!(preview.page_count >= 1);
        assert_eq!(preview.pages.len() as u32, preview.page_count);
        assert!(preview.pages[0].contains("<svg"));

        // 7. Export the cloned master directly to PDF and verify file + ATS text layer + collision suffix.
        let exported = export::export_master_pdf(&app, &cloned).unwrap();
        assert_eq!(exported.file_name, "cloud_platform_doe_resume.pdf");
        assert!(Path::new(&exported.path).exists());
        assert!(exported.pages >= 1 && exported.pages <= exported.page_limit);
        assert!(exported.ats_readable);

        let second = export::export_master_pdf(&app, &cloned).unwrap();
        assert_eq!(second.file_name, "cloud_platform_doe_resume-2.pdf");
        assert!(Path::new(&second.path).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
