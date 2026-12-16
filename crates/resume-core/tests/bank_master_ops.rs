use resume_core::bank::{Bank, Contact, Note, SectionKind};
use resume_core::bank_ops::{
    BankOpError, BulletDraft, EntryDraft, EntryPatch, SkillTarget, add_entry_full, add_section,
    add_skill_group, add_skills, edit_entry_partial, remove_contact, remove_entry, remove_section,
    remove_skill_group, remove_skills, rename_section, rename_skill_group, set_summary,
    upsert_contact,
};
use resume_core::candidates::bank_candidates;
use resume_core::master::MasterBullet;
use resume_core::master_ops::{
    MasterOpError, create_master, exclude_bullet, exclude_entry, exclude_section, include_bullet,
    include_entry, include_section, rename_master, reorder_entries, reorder_groups,
    reorder_sections, set_entry_bullets, set_master_skills, set_section_title,
};
use resume_core::requirements::{Requirements, Seniority};
use resume_core::variants::add_variant;
use resume_core::{Master, Resume, migrate_v1, resolve};

fn fixture() -> (Bank, Master) {
    let v1: Resume = serde_json::from_str(include_str!("../../../fixtures/banks/jane-doe.v1.json"))
        .expect("fixture v1 resume");
    let m = migrate_v1(&v1);
    (m.bank, m.master)
}

#[test]
fn add_certification_section_and_include_on_master_below_education() {
    let (mut bank, mut master) = fixture();

    let sec = add_section(&mut bank, SectionKind::Certifications, "CERTIFICATIONS").unwrap();
    assert_eq!(sec, "certifications");

    let entry = add_entry_full(
        &mut bank,
        &sec,
        EntryDraft {
            name: "AWS Certified Solutions Architect – Associate".into(),
            subtitle: "Amazon Web Services".into(),
            dates: "Mar 2026".into(),
            url: "https://aws.amazon.com/verify/123".into(),
            tags: vec!["cloud".into(), "aws".into(), "AWS".into()],
            ..Default::default()
        },
    )
    .unwrap();

    // Find education section id so we place certifications right below it.
    let edu_id = bank
        .sections
        .iter()
        .find(|s| s.kind == SectionKind::Education)
        .unwrap()
        .id
        .clone();

    include_entry(&bank, &mut master, &entry, None, Some(&edu_id), None).unwrap();

    let resolved = resolve(&bank, &master).expect("master resolves cleanly");
    let edu_pos = resolved.sections.iter().position(|s| s.id == edu_id).unwrap();
    let cert_pos = resolved.sections.iter().position(|s| s.id == sec).unwrap();
    assert_eq!(cert_pos, edu_pos + 1);
    let cert_entry = &resolved.sections[cert_pos].entries[0];
    assert_eq!(cert_entry.name, "AWS Certified Solutions Architect – Associate");
    assert_eq!(cert_entry.subtitle, "Amazon Web Services");
    assert_eq!(cert_entry.start.as_deref(), Some("2026-03"));
    assert_eq!(cert_entry.end.as_deref(), Some("2026-03"));
}

#[test]
fn add_and_remove_skills_cascades_to_masters() {
    let (mut bank, mut master) = fixture();

    // Add skills by existing label (case-insensitive) and by new label.
    let existing_group = bank
        .sections
        .iter()
        .flat_map(|s| &s.groups)
        .next()
        .unwrap()
        .clone();
    let (gid, added) = add_skills(
        &mut bank,
        SkillTarget::Group(&existing_group.id),
        &["Kubernetes".into(), "kubernetes".into(), "Terraform".into()],
    )
    .unwrap();
    assert_eq!(gid, existing_group.id);
    assert_eq!(added, vec!["Kubernetes", "Terraform"]);

    // Show on master using mixed casing -> canonicalized to bank casing.
    set_master_skills(
        &bank,
        &mut master,
        &gid,
        &["kubernetes".into(), "TERRAFORM".into()],
        &[],
        None,
    )
    .unwrap();
    let r = resolve(&bank, &master).unwrap();
    let mg = r
        .sections
        .iter()
        .flat_map(|s| &s.groups)
        .find(|g| g.id == gid)
        .unwrap();
    assert!(mg.items.contains(&"Kubernetes".to_string()));
    assert!(mg.items.contains(&"Terraform".to_string()));

    // Removing from bank cascades to master so resolve keeps passing.
    let mut masters = vec![master];
    let removed = remove_skills(&mut bank, &mut masters, &gid, &["kubernetes".into()]).unwrap();
    assert_eq!(removed, vec!["Kubernetes"]);
    let r2 = resolve(&bank, &masters[0]).unwrap();
    let mg2 = r2
        .sections
        .iter()
        .flat_map(|s| &s.groups)
        .find(|g| g.id == gid)
        .unwrap();
    assert!(!mg2.items.contains(&"Kubernetes".to_string()));
    assert!(mg2.items.contains(&"Terraform".to_string()));

    // New skills group by label creates a unique group id in the skills section.
    let (new_gid, new_added) = add_skills(
        &mut bank,
        SkillTarget::ByLabel {
            section: None,
            label: "Cloud & Infra",
        },
        &["AWS".into(), "GCP".into()],
    )
    .unwrap();
    assert_eq!(new_gid, "cloud-infra");
    assert_eq!(new_added, vec!["AWS", "GCP"]);

    // Adding a skill not in bank to a master fails with MasterOpError::Skill.
    let err = set_master_skills(
        &bank,
        &mut masters[0],
        &new_gid,
        &["Azure".into()],
        &[],
        None,
    )
    .unwrap_err();
    assert!(matches!(err, MasterOpError::Skill { .. }));
}

#[test]
fn add_entry_full_partial_edit_bullets_variants_and_reordering() {
    let (mut bank, mut master) = fixture();
    let work_id = bank
        .sections
        .iter()
        .find(|s| s.kind == SectionKind::Experience)
        .unwrap()
        .id
        .clone();

    let eid = add_entry_full(
        &mut bank,
        &work_id,
        EntryDraft {
            name: "Northwind Labs".into(),
            subtitle: "Backend Engineer".into(),
            place: "Austin, TX".into(),
            dates: "Jan 2025 – Present".into(),
            bullets: vec![
                BulletDraft {
                    text: "Built event pipeline in Rust processing 4M events/day".into(),
                    skills: vec!["Rust".into(), "rust".into()],
                },
                BulletDraft {
                    text: "Cut p99 query latency from 180ms to 32ms".into(),
                    skills: vec!["PostgreSQL".into()],
                },
            ],
            ..Default::default()
        },
    )
    .unwrap();

    // Add a variant to the first bullet and include the entry on master using that variant.
    let b1 = format!("{eid}.1");
    let b2 = format!("{eid}.2");
    let v_idx = add_variant(
        &mut bank,
        &b1,
        "Engineered Rust event pipeline handling 4M daily events",
    )
    .unwrap();
    assert_eq!(v_idx, 0);

    include_entry(
        &bank,
        &mut master,
        &eid,
        Some(&[
            MasterBullet {
                id: b1.clone(),
                variant: Some(0),
            },
            MasterBullet {
                id: b2.clone(),
                variant: None,
            },
        ]),
        None,
        None,
    )
    .unwrap();

    // Edit dates partially -> updates start/end while keeping name & url intact.
    edit_entry_partial(
        &mut bank,
        &eid,
        EntryPatch {
            dates: Some("Feb 2025 – Dec 2025".into()),
            notes: Some(vec![Note {
                label: "Stack".into(),
                text: "Rust, Postgres".into(),
            }]),
            ..Default::default()
        },
    )
    .unwrap();

    // Put the new entry first in work experience.
    reorder_entries(&mut master, &work_id, std::slice::from_ref(&eid)).unwrap();

    let resolved = resolve(&bank, &master).unwrap();
    let work = resolved.sections.iter().find(|s| s.id == work_id).unwrap();
    assert_eq!(work.entries[0].id, eid);
    assert_eq!(work.entries[0].start.as_deref(), Some("2025-02"));
    assert_eq!(work.entries[0].end.as_deref(), Some("2025-12"));
    assert_eq!(
        work.entries[0].bullets[0].text,
        "Engineered Rust event pipeline handling 4M daily events"
    );

    // Exclude bullet, then re-include it with main text.
    assert!(exclude_bullet(&mut master, &b2));
    assert!(!exclude_bullet(&mut master, &b2));
    include_bullet(&bank, &mut master, &b2, None).unwrap();
    set_entry_bullets(
        &bank,
        &mut master,
        &eid,
        &[MasterBullet {
            id: b2.clone(),
            variant: None,
        }],
    )
    .unwrap();
    assert_eq!(
        resolve(&bank, &master)
            .unwrap()
            .sections
            .iter()
            .find(|s| s.id == work_id)
            .unwrap()
            .entries[0]
            .bullets
            .len(),
        1
    );

    // Exclude entry cleanly.
    assert!(exclude_entry(&mut master, &eid));
    assert!(resolve(&bank, &master).is_ok());
}

#[test]
fn summary_contact_and_master_creation_and_reordering() {
    let (mut bank, mut master) = fixture();

    let (sum_sec, sum_entry) =
        set_summary(&mut bank, "Systems engineer focused on Rust and distributed storage.").unwrap();
    include_entry(&bank, &mut master, &sum_entry, None, None, None).unwrap();

    // Summary auto-inserts at index 0 of the master.
    let resolved = resolve(&bank, &master).unwrap();
    assert_eq!(resolved.sections[0].id, sum_sec);
    assert_eq!(
        resolved.sections[0].entries[0].notes[0].text,
        "Systems engineer focused on Rust and distributed storage."
    );

    // Contact upsert & remove.
    upsert_contact(
        &mut bank,
        &[Contact {
            text: "github.com/janedoe".into(),
            url: "https://github.com/janedoe".into(),
        }],
    )
    .unwrap();
    assert!(bank.contact.iter().any(|c| c.text == "github.com/janedoe"));
    assert!(remove_contact(&mut bank, "github.com/janedoe"));
    assert!(!bank.contact.iter().any(|c| c.text == "github.com/janedoe"));

    // Create a cloned master track and reorder its sections.
    let mut second = create_master(
        &["swe".into()],
        "Software Engineering",
        "modern-sans",
        1,
        Some(&master),
    )
    .unwrap();
    assert_eq!(second.id, "software-engineering");
    assert_eq!(second.sections.len(), master.sections.len());

    let last_id = second.sections.last().unwrap().id.clone();
    reorder_sections(&mut second, std::slice::from_ref(&last_id));
    assert_eq!(second.sections[0].id, last_id);
    assert!(exclude_section(&mut second, &sum_sec));
    include_section(&bank, &mut second, &sum_sec, None).unwrap();
    assert_eq!(second.sections[0].id, sum_sec);
    assert!(resolve(&bank, &second).is_ok());

    // Error guards.
    assert!(matches!(
        add_section(&mut bank, SectionKind::Custom, "   "),
        Err(BankOpError::EmptyTitle)
    ));
    assert!(matches!(
        add_skill_group(&mut bank, Some(&sum_sec), "Tools", &[]),
        Err(BankOpError::NotSkillsSection(_))
    ));
    assert!(matches!(
        create_master(&[], "IT", "classic-serif", 3, None),
        Err(MasterOpError::InvalidPageLimit)
    ));
}

#[test]
fn rename_sections_skill_groups_per_master_overrides_and_cascading_deletes() {
    let (mut bank, mut master) = fixture();
    let skills_sec_id = bank
        .sections
        .iter()
        .find(|s| s.kind == SectionKind::Skills)
        .unwrap()
        .id
        .clone();

    // 1. Rename bank section heading -> reflected on every master without an override.
    rename_section(&mut bank, &skills_sec_id, "SKILLS & CERTIFICATIONS").unwrap();
    let resolved = resolve(&bank, &master).unwrap();
    let sec = resolved
        .sections
        .iter()
        .find(|s| s.id == skills_sec_id)
        .unwrap();
    assert_eq!(sec.title, "SKILLS & CERTIFICATIONS");

    // 2. Per-master section heading override supersedes the bank title, and clearing restores it.
    set_section_title(&mut master, &skills_sec_id, Some("TECHNICAL SKILLS")).unwrap();
    assert_eq!(
        resolve(&bank, &master)
            .unwrap()
            .sections
            .iter()
            .find(|s| s.id == skills_sec_id)
            .unwrap()
            .title,
        "TECHNICAL SKILLS"
    );
    set_section_title(&mut master, &skills_sec_id, Some("")).unwrap();
    assert_eq!(
        resolve(&bank, &master)
            .unwrap()
            .sections
            .iter()
            .find(|s| s.id == skills_sec_id)
            .unwrap()
            .title,
        "SKILLS & CERTIFICATIONS"
    );

    // 3. Add a Certifications skills group, rename it, show on master, and reorder groups.
    let (cert_gid, _) = add_skills(
        &mut bank,
        SkillTarget::ByLabel {
            section: Some(&skills_sec_id),
            label: "Certs",
        },
        &["CompTIA Security+".into()],
    )
    .unwrap();
    rename_skill_group(&mut bank, &cert_gid, "Certifications").unwrap();
    set_master_skills(
        &bank,
        &mut master,
        &cert_gid,
        &["CompTIA Security+".into()],
        &[],
        None,
    )
    .unwrap();
    reorder_groups(&mut master, &skills_sec_id, std::slice::from_ref(&cert_gid)).unwrap();
    let resolved = resolve(&bank, &master).unwrap();
    let skills_sec = resolved
        .sections
        .iter()
        .find(|s| s.id == skills_sec_id)
        .unwrap();
    assert_eq!(skills_sec.groups[0].id, cert_gid);
    assert_eq!(skills_sec.groups[0].label, "Certifications");
    assert_eq!(skills_sec.groups[0].items, vec!["CompTIA Security+"]);

    // 4. Rename master track title.
    rename_master(&mut master, "IT & Security").unwrap();
    assert_eq!(master.title, "IT & Security");

    // 5. Remove skill group cascades cleanly to masters.
    let mut masters = vec![master];
    remove_skill_group(&mut bank, &mut masters, &cert_gid).unwrap();
    assert!(resolve(&bank, &masters[0]).is_ok());

    // 6. Add & remove an entry and a section cascading cleanly to masters.
    let cert_sec = add_section(&mut bank, SectionKind::Certifications, "CERTIFICATIONS").unwrap();
    let cert_eid = add_entry_full(
        &mut bank,
        &cert_sec,
        EntryDraft {
            name: "CompTIA Security+".into(),
            subtitle: "CompTIA".into(),
            ..Default::default()
        },
    )
    .unwrap();
    include_entry(&bank, &mut masters[0], &cert_eid, None, None, None).unwrap();
    assert!(resolve(&bank, &masters[0]).is_ok());

    remove_entry(&mut bank, &mut masters, &cert_eid).unwrap();
    assert!(resolve(&bank, &masters[0]).is_ok());
    assert!(!masters[0].sections.iter().any(|s| s.id == cert_sec));

    remove_section(&mut bank, &mut masters, &cert_sec).unwrap();
    assert!(!bank.sections.iter().any(|s| s.id == cert_sec));
    assert!(resolve(&bank, &masters[0]).is_ok());
}

#[test]
fn bank_candidates_surfaces_certifications_matching_requirements() {
    let (mut bank, master) = fixture();
    let cert_sec = add_section(&mut bank, SectionKind::Certifications, "CERTIFICATIONS").unwrap();
    let cert_eid = add_entry_full(
        &mut bank,
        &cert_sec,
        EntryDraft {
            name: "CompTIA Security+".into(),
            subtitle: "CompTIA".into(),
            dates: "Dec 2026".into(),
            ..Default::default()
        },
    )
    .unwrap();

    // Job posting asks for "Security+" in `certifications` only (not in `skills`).
    let req = Requirements {
        role: "NOC Monitor".into(),
        company: "eNGINE LLC".into(),
        short_role: "noc_monitor".into(),
        location: "Remote".into(),
        seniority: Seniority::Entry,
        skills: vec![],
        title_terms: vec!["NOC".into()],
        years_min: None,
        degree: None,
        certifications: vec!["Security+".into()],
        knockouts: vec![],
    };

    let cands = bank_candidates(&bank, &master, &req, 5);
    assert_eq!(cands, vec![cert_eid]);
}
