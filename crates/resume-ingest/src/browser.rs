//! Postings captured from the user's browser tab by the gliide helper extension (`docs/browser-extension.md`).
//!
//! Runs the same Rust JSON-LD, HTML-to-text, salary and text tidying logic as HTTP ingestion, while preserving the
//! tab's canonical URL and structured metadata even when the host blocks automated HTTP requests.

use resume_core::{Method, Posting};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::boards::clean;
use crate::page;
use crate::text::{html_to_text, tidy_pasted};
use crate::{IngestError, MIN_PAGE_TEXT};

/// Minimum selected text length to treat the user's highlight as the posting text.
const MIN_SELECTION_CHARS: usize = 80;
/// Minimum extracted text length from `main_html` before falling back to `main_text`.
const MIN_HTML_CHARS: usize = 150;
/// Minimum final text length for a browser capture to count as a job posting.
const MIN_BROWSER_TEXT: usize = 80;

/// OpenGraph / page metadata collected from the active tab.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserMeta {
    #[serde(default)]
    pub og_title: Option<String>,
    #[serde(default)]
    pub og_site_name: Option<String>,
    #[serde(default)]
    pub og_url: Option<String>,
}

/// Raw DOM signals sent by the MV3 browser helper extension to `POST /v1/clip`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCapture {
    /// Tab's `location.href`.
    pub url: String,
    /// `<link rel="canonical">` when present.
    #[serde(default)]
    pub canonical_url: Option<String>,
    /// `document.title`.
    #[serde(default)]
    pub page_title: Option<String>,
    /// `window.getSelection().toString()` when the user highlighted text.
    #[serde(default)]
    pub selected_text: Option<String>,
    /// Raw JSON strings from `<script type="application/ld+json">` tags.
    #[serde(default)]
    pub json_ld: Vec<String>,
    /// Sanitized HTML of the posting container.
    #[serde(default)]
    pub main_html: Option<String>,
    /// Rendered `innerText` of the posting container.
    #[serde(default)]
    pub main_text: Option<String>,
    /// Page OpenGraph metadata.
    #[serde(default)]
    pub meta: Option<BrowserMeta>,
    /// Candidate company logo URL from the page (optional; board hosts ignored by logo fetcher).
    #[serde(default)]
    pub logo_url: Option<String>,
}

/// Turns a [`BrowserCapture`] into a [`Posting`] (`Method::Browser`), preserving URL, metadata and salary.
pub fn from_browser(capture: BrowserCapture) -> Result<Posting, IngestError> {
    let source_url = sanitize_url(&capture.url);
    let canonical_url = capture
        .canonical_url
        .as_deref()
        .and_then(sanitize_url)
        .or_else(|| {
            capture
                .meta
                .as_ref()
                .and_then(|m| m.og_url.as_deref())
                .and_then(sanitize_url)
        });

    let ld = page::json_ld_from_strings(&capture.json_ld);
    let meta = capture.meta.as_ref();
    let fallback_title = meta
        .and_then(|m| m.og_title.as_deref())
        .and_then(clean)
        .or_else(|| capture.page_title.as_deref().and_then(clean));
    let fallback_company = meta
        .and_then(|m| m.og_site_name.as_deref())
        .and_then(clean)
        .filter(|name| !is_board_brand(name));

    let selection = capture
        .selected_text
        .as_deref()
        .map(tidy_pasted)
        .filter(|t| t.chars().count() >= MIN_SELECTION_CHARS);

    let (text, title, company, location, salary, ld_url) = if let Some(sel) = selection {
        (
            sel,
            ld.as_ref().and_then(|j| j.title.clone()).or(fallback_title),
            ld.as_ref()
                .and_then(|j| j.company.clone())
                .or(fallback_company),
            ld.as_ref().and_then(|j| j.location.clone()),
            ld.as_ref().and_then(|j| j.salary.clone()),
            ld.as_ref().and_then(|j| j.url.clone()),
        )
    } else if let Some(job) = ld.as_ref().filter(|j| j.text.chars().count() >= MIN_PAGE_TEXT) {
        (
            job.text.clone(),
            job.title.clone().or(fallback_title),
            job.company.clone().or(fallback_company),
            job.location.clone(),
            job.salary.clone(),
            job.url.clone(),
        )
    } else {
        let from_html = capture
            .main_html
            .as_deref()
            .map(html_to_text)
            .filter(|t| t.chars().count() >= MIN_HTML_CHARS);
        let from_text = capture
            .main_text
            .as_deref()
            .map(tidy_pasted)
            .filter(|t| !t.is_empty());

        // Prefer whichever rendered extraction yields cleaner, fuller posting text: HTML gives bullet structure,
        // while `innerText` catches Shadow DOM / custom widgets that `innerHTML` omits.
        let best_text = match (from_html, from_text) {
            (Some(h), Some(t)) if t.chars().count() > h.chars().count().saturating_mul(2) => t,
            (Some(h), _) => h,
            (None, Some(t)) => t,
            (None, None) => String::new(),
        };

        (
            best_text,
            ld.as_ref().and_then(|j| j.title.clone()).or(fallback_title),
            ld.as_ref()
                .and_then(|j| j.company.clone())
                .or(fallback_company),
            ld.as_ref().and_then(|j| j.location.clone()),
            ld.as_ref().and_then(|j| j.salary.clone()),
            ld.as_ref().and_then(|j| j.url.clone()),
        )
    };

    let chars = text.chars().count();
    if chars < MIN_BROWSER_TEXT {
        let host = source_url
            .as_deref()
            .map(crate::site)
            .unwrap_or_else(|| "this page".to_owned());
        return Err(IngestError::TooLittleText { host, chars });
    }

    let url = canonical_url
        .or_else(|| ld_url.as_deref().and_then(sanitize_url))
        .or_else(|| source_url.clone());

    let mut posting = Posting::new(
        Method::Browser,
        source_url,
        url,
        title,
        company,
        location,
        text,
    );
    posting.salary = salary;
    Ok(posting)
}

/// Validates an `http` or `https` URL and strips common marketing/tracking query parameters (`utm_*`, `fbclid`, etc.).
pub(crate) fn sanitize_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    parsed.set_fragment(None);
    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| {
            let k = k.to_ascii_lowercase();
            !k.starts_with("utm_")
                && !matches!(
                    k.as_str(),
                    "fbclid" | "gclid" | "mc_cid" | "mc_eid" | "trk" | "trkinfo" | "refid"
                )
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        let mut pairs = parsed.query_pairs_mut();
        pairs.clear();
        for (k, v) in kept {
            pairs.append_pair(&k, &v);
        }
    }
    Some(parsed.into())
}

/// Job-board site names that should not be saved as the hiring company from `og:site_name`.
fn is_board_brand(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    matches!(
        n.as_str(),
        "linkedin"
            | "indeed"
            | "indeed.com"
            | "glassdoor"
            | "ziprecruiter"
            | "wellfound"
            | "angellist"
            | "handshake"
            | "greenhouse"
            | "lever"
            | "ashby"
            | "workday"
            | "smartrecruiters"
            | "workable"
            | "recruitee"
            | "icims"
            | "monster"
            | "dice"
            | "simplyhired"
            | "built in"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use resume_core::salary::Period;

    #[test]
    fn selection_wins_and_keeps_url_and_json_ld_metadata() {
        let capture = BrowserCapture {
            url: "https://www.indeed.com/viewjob?jk=abc123&utm_source=email".into(),
            canonical_url: Some("https://www.indeed.com/viewjob?jk=abc123".into()),
            page_title: Some("Backend Engineer - Acme | Indeed".into()),
            selected_text: Some(
                "Build reliable Rust services for order processing, maintain PostgreSQL schemas, and ship APIs used by 50k merchants daily."
                    .into(),
            ),
            json_ld: vec![
                r#"{
                    "@type": "JobPosting",
                    "title": "Backend Engineer",
                    "hiringOrganization": { "name": "Acme Corp" },
                    "jobLocation": { "address": { "addressLocality": "Austin", "addressRegion": "TX" } },
                    "baseSalary": { "currency": "USD", "value": { "minValue": 140000, "maxValue": 170000, "unitText": "YEAR" } },
                    "description": "<p>Full description that user did not select.</p>"
                }"#
                .into(),
            ],
            main_html: Some("<p>Ignored because user selected text</p>".into()),
            main_text: None,
            meta: Some(BrowserMeta {
                og_site_name: Some("Indeed".into()),
                ..Default::default()
            }),
            logo_url: None,
        };

        let posting = from_browser(capture).expect("selection capture succeeds");
        assert_eq!(posting.method, Method::Browser);
        assert_eq!(
            posting.url.as_deref(),
            Some("https://www.indeed.com/viewjob?jk=abc123")
        );
        assert_eq!(
            posting.source.as_deref(),
            Some("https://www.indeed.com/viewjob?jk=abc123")
        );
        assert_eq!(posting.title.as_deref(), Some("Backend Engineer"));
        assert_eq!(posting.company.as_deref(), Some("Acme Corp"));
        assert_eq!(posting.location.as_deref(), Some("Austin, TX"));
        assert_eq!(
            posting.salary.as_ref().map(|s| (s.min_cents, s.max_cents, s.period)),
            Some((Some(14_000_000), Some(17_000_000), Period::Year))
        );
        assert!(posting.text.contains("Build reliable Rust services"));
    }

    #[test]
    fn json_ld_used_when_description_is_full() {
        let long_desc = "We are looking for a Staff Platform Engineer to architect multi-region Kubernetes clusters, lead reliability reviews, mentor engineers, and partner with product teams on Rust and Go backend services across North America. ".repeat(3);
        let ld = serde_json::json!({
            "@context": "https://schema.org",
            "@type": "JobPosting",
            "title": "Staff Platform Engineer",
            "hiringOrganization": { "name": "Northwind" },
            "description": format!("<p>{long_desc}</p><ul><li>Rust and Go</li><li>Kubernetes</li></ul>"),
        })
        .to_string();

        let capture = BrowserCapture {
            url: "https://jobs.example.com/roles/123?utm_campaign=x".into(),
            json_ld: vec![ld],
            main_text: Some("short fallback".into()),
            ..Default::default()
        };

        let posting = from_browser(capture).expect("json-ld capture succeeds");
        assert_eq!(posting.title.as_deref(), Some("Staff Platform Engineer"));
        assert_eq!(posting.company.as_deref(), Some("Northwind"));
        assert_eq!(posting.url.as_deref(), Some("https://jobs.example.com/roles/123"));
        assert!(posting.text.contains("- Rust and Go"));
    }

    #[test]
    fn html_and_text_fallbacks_drop_board_site_name() {
        let capture = BrowserCapture {
            url: "https://www.linkedin.com/jobs/view/999/?trk=abc".into(),
            page_title: Some("Frontend Engineer | LinkedIn".into()),
            main_html: Some(
                "<div><h2>About the job</h2><p>Design and build fast Svelte and TypeScript interfaces for desktop and web workflows.</p><ul><li>3+ years TypeScript</li><li>Accessibility &amp; design systems</li></ul></div>"
                    .into(),
            ),
            meta: Some(BrowserMeta {
                og_site_name: Some("LinkedIn".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        let posting = from_browser(capture).expect("html capture succeeds");
        assert_eq!(posting.company, None);
        assert_eq!(posting.url.as_deref(), Some("https://www.linkedin.com/jobs/view/999/"));
        assert!(posting.text.contains("- 3+ years TypeScript"));
    }

    #[test]
    fn too_short_capture_fails_with_too_little_text() {
        let capture = BrowserCapture {
            url: "https://example.com/empty".into(),
            main_text: Some("Apply now".into()),
            ..Default::default()
        };

        let err = from_browser(capture).unwrap_err();
        assert!(matches!(err, IngestError::TooLittleText { .. }));
    }

    #[test]
    fn strips_non_http_urls() {
        assert_eq!(sanitize_url("javascript:alert(1)"), None);
        assert_eq!(sanitize_url("chrome://extensions"), None);
        assert_eq!(
            sanitize_url("https://acme.com/jobs/1?utm_source=li&id=42#top").as_deref(),
            Some("https://acme.com/jobs/1?id=42")
        );
    }
}
