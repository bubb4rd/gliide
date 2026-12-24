//! Home workspace agent: turns a free-form user message into reviewable, structured workspace actions across the
//! experience bank, master resumes (without job tailoring), applications/rounds, and stories.
//!
//! All calls remain stateless over `Llm::structured` with a flat, strict JSON Schema compatible with Claude Code,
//! Codex, and Antigravity.

use std::collections::HashSet;
use std::fmt::Write as _;

use resume_core::bank::{Bank, SectionKind};
use resume_core::master::Master;
use serde::{Deserialize, Serialize};

use crate::{Call, Llm, LlmError, Schema, Structured};

/// The Home agent system prompt (`prompts/home.md`).
pub const PROMPT: &str = include_str!("../../../prompts/home.md");
/// The reply's schema (`prompts/home.schema.json`).
pub const SCHEMA: &str = include_str!("../../../prompts/home.schema.json");

/// Soft character budget for the packed `<bank>` block before distant entries are summarized.
const BANK_CHAR_BUDGET: usize = 12_000;
/// Maximum recent applications packed into `<applications>`.
const MAX_APPLICATIONS: usize = 15;
/// Maximum prior turns packed into `<history>`.
const MAX_HISTORY_TURNS: usize = 6;

pub fn schema() -> Schema {
    Schema::parse(SCHEMA).expect("prompts/home.schema.json is a valid schema")
}

/// Master resume summary passed into `<masters>`.
#[derive(Clone, Copy, Debug)]
pub struct HomeMasterSummary<'a> {
    pub master: &'a Master,
    pub pages: u32,
}

/// Active application summary passed into `<applications>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeAppSummary {
    pub id: String,
    pub company: String,
    pub role: String,
    pub status: String,
    pub next_round: Option<String>,
}

/// Story summary passed into `<stories>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeStorySummary {
    pub id: String,
    pub title: String,
    pub entry_id: Option<String>,
    pub themes: Vec<String>,
}

/// Earlier turn summary passed into `<history>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeTurnSummary {
    pub ask: String,
    pub reply: String,
    pub actions_summary: Vec<String>,
}

/// Explicit `@` mention or `"` quote passed into `<mentions>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeMentionSummary {
    pub kind: String,
    pub id: String,
    pub label: String,
}

/// Template summary passed into `<templates>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeTemplateSummary {
    pub id: String,
    pub name: String,
    pub custom: bool,
    pub base_template: Option<String>,
    pub ats_safe: bool,
    /// Optional Typst source packed when the user asks to create or customize a template.
    pub source: Option<String>,
}

/// Top missing requirement across stored job postings passed into `<top_gaps>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeGapSummary {
    pub term: String,
    pub kind: String,
    pub postings: u32,
}

/// Extracted text from a local exported resume PDF referenced in the user's message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeAttachedPdf {
    pub file_name: String,
    pub text: String,
}

/// One captured page of a remembered external profile (e.g. `"main"` or `"details/skills"`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeProfilePageSummary {
    pub section_key: String,
    pub url: String,
    pub title: String,
    pub captured_at: String,
    pub truncations: Vec<String>,
    /// Full captured text when expanded for profile coaching; `None` when summarized.
    pub text: Option<String>,
    pub char_count: usize,
}

/// A remembered external profile (LinkedIn, GitHub, portfolio, etc.) clipped via the browser extension.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeProfileSummary {
    pub id: String,
    pub platform: String,
    pub label: String,
    pub canonical_url: String,
    pub captured_at: String,
    pub pages: Vec<HomeProfilePageSummary>,
}

/// Full input context packed for one Home agent turn.
#[derive(Clone, Copy, Debug)]
pub struct HomeInput<'a> {
    /// Local date, weekday, and timezone offset (e.g. `2026-12-14 (Monday), -06:00, America/Chicago`).
    pub today: &'a str,
    pub bank: Option<&'a Bank>,
    pub masters: &'a [HomeMasterSummary<'a>],
    pub templates: &'a [HomeTemplateSummary],
    pub top_gaps: &'a [HomeGapSummary],
    pub attached_pdfs: &'a [HomeAttachedPdf],
    pub profiles: &'a [HomeProfileSummary],
    pub applications: &'a [HomeAppSummary],
    pub stories: &'a [HomeStorySummary],
    pub history: &'a [HomeTurnSummary],
    pub mentions: &'a [HomeMentionSummary],
    pub message: &'a str,
}

/// Packs all workspace context tags cleanly for `Llm::structured`.
pub fn input(i: &HomeInput<'_>) -> String {
    let mut s = String::with_capacity(8192);
    let _ = writeln!(s, "<today>\n{}\n</today>", i.today.trim());

    s.push_str("<bank>\n");
    match i.bank {
        Some(bank) => pack_bank(&mut s, bank, i.mentions, i.message),
        None => s.push_str("none (no resume imported yet)\n"),
    }
    s.push_str("</bank>\n");

    s.push_str("<masters>\n");
    if i.masters.is_empty() {
        s.push_str("none\n");
    } else {
        for m in i.masters {
            let _ = writeln!(
                s,
                "[{}] {} | template={} | page_limit={} | pages={}",
                m.master.id, m.master.title, m.master.template, m.master.page_limit, m.pages
            );
            for sec in &m.master.sections {
                let mut parts: Vec<String> = Vec::new();
                for e in &sec.entries {
                    let bs: Vec<String> = e
                        .bullets
                        .iter()
                        .map(|b| match b.variant {
                            Some(v) => format!("{}@v{v}", b.id),
                            None => b.id.clone(),
                        })
                        .collect();
                    if bs.is_empty() {
                        parts.push(e.id.clone());
                    } else {
                        parts.push(format!("{}({})", e.id, bs.join(",")));
                    }
                }
                for g in &sec.groups {
                    parts.push(format!("{}[{}]", g.id, g.items.join(", ")));
                }
                match sec.title.as_deref().filter(|t| !t.trim().is_empty()) {
                    Some(heading) => {
                        let _ = writeln!(
                            s,
                            "  sec [{}] (heading={heading:?}): {}",
                            sec.id,
                            parts.join("; ")
                        );
                    }
                    None => {
                        let _ = writeln!(s, "  sec [{}]: {}", sec.id, parts.join("; "));
                    }
                }
            }
        }
    }
    s.push_str("</masters>\n");

    s.push_str("<templates>\n");
    if i.templates.is_empty() {
        s.push_str("none\n");
    } else {
        for t in i.templates {
            let origin = if t.custom { "custom" } else { "built-in" };
            let _ = write!(s, "[{}] {} ({origin}", t.id, t.name);
            if let Some(base) = t.base_template.as_deref().filter(|b| !b.is_empty()) {
                let _ = write!(s, ", base={base}");
            }
            if t.ats_safe {
                s.push_str(", ats-safe");
            }
            s.push_str(")\n");
            if let Some(src) = t.source.as_deref().filter(|src| !src.trim().is_empty()) {
                let _ = writeln!(s, "```typst\n{}\n```", src.trim());
            }
        }
    }
    s.push_str("</templates>\n");

    if !i.top_gaps.is_empty() {
        s.push_str("<top_gaps>\n");
        for g in i.top_gaps {
            let _ = writeln!(
                s,
                "- {} ({}, missing on masters in {} postings)",
                g.term, g.kind, g.postings
            );
        }
        s.push_str("</top_gaps>\n");
    }

    if !i.attached_pdfs.is_empty() {
        s.push_str("<attached_pdfs>\n");
        for pdf in i.attached_pdfs {
            let _ = writeln!(s, "### {}\n{}", pdf.file_name, pdf.text.trim());
        }
        s.push_str("</attached_pdfs>\n");
    }

    s.push_str("<profiles>\n");
    if i.profiles.is_empty() {
        s.push_str("none (no external profiles clipped yet)\n");
    } else {
        for p in i.profiles {
            let page_keys: Vec<&str> = p.pages.iter().map(|pg| pg.section_key.as_str()).collect();
            let _ = writeln!(
                s,
                "[{}] {} | platform={} | url={} | captured_at={} | pages={}",
                p.id,
                p.label,
                p.platform,
                p.canonical_url,
                p.captured_at,
                page_keys.join(", ")
            );
            for pg in &p.pages {
                if !pg.truncations.is_empty() {
                    for tr in &pg.truncations {
                        let _ = writeln!(s, "  TRUNCATED ON PAGE ({}): {tr}", pg.section_key);
                    }
                }
                if let Some(text) = pg.text.as_deref().filter(|t| !t.trim().is_empty()) {
                    let _ = writeln!(
                        s,
                        "  ### [{}] {} (captured_at={}, url={})",
                        pg.section_key, pg.title, pg.captured_at, pg.url
                    );
                    let _ = writeln!(s, "{}", text.trim());
                } else {
                    let _ = writeln!(
                        s,
                        "  page [{}]: {} ({} chars, captured_at={} — omitted unless asked about this profile)",
                        pg.section_key, pg.title, pg.char_count, pg.captured_at
                    );
                }
            }
        }
    }
    s.push_str("</profiles>\n");

    s.push_str("<applications>\n");
    if i.applications.is_empty() {
        s.push_str("none\n");
    } else {
        for a in i.applications.iter().take(MAX_APPLICATIONS) {
            let _ = write!(s, "[{}] {} | {} | {}", a.id, a.company, a.role, a.status);
            if let Some(next) = a.next_round.as_deref().filter(|n| !n.trim().is_empty()) {
                let _ = write!(s, " | next: {next}");
            }
            s.push('\n');
        }
    }
    s.push_str("</applications>\n");

    s.push_str("<stories>\n");
    if i.stories.is_empty() {
        s.push_str("none\n");
    } else {
        for st in i.stories {
            let _ = write!(s, "[{}] {}", st.id, st.title);
            if let Some(eid) = st.entry_id.as_deref().filter(|e| !e.trim().is_empty()) {
                let _ = write!(s, " | entry={eid}");
            }
            if !st.themes.is_empty() {
                let _ = write!(s, " | themes={}", st.themes.join(", "));
            }
            s.push('\n');
        }
    }
    s.push_str("</stories>\n");

    s.push_str("<history>\n");
    if i.history.is_empty() {
        s.push_str("none\n");
    } else {
        let start = i.history.len().saturating_sub(MAX_HISTORY_TURNS);
        for (idx, h) in i.history[start..].iter().enumerate() {
            let _ = writeln!(s, "Turn {}:", start + idx + 1);
            let _ = writeln!(s, "  user: {}", h.ask.trim());
            let _ = writeln!(s, "  assistant: {}", h.reply.trim());
            for a in &h.actions_summary {
                let _ = writeln!(s, "  action: {a}");
            }
        }
    }
    s.push_str("</history>\n");

    s.push_str("<mentions>\n");
    if i.mentions.is_empty() {
        s.push_str("none\n");
    } else {
        for m in i.mentions {
            let _ = writeln!(s, "- ({}) [{}] {}", m.kind, m.id, m.label);
        }
    }
    s.push_str("</mentions>\n");

    let _ = writeln!(s, "<message>\n{}\n</message>", i.message.trim());
    s
}

fn pack_bank(out: &mut String, bank: &Bank, mentions: &[HomeMentionSummary], message: &str) {
    let full = render_bank(bank, None);
    if full.len() <= BANK_CHAR_BUDGET {
        out.push_str(&full);
        return;
    }
    let mentioned_ids: HashSet<&str> = mentions.iter().map(|m| m.id.as_str()).collect();
    let msg_lower = message.to_lowercase();
    let tokens: Vec<&str> = msg_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .collect();
    let mut expanded: HashSet<&str> = HashSet::new();
    for sec in &bank.sections {
        let sec_hit = mentioned_ids.contains(sec.id.as_str());
        for e in &sec.entries {
            let hay = format!("{} {} {}", e.name, e.subtitle, e.tags.join(" ")).to_lowercase();
            let hit = sec_hit
                || mentioned_ids.contains(e.id.as_str())
                || e.bullets
                    .iter()
                    .any(|b| mentioned_ids.contains(b.id.as_str()))
                || tokens.iter().any(|t| hay.contains(t));
            if hit {
                expanded.insert(e.id.as_str());
            }
        }
    }
    out.push_str(&render_bank(bank, Some(&expanded)));
}

fn render_bank(bank: &Bank, expanded_entries: Option<&HashSet<&str>>) -> String {
    let mut s = String::with_capacity(4096);
    let _ = writeln!(s, "Name: {}", bank.name);
    if !bank.contact.is_empty() {
        s.push_str("Contact: ");
        for (i, c) in bank.contact.iter().enumerate() {
            if i > 0 {
                s.push_str(" | ");
            }
            if c.url.is_empty() {
                s.push_str(&c.text);
            } else {
                let _ = write!(s, "{} ({})", c.text, c.url);
            }
        }
        s.push('\n');
    }
    for sec in &bank.sections {
        let _ = writeln!(s, "## [{}] ({}) {}", sec.id, kind_str(sec.kind), sec.title);
        for e in &sec.entries {
            let mut head = Vec::new();
            if !e.name.is_empty() {
                head.push(e.name.as_str());
            }
            if !e.subtitle.is_empty() {
                head.push(e.subtitle.as_str());
            }
            if !e.place.is_empty() {
                head.push(e.place.as_str());
            }
            if !e.dates.is_empty() {
                head.push(e.dates.as_str());
            }
            let _ = writeln!(s, "[{}] {}", e.id, head.join(" · "));
            if !e.url.is_empty() {
                let _ = writeln!(s, "  url: {}", e.url);
            }
            for n in &e.notes {
                if n.label.is_empty() {
                    let _ = writeln!(s, "  note: {}", n.text);
                } else {
                    let _ = writeln!(s, "  note ({}): {}", n.label, n.text);
                }
            }
            let show_details = expanded_entries.is_none_or(|set| set.contains(e.id.as_str()));
            if show_details {
                for b in &e.bullets {
                    let _ = write!(s, "  - [{}] {}", b.id, b.text);
                    if !b.variants.is_empty() {
                        let _ = write!(s, " ({} variants)", b.variants.len());
                    }
                    if !b.skills.is_empty() {
                        let _ = write!(s, " [skills: {}]", b.skills.join(", "));
                    }
                    s.push('\n');
                }
                for (i, f) in e.facts.iter().enumerate() {
                    let _ = writeln!(s, "  - [{}~{}] (fact) {}", e.id, i + 1, f.text);
                }
            } else if !e.bullets.is_empty() || !e.facts.is_empty() {
                let _ = writeln!(
                    s,
                    "  ({} bullets, {} facts — omitted for brevity)",
                    e.bullets.len(),
                    e.facts.len()
                );
            }
        }
        for g in &sec.groups {
            let _ = writeln!(s, "[{}] {}: {}", g.id, g.label, g.items.join(", "));
        }
    }
    s
}

fn kind_str(kind: SectionKind) -> &'static str {
    match kind {
        SectionKind::Summary => "summary",
        SectionKind::Experience => "experience",
        SectionKind::Projects => "projects",
        SectionKind::Education => "education",
        SectionKind::Skills => "skills",
        SectionKind::Certifications => "certifications",
        SectionKind::Custom => "custom",
    }
}

/// Top-level output from the Home workspace agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeReply {
    pub title: String,
    pub reply: String,
    pub actions: Vec<HomeAction>,
    pub skipped: Vec<HomeSkip>,
    pub questions: Vec<String>,
}

/// Discriminator for every workspace action the Home agent can propose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HomeActionKind {
    #[serde(rename = "bank.add_section")]
    BankAddSection,
    #[serde(rename = "bank.edit_section")]
    BankEditSection,
    #[serde(rename = "bank.remove_section")]
    BankRemoveSection,
    #[serde(rename = "bank.add_entry")]
    BankAddEntry,
    #[serde(rename = "bank.edit_entry")]
    BankEditEntry,
    #[serde(rename = "bank.remove_entry")]
    BankRemoveEntry,
    #[serde(rename = "bank.add_bullet")]
    BankAddBullet,
    #[serde(rename = "bank.edit_bullet")]
    BankEditBullet,
    #[serde(rename = "bank.remove_bullet")]
    BankRemoveBullet,
    #[serde(rename = "bank.add_variant")]
    BankAddVariant,
    #[serde(rename = "bank.add_fact")]
    BankAddFact,
    #[serde(rename = "bank.add_skills")]
    BankAddSkills,
    #[serde(rename = "bank.edit_skill_group")]
    BankEditSkillGroup,
    #[serde(rename = "bank.remove_skill_group")]
    BankRemoveSkillGroup,
    #[serde(rename = "bank.remove_skills")]
    BankRemoveSkills,
    #[serde(rename = "bank.set_summary")]
    BankSetSummary,
    #[serde(rename = "bank.edit_contact")]
    BankEditContact,
    #[serde(rename = "master.create")]
    MasterCreate,
    #[serde(rename = "master.delete")]
    MasterDelete,
    #[serde(rename = "master.set_visibility")]
    MasterSetVisibility,
    #[serde(rename = "master.set_options")]
    MasterSetOptions,
    #[serde(rename = "master.export_pdf")]
    MasterExportPdf,
    #[serde(rename = "template.create")]
    TemplateCreate,
    #[serde(rename = "template.edit")]
    TemplateEdit,
    #[serde(rename = "template.delete")]
    TemplateDelete,
    #[serde(rename = "job.add")]
    JobAdd,
    #[serde(rename = "app.update")]
    AppUpdate,
    #[serde(rename = "round.save")]
    RoundSave,
    #[serde(rename = "story.save")]
    StorySave,
    #[serde(rename = "profile.suggest")]
    ProfileSuggest,
    #[serde(rename = "ui.navigate")]
    UiNavigate,
}

/// Flat structured action emitted by `prompts/home.schema.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeAction {
    pub kind: HomeActionKind,
    pub why: String,
    pub target_id: String,
    pub secondary_id: String,
    pub after_id: String,
    pub op: String,
    pub title: String,
    pub subtitle: String,
    pub place: String,
    pub dates: String,
    pub url: String,
    pub text: String,
    pub items: Vec<String>,
    pub remove_items: Vec<String>,
    pub tags: Vec<String>,
    pub number: Option<u32>,
    pub situation: String,
    pub task: String,
    pub action: String,
    pub result: String,
}

impl HomeAction {
    /// Blank action with `kind` and `why`, helpful for tests and Rust-side builders.
    pub fn empty(kind: HomeActionKind, why: impl Into<String>) -> Self {
        Self {
            kind,
            why: why.into(),
            target_id: String::new(),
            secondary_id: String::new(),
            after_id: String::new(),
            op: String::new(),
            title: String::new(),
            subtitle: String::new(),
            place: String::new(),
            dates: String::new(),
            url: String::new(),
            text: String::new(),
            items: Vec::new(),
            remove_items: Vec::new(),
            tags: Vec::new(),
            number: None,
            situation: String::new(),
            task: String::new(),
            action: String::new(),
            result: String::new(),
        }
    }

    fn trim_fields(&mut self) {
        self.why = self.why.trim().to_owned();
        self.target_id = self.target_id.trim().to_owned();
        self.secondary_id = self.secondary_id.trim().to_owned();
        self.after_id = self.after_id.trim().to_owned();
        self.op = self.op.trim().to_owned();
        self.title = self.title.trim().to_owned();
        self.subtitle = self.subtitle.trim().to_owned();
        self.place = self.place.trim().to_owned();
        self.dates = self.dates.trim().to_owned();
        self.url = self.url.trim().to_owned();
        self.text = self.text.trim().to_owned();
        self.items = self
            .items
            .iter()
            .map(|x| x.trim().to_owned())
            .filter(|x| !x.is_empty())
            .collect();
        self.remove_items = self
            .remove_items
            .iter()
            .map(|x| x.trim().to_owned())
            .filter(|x| !x.is_empty())
            .collect();
        self.tags = self
            .tags
            .iter()
            .map(|x| x.trim().to_owned())
            .filter(|x| !x.is_empty())
            .collect();
        self.situation = self.situation.trim().to_owned();
        self.task = self.task.trim().to_owned();
        self.action = self.action.trim().to_owned();
        self.result = self.result.trim().to_owned();
    }
}

/// Something the agent declined or could not perform.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeSkip {
    pub what: String,
    pub why: String,
}

/// Runs the Home workspace agent with `model`, returning the decoded, trimmed [`HomeReply`] and raw [`Structured`]
/// metadata.
pub async fn plan(
    llm: &impl Llm,
    schema: &Schema,
    input: &HomeInput<'_>,
    model: &str,
) -> Result<(HomeReply, Structured), LlmError> {
    let text = self::input(input);
    let output = llm
        .structured(
            Call {
                system: PROMPT,
                input: &text,
                model: Some(model),
            },
            schema,
        )
        .await?;
    match HomeReply::deserialize(&output.value) {
        Ok(mut r) => {
            r.title = r.title.trim().to_owned();
            r.reply = r.reply.trim().to_owned();
            for a in &mut r.actions {
                a.trim_fields();
            }
            for s in &mut r.skipped {
                s.what = s.what.trim().to_owned();
                s.why = s.why.trim().to_owned();
            }
            r.questions = r
                .questions
                .into_iter()
                .map(|q| q.trim().to_owned())
                .filter(|q| !q.is_empty())
                .collect();
            Ok((r, output))
        }
        Err(e) => Err(LlmError::Decode {
            target: "HomeReply",
            message: e.to_string(),
            output,
        }),
    }
}

#[cfg(test)]
mod tests {
    use resume_core::{Resume, migrate_v1};
    use serde_json::json;

    use super::*;

    fn jane() -> (Bank, Master) {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/banks/jane-doe.v1.json"
        );
        let v1: Resume = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let m = migrate_v1(&v1);
        (m.bank, m.master)
    }

    #[test]
    fn schema_compiles() {
        schema();
    }

    #[test]
    fn sample_multi_action_reply_validates_and_decodes() {
        let a0 = HomeAction {
            op: "certifications".into(),
            title: "CERTIFICATIONS".into(),
            ..HomeAction::empty(
                HomeActionKind::BankAddSection,
                "Add a Certifications section to your experience bank.",
            )
        };
        let a1 = HomeAction {
            target_id: "$new:0".into(),
            title: "AWS Certified Solutions Architect – Associate".into(),
            subtitle: "Amazon Web Services".into(),
            dates: "Mar 2026".into(),
            ..HomeAction::empty(
                HomeActionKind::BankAddEntry,
                "Store your AWS certification in the bank.",
            )
        };
        let a2 = HomeAction {
            target_id: "swe".into(),
            secondary_id: "$new:1".into(),
            after_id: "education".into(),
            op: "include_entry".into(),
            ..HomeAction::empty(
                HomeActionKind::MasterSetVisibility,
                "Show the certification on your Software Engineering resume.",
            )
        };
        let value = serde_json::to_value(HomeReply {
            title: "Add AWS cert to SWE".into(),
            reply: "Prepared edits to add AWS SAA to your bank and Software Engineering resume."
                .into(),
            actions: vec![a0, a1, a2],
            skipped: vec![],
            questions: vec!["Want to add a verification URL?".into()],
        })
        .unwrap();

        assert_eq!(schema().errors(&value), Vec::<String>::new());
        let decoded = HomeReply::deserialize(&value).unwrap();
        assert_eq!(decoded.actions.len(), 3);
        assert_eq!(decoded.actions[2].secondary_id, "$new:1");

        // Invalid kind is rejected by the schema.
        let mut bad = value;
        bad["actions"][0]["kind"] = json!("bank.delete_everything");
        assert!(!schema().errors(&bad).is_empty());
    }

    #[test]
    fn input_packs_every_section_and_compacts_huge_banks() {
        let (mut bank, master) = jane();
        let masters = [HomeMasterSummary {
            master: &master,
            pages: 1,
        }];
        let apps = [HomeAppSummary {
            id: "app-1".into(),
            company: "Stripe".into(),
            role: "Software Engineer".into(),
            status: "interviewing".into(),
            next_round: Some("technical 2026-12-16".into()),
        }];
        let stories = [HomeStorySummary {
            id: "story-1".into(),
            title: "Zero-downtime migration".into(),
            entry_id: Some("acme".into()),
            themes: vec!["scale".into()],
        }];
        let history = [HomeTurnSummary {
            ask: "List my resumes".into(),
            reply: "You have 1 resume.".into(),
            actions_summary: vec!["bank.add_skills (accepted)".into()],
        }];
        let mentions = [HomeMentionSummary {
            kind: "entry".into(),
            id: "acme".into(),
            label: "Acme Widgets Co.".into(),
        }];

        let packed = input(&HomeInput {
            today: "2026-12-14 (Monday), -06:00",
            bank: Some(&bank),
            masters: &masters,
            templates: &[HomeTemplateSummary {
                id: "classic-serif".into(),
                name: "Classic serif".into(),
                custom: false,
                base_template: None,
                ats_safe: true,
                source: None,
            }],
            top_gaps: &[HomeGapSummary {
                term: "CompTIA Security+".into(),
                kind: "certification".into(),
                postings: 4,
            }],
            attached_pdfs: &[HomeAttachedPdf {
                file_name: "engine_noc_resume.pdf".into(),
                text: "Jane Q. Doe\nSKILLS\nLanguages: Rust".into(),
            }],
            profiles: &[HomeProfileSummary {
                id: "prof-1".into(),
                platform: "linkedin".into(),
                label: "LinkedIn · Jane Doe".into(),
                canonical_url: "https://www.linkedin.com/in/jane-doe".into(),
                captured_at: "2026-12-23T18:00:00Z".into(),
                pages: vec![HomeProfilePageSummary {
                    section_key: "main".into(),
                    url: "https://www.linkedin.com/in/jane-doe/".into(),
                    title: "Jane Doe | LinkedIn".into(),
                    captured_at: "2026-12-23T18:00:00Z".into(),
                    truncations: vec!["Show all 24 skills".into()],
                    text: Some("Jane Doe\nSoftware Engineer".into()),
                    char_count: 26,
                }],
            }],
            applications: &apps,
            stories: &stories,
            history: &history,
            mentions: &mentions,
            message: "Add AWS cert to Software Engineering",
        });

        for needle in [
            "<today>\n2026-12-14 (Monday), -06:00\n</today>",
            "Name: Jane Q. Doe",
            "<masters>",
            "<templates>",
            "[classic-serif] Classic serif (built-in, ats-safe)",
            "<top_gaps>",
            "CompTIA Security+ (certification, missing on masters in 4 postings)",
            "<attached_pdfs>",
            "### engine_noc_resume.pdf",
            "<profiles>",
            "[prof-1] LinkedIn · Jane Doe | platform=linkedin",
            "TRUNCATED ON PAGE (main): Show all 24 skills",
            "[app-1] Stripe | Software Engineer | interviewing | next: technical 2026-12-16",
            "[story-1] Zero-downtime migration | entry=acme | themes=scale",
            "user: List my resumes",
            "- (entry) [acme] Acme Widgets Co.",
            "<message>\nAdd AWS cert to Software Engineering\n</message>",
        ] {
            assert!(packed.contains(needle), "missing {needle:?} in\n{packed}");
        }

        // Inflate bank past BANK_CHAR_BUDGET and ensure mentioned entry stays expanded while distant entries compact.
        let template_entry = bank.sections[0].entries[0].clone();
        for i in 0..40 {
            let mut copy = template_entry.clone();
            copy.id = format!("distant-{i}");
            copy.name = format!("Distant Corp {i}");
            for (j, b) in copy.bullets.iter_mut().enumerate() {
                b.id = format!("distant-{i}.{j}");
                b.text = "Long distant bullet text describing legacy systems and operations across regions."
                    .repeat(3);
            }
            bank.sections[0].entries.push(copy);
        }
        let compacted = input(&HomeInput {
            today: "2026-12-14 (Monday), -06:00",
            bank: Some(&bank),
            masters: &masters,
            templates: &[],
            top_gaps: &[],
            attached_pdfs: &[],
            profiles: &[],
            applications: &[],
            stories: &[],
            history: &[],
            mentions: &mentions,
            message: "Update Acme bullet",
        });
        assert!(compacted.contains("- [acme.1]"));
        assert!(compacted.contains("omitted for brevity"));
    }
}
