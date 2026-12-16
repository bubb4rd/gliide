//! Custom Typst templates: user- or agent-authored single-column `.typ` layouts stored in SQLite `settings`
//! (`custom_templates`), compile- and ATS-validated against gliide's template contract (`<pages>`, `<bullet>`,
//! `<group>`, `highlight=1`, `mode=measure`, PDF read-back) before saving.

use std::collections::HashSet;

use chrono::{SecondsFormat, Utc};
use resume_core::{Bank, Master, resolve};
use resume_pipeline::PipelineError;
use resume_render::{Manifest, Template, TemplateCheck, validate_template};
use serde::{Deserialize, Serialize};

use crate::dto::TemplateRow;
use crate::error::{AppError, Result};
use crate::state::{App, DEFAULT_TEMPLATE, lock};

/// Key in `settings` holding the `Vec<CustomTemplate>` JSON array.
pub const CUSTOM_TEMPLATES_KEY: &str = "custom_templates";

/// A minimal sample resume JSON used when validating a template before any bank exists.
const SAMPLE_RESUME_JSON: &str = r#"{
  "name": "Alex Rivera",
  "contact": [
    { "text": "alex@example.com", "url": "mailto:alex@example.com" },
    { "text": "github.com/arivera", "url": "https://github.com/arivera" }
  ],
  "sections": [
    {
      "id": "work",
      "kind": "experience",
      "title": "EXPERIENCE",
      "entries": [
        {
          "id": "acme",
          "name": "Acme Corp",
          "url": "",
          "place": "Austin, TX",
          "dates": "May 2024 – Present",
          "subtitle": "Systems Engineer",
          "notes": [],
          "bullets": [
            { "id": "acme.1", "text": "Automated Linux server patching and monitoring across 120 production hosts." }
          ]
        }
      ],
      "groups": []
    },
    {
      "id": "skills",
      "kind": "skills",
      "title": "SKILLS & CERTIFICATIONS",
      "entries": [],
      "groups": [
        { "id": "certs", "label": "Certifications", "items": ["CompTIA Security+"] }
      ]
    }
  ]
}"#;

/// One user- or agent-created Typst resume template persisted in SQLite `settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomTemplate {
    /// Unique slug id (never collides with `Template::BUILT_IN`).
    pub id: String,
    /// Human-readable display name (e.g. `"Compact Serif"`).
    pub name: String,
    /// Built-in template this layout derives its cover letter letterhead from (`"classic-serif"` or `"modern-sans"`).
    #[serde(default = "default_base")]
    pub base_template: String,
    /// Full Typst `resume.typ` source.
    pub source: String,
    #[serde(default = "default_true")]
    pub ats_safe: bool,
    #[serde(default = "default_one")]
    pub columns: u32,
    #[serde(default)]
    pub updated_at: String,
}

fn default_base() -> String {
    DEFAULT_TEMPLATE.to_owned()
}
fn default_true() -> bool {
    true
}
fn default_one() -> u32 {
    1
}

impl CustomTemplate {
    pub fn to_render_template(&self) -> Template {
        Template {
            source: self.source.clone(),
            manifest: Manifest {
                name: self.id.clone(),
                ats_safe: self.ats_safe,
                columns: self.columns.max(1),
            },
        }
    }
}

/// Lists all stored custom templates.
pub fn list_custom(app: &App) -> Result<Vec<CustomTemplate>> {
    Ok(lock(&app.store)
        .setting::<Vec<CustomTemplate>>(CUSTOM_TEMPLATES_KEY)?
        .unwrap_or_default())
}

/// Finds a stored custom template by `id`.
pub fn get_custom(app: &App, id: &str) -> Result<Option<CustomTemplate>> {
    Ok(list_custom(app)?.into_iter().find(|t| t.id == id))
}

/// Returns whether `id` names either a built-in or stored custom template.
pub fn exists(app: &App, id: &str) -> Result<bool> {
    if Template::BUILT_IN.contains(&id) {
        return Ok(true);
    }
    Ok(list_custom(app)?.iter().any(|t| t.id == id))
}

/// Resolves a resume [`Template`] by `name` (built-in first, then stored custom template).
pub fn resolve_template(app: &App, name: &str) -> Result<Template> {
    if let Some(t) = Template::built_in(name) {
        return Ok(t);
    }
    if let Some(ct) = get_custom(app, name)? {
        return Ok(ct.to_render_template());
    }
    Err(AppError::from(PipelineError::UnknownTemplate(
        name.to_owned(),
    )))
}

/// Resolves a cover-letter [`Template`] for `name`: built-in letter when built-in, else the custom template's
/// `base_template` letter, else the default template's letter.
pub fn resolve_letter_template(app: &App, name: &str) -> Result<Template> {
    if let Some(letter) = Template::built_in_letter(name) {
        return Ok(letter);
    }
    if let Some(ct) = get_custom(app, name)? {
        if let Some(letter) = Template::built_in_letter(&ct.base_template) {
            return Ok(letter);
        }
        return Ok(Template::built_in_letter(DEFAULT_TEMPLATE)
            .expect("default template has a cover letter"));
    }
    Err(AppError::other(format!("There's no template “{name}”")))
}

/// Generates a unique slug id for a new custom template that collides with neither `Template::BUILT_IN` nor any
/// existing custom template id.
pub fn unique_id(existing: &[CustomTemplate], desired: &str) -> String {
    let mut taken: HashSet<&str> = Template::BUILT_IN.into_iter().collect();
    taken.extend(existing.iter().map(|t| t.id.as_str()));
    let mut base = String::new();
    let mut dash = false;
    for ch in desired.chars() {
        if ch.is_ascii_alphanumeric() {
            if dash && !base.is_empty() {
                base.push('-');
            }
            dash = false;
            base.push(ch.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    if base.is_empty() {
        base = "custom-template".to_owned();
    }
    if !taken.contains(base.as_str()) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|cand| !taken.contains(cand.as_str()))
        .expect("infinite candidate sequence")
}

/// Compiles and validates `tpl` against the user's current resume (or a sample resume if no bank exists), ensuring
/// `<pages>`, `<bullet>`, `<group>`, `highlight=1`, `mode=measure`, and ATS `pdf_text` read-back all succeed.
pub fn check_template(
    tpl: &CustomTemplate,
    bank: Option<&Bank>,
    masters: &[Master],
) -> Result<TemplateCheck> {
    if tpl.name.trim().is_empty() {
        return Err(AppError::other("A template needs a name"));
    }
    if tpl.source.trim().is_empty() {
        return Err(AppError::other("A template needs Typst source code"));
    }
    let sample_json = match (bank, masters.first()) {
        (Some(b), Some(m)) => match resolve(b, m) {
            Ok(res) if !res.sections.is_empty() => serde_json::to_string(&res)?,
            _ => SAMPLE_RESUME_JSON.to_owned(),
        },
        _ => SAMPLE_RESUME_JSON.to_owned(),
    };
    let render_tpl = tpl.to_render_template();
    validate_template(&render_tpl, &sample_json)
        .map_err(|e| AppError::other(format!("Template failed Typst validation: {e}")))
}

/// Persists `tpl` (upserting by `id`) and invalidates warm renderers & rendered page caches for it.
pub fn put_custom(app: &App, mut tpl: CustomTemplate) -> Result<CustomTemplate> {
    if Template::BUILT_IN.contains(&tpl.id.as_str()) {
        return Err(AppError::other(format!(
            "Built-in template “{}” can't be overwritten; create a custom copy instead",
            tpl.id
        )));
    }
    if tpl.base_template.trim().is_empty()
        || !Template::BUILT_IN.contains(&tpl.base_template.as_str())
    {
        tpl.base_template = DEFAULT_TEMPLATE.to_owned();
    }
    tpl.updated_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    {
        let store = lock(&app.store);
        let mut all = store
            .setting::<Vec<CustomTemplate>>(CUSTOM_TEMPLATES_KEY)?
            .unwrap_or_default();
        if let Some(slot) = all.iter_mut().find(|t| t.id == tpl.id) {
            *slot = tpl.clone();
        } else {
            all.push(tpl.clone());
        }
        store.put_setting(CUSTOM_TEMPLATES_KEY, &all)?;
    }
    app.invalidate_template(&tpl.id);
    Ok(tpl)
}

/// Deletes custom template `id` and invalidates its cached renderer. Unless `force` is true, refuses to delete a
/// template still assigned to any master resume. Returns the deleted template when present.
pub fn delete_custom(app: &App, id: &str, force: bool) -> Result<Option<CustomTemplate>> {
    if Template::BUILT_IN.contains(&id) {
        return Err(AppError::other(format!(
            "Built-in template “{id}” can't be deleted"
        )));
    }
    let removed = {
        let store = lock(&app.store);
        if !force {
            for (_, m) in store.masters()? {
                if m.template == id {
                    return Err(AppError::other(format!(
                        "Template “{id}” is used by “{}”; switch that resume's template first",
                        m.title
                    )));
                }
            }
        }
        let mut all = store
            .setting::<Vec<CustomTemplate>>(CUSTOM_TEMPLATES_KEY)?
            .unwrap_or_default();
        let before = all.len();
        let mut removed = None;
        all.retain(|t| {
            if t.id == id {
                removed = Some(t.clone());
                false
            } else {
                true
            }
        });
        if all.len() != before {
            store.put_setting(CUSTOM_TEMPLATES_KEY, &all)?;
        }
        removed
    };
    if removed.is_some() {
        app.invalidate_template(id);
    }
    Ok(removed)
}

/// Built-in templates followed by stored custom templates, formatted for the UI and menus.
pub fn all_rows(app: &App) -> Result<Vec<TemplateRow>> {
    let mut rows: Vec<TemplateRow> = Template::BUILT_IN
        .into_iter()
        .filter_map(Template::built_in)
        .map(|t| {
            let words = t.manifest.name.replace('-', " ");
            let mut cs = words.chars();
            let name = cs
                .next()
                .map(|c| c.to_uppercase().chain(cs).collect())
                .unwrap_or_default();
            TemplateRow {
                id: t.manifest.name,
                name,
                ats_safe: t.manifest.ats_safe,
                custom: false,
                base_template: None,
            }
        })
        .collect();
    for ct in list_custom(app)? {
        rows.push(TemplateRow {
            id: ct.id,
            name: ct.name,
            ats_safe: ct.ats_safe,
            custom: true,
            base_template: Some(ct.base_template),
        });
    }
    Ok(rows)
}
