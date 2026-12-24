//! Jobs: postings read from a link or pasted text, their requirements (Extract, cached by `extract_key` + model) and
//! every master scored against them.

use std::sync::Arc;

use resume_core::requirements::Seniority;
use resume_core::salary::{Period, Salary};
use resume_core::{Method, Posting, Requirements, rank, score};
use resume_llm::extract;
use resume_pipeline::{extract_key, today};
use resume_store::{PostingRow, Store};

use crate::dto::{
    ChipState, Feature, JobHead, JobRow, JobView, MasterChoice, SalaryPeriod, SalaryRange,
    SkillChip, Stage,
};
use crate::error::{AppError, Result};
use crate::state::{App, Library, blocking, lock, model_call, single_flight};

/// Every posting, newest first, but the feed's that you haven't opened.
pub fn jobs(app: &App) -> Result<Vec<JobRow>> {
    let (rows, unopened) = {
        let store = lock(&app.store);
        (store.postings()?, store.feed_unopened_postings()?)
    };
    let now = app.masters_now()?;
    rows.iter()
        .filter(|r| !unopened.contains(&r.id))
        .map(|r| job_row(app, r, now.as_ref()))
        .collect()
}

/// Reads `input` (a link or the posting's text) into a posting; the same text read again is the same posting.
pub async fn add_job(app: &Arc<App>, input: &str) -> Result<JobRow> {
    let posting = resume_ingest::read(input).await?;
    let row = blocking(app, move |app| {
        let row = {
            let store = lock(&app.store);
            let id = store.put_posting(&posting)?;
            store.posting(&id)?.ok_or_else(AppError::no_posting)?
        };
        job_row(app, &row, app.masters_now()?.as_ref())
    })
    .await?;
    if !row.company_key.is_empty() {
        tokio::spawn(crate::logo::fetch_logos(Arc::clone(app)));
    }
    Ok(row)
}

/// Stores a job posting captured from the user's browser tab via the helper extension.
/// Returns the stored [`JobRow`] and `true` when the exact posting text was already in the store.
pub fn add_browser_job(
    app: &App,
    capture: resume_ingest::BrowserCapture,
) -> Result<(JobRow, bool)> {
    let posting = resume_ingest::from_browser(capture)?;
    let (row, duplicate) = {
        let store = lock(&app.store);
        let duplicate = store.posting_by_hash(&posting.hash)?.is_some();
        let id = store.put_posting(&posting)?;
        let row = store.posting(&id)?.ok_or_else(AppError::no_posting)?;
        (row, duplicate)
    };
    let job = job_row(app, &row, app.masters_now()?.as_ref())?;
    Ok((job, duplicate))
}

/// The posting with its requirements and every master scored, best first. A feed job is marked opened (and checked).
pub async fn open_job(app: &Arc<App>, job: &str) -> Result<JobView> {
    let row = posting(app, job)?;
    let req = requirements(app, &row, Feature::Requirements).await?;
    blocking(app, move |app| {
        let now = app.masters_now()?;
        let masters = ranked(now.as_ref(), &req);
        let best = now.as_ref().and_then(|n| {
            let id = &masters.first()?.id;
            n.masters.iter().find(|(_, m, _)| &m.id == id)
        });
        let skills = match best {
            Some((_, _, page)) => score(&page.resume, &req, &page.facts, today())
                .skills
                .iter()
                .map(|s| SkillChip {
                    term: s.term.clone(),
                    priority: s.priority,
                    required: s.required,
                    state: if s.status.literal() {
                        ChipState::Have
                    } else {
                        ChipState::Missing
                    },
                    locked: None,
                })
                .collect(),
            None => req
                .skills
                .iter()
                .map(|s| SkillChip {
                    term: s.term.clone(),
                    priority: s.priority,
                    required: s.required,
                    state: ChipState::Missing,
                    locked: None,
                })
                .collect(),
        };
        crate::feed::opened(app, &row.id, &masters)?;
        Ok(JobView {
            job: job_row(app, &row, now.as_ref())?,
            head: head(&row.posting, Some(&req)),
            masters,
            skills,
            knockouts: req.knockouts.iter().map(|k| k.text.clone()).collect(),
        })
    })
    .await
}

/// Deletes the posting (its reviews too; its application stays, without the link to it). Every posting left.
pub fn delete_job(app: &App, job: &str) -> Result<Vec<JobRow>> {
    app.cancel(job);
    crate::logo::forget_url(app, job);
    {
        let mut review = lock(&app.review);
        if review.as_ref().is_some_and(|r| r.posting_id == job) {
            *review = None;
        }
    }
    lock(&app.store).delete_posting(job)?;
    jobs(app)
}

/// Sets the posting's salary range as yours (`None`: removed); its row with the range it now shows.
pub fn set_salary(app: &App, job: &str, salary: Option<SalaryRange>) -> Result<JobRow> {
    let salary = salary
        .map(|s| {
            Salary::new(s.min_cents, s.max_cents, &s.currency, s.period.into()).ok_or_else(|| {
                AppError::other(
                    "A salary range needs an amount, its low end at most its high end, and a 3-letter currency",
                )
            })
        })
        .transpose()?;
    posting(app, job)?;
    lock(&app.store).set_posting_salary(job, salary.as_ref())?;
    job_row(app, &posting(app, job)?, app.masters_now()?.as_ref())
}

/// Sets the posting's link as yours (`None`: back to the one it was read from); its application's link follows, in
/// `applications.csv` too. Its row with the link it now shows.
pub fn set_url(app: &App, job: &str, url: Option<&str>) -> Result<JobRow> {
    let url = url.map(link).transpose()?;
    posting(app, job)?;
    lock(&app.store).set_posting_url(job, url.as_deref())?;
    let row = posting(app, job)?;
    if let Some(r) = lock(&app.review).as_mut().filter(|r| r.posting_id == job) {
        r.posting = row.clone();
    }
    let follows = {
        let store = lock(&app.store);
        match store.application_for_posting(job)? {
            Some(a) if a.url.as_deref() != row.link() => {
                store.put_application(&resume_store::Application {
                    url: row.link().map(str::to_owned),
                    ..a
                })?;
                true
            }
            _ => false,
        }
    };
    if follows {
        crate::export::write_csv(app)?;
    }
    job_row(app, &row, app.masters_now()?.as_ref())
}

/// `input` as a link to open: trimmed, `https://` before a bare `acme.com/jobs/1`; only `http` or `https` to a named
/// host, nothing before it (`mailto:you@acme.com` isn't one).
pub fn link(input: &str) -> Result<String> {
    let bad = || AppError::other("Use a web link, like https://acme.com/jobs/123");
    let input = input.trim();
    let url = if input.contains("://") {
        url::Url::parse(input)
    } else {
        url::Url::parse(&format!("https://{input}"))
    }
    .map_err(|_| bad())?;
    let named = url.host_str().is_some_and(|h| h.contains('.'));
    if !matches!(url.scheme(), "http" | "https") || !named || !url.username().is_empty() || url.password().is_some() {
        return Err(bad());
    }
    Ok(url.into())
}

pub fn posting(app: &App, job: &str) -> Result<PostingRow> {
    lock(&app.store)
        .posting(job)?
        .ok_or_else(AppError::no_posting)
}

/// The posting's requirements: from the store when this text and prompt were extracted before (preferring the active
/// model, else reusing any stored/synced extraction for the same key so synced jobs never re-extract on another
/// device), else one Extract call (cancellable under the posting's id, its usage recorded under `feature`), joined by
/// any asking for the same while it runs.
pub async fn requirements(app: &Arc<App>, row: &PostingRow, feature: Feature) -> Result<Requirements> {
    let route = app.route(feature);
    let model = &route.model;
    let key = extract_key(&row.posting);
    single_flight(app, &format!("extract {key}"), async |_| {
        let cached = {
            let store = lock(&app.store);
            match store.requirements(&key, model)? {
                Some(req) => Some(req),
                None => store.requirements_for_key(&key)?,
            }
        };
        if let Some(req) = cached {
            if let Some(url) = crate::logo::take_remembered_url(app, &row.id)
                && !crate::logo::key(&req.company).is_empty()
            {
                tokio::spawn(crate::logo::fetch_from_url(
                    Arc::clone(app),
                    req.company.clone(),
                    url,
                ));
            }
            return Ok(req);
        }
        let llm = match app.llm(&route, feature).await {
            Ok(llm) => llm,
            Err(err) => {
                // If an agent isn't available on this device (e.g. read-only restored machine), reuse any previously
                // synced requirements stored for this posting rather than failing to open it.
                if err.kind == crate::dto::ErrorKind::Agent
                    && let Some(req) = lock(&app.store).latest_requirements(&row.id)?
                {
                    return Ok(req);
                }
                return Err(err);
            }
        };
        let posting = row.posting.clone();
        let m = model.clone();
        let (req, out) = model_call(app, &row.id, Stage::Extracting, async move {
            extract::extract(&llm, &extract::schema(), &posting, &m).await
        })
        .await?;
        app.note_served(model, &out);
        lock(&app.store).put_requirements(
            &row.id,
            &key,
            model,
            &req,
            out.latency().as_millis() as u64,
        )?;
        let hint = crate::logo::take_remembered_url(app, &row.id);
        if !crate::logo::key(&req.company).is_empty() {
            if let Some(url) = hint {
                tokio::spawn(crate::logo::fetch_from_url(
                    Arc::clone(app),
                    req.company.clone(),
                    url,
                ));
            } else {
                tokio::spawn(crate::logo::fetch_logos(Arc::clone(app)));
            }
        }
        Ok(req)
    })
    .await
}

/// Every master's score now against `req`, best first.
pub fn ranked(now: Option<&Library>, req: &Requirements) -> Vec<MasterChoice> {
    let Some(now) = now else {
        return vec![];
    };
    let candidates: Vec<_> = now
        .masters
        .iter()
        .map(|(_, m, p)| (m, p.resume.clone(), p.facts.clone()))
        .collect();
    rank(&candidates, req, today())
        .into_iter()
        .map(|(m, score)| MasterChoice {
            id: m.id.clone(),
            title: m.title.clone(),
            score,
        })
        .collect()
}

/// The posting as Applications and the sidebar show it: the requirements' names once extracted, its latest review's
/// projected score (else the best master's score now), and its application's status.
pub fn job_row(app: &App, row: &PostingRow, now: Option<&Library>) -> Result<JobRow> {
    let (req, projected, status) = {
        let store = lock(&app.store);
        (
            store.latest_requirements(&row.id)?,
            store.latest_analysis(&row.id)?.and_then(|a| a.projected),
            store.application_for_posting(&row.id)?.map(|a| a.status),
        )
    };
    let score = projected.or_else(|| {
        let req = req.as_ref()?;
        ranked(now, req).first().map(|m| m.score)
    });
    Ok(row_of(row, req.as_ref(), score, status.map(Into::into)))
}

/// [`job_row`] from what the caller already has.
pub fn row_of(
    row: &PostingRow,
    req: Option<&Requirements>,
    score: Option<f64>,
    status: Option<crate::dto::AppStatus>,
) -> JobRow {
    let h = head(&row.posting, req);
    JobRow {
        id: row.id.clone(),
        role: h.role,
        company: h.company,
        company_key: h.company_key,
        location: h.location,
        url: row.link().map(str::to_owned),
        your_url: row.your_url.is_some(),
        source: source(row),
        score,
        status,
        added_at: row.created_at.clone(),
        salary: row.salary().map(Into::into),
    }
}

/// The application status for a posting, as the UI names it.
pub fn status_of(store: &Store, posting_id: &str) -> Result<Option<crate::dto::AppStatus>> {
    Ok(store
        .application_for_posting(posting_id)?
        .map(|a| a.status.into()))
}

/// The job header: Extract's names when there are requirements, else the source's metadata.
pub fn head(p: &Posting, req: Option<&Requirements>) -> JobHead {
    let pick = |from_req: Option<&str>, from_posting: &Option<String>| {
        from_req
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                from_posting
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_default()
            .to_owned()
    };
    let mut role = pick(req.map(|r| r.role.as_str()), &p.title);
    if role.is_empty() {
        role = "Untitled posting".to_owned();
    }
    let company = pick(req.map(|r| r.company.as_str()), &p.company);
    JobHead {
        role,
        company_key: crate::logo::key(&company),
        company,
        location: pick(req.map(|r| r.location.as_str()), &p.location),
        seniority: req.map_or("", |r| seniority(r.seniority)).to_owned(),
    }
}

fn seniority(s: Seniority) -> &'static str {
    match s {
        Seniority::Intern => "Intern",
        Seniority::Entry => "Entry level",
        Seniority::Mid => "Mid level",
        Seniority::Senior => "Senior",
        Seniority::Lead => "Lead",
    }
}

/// `acme.com` for your link; else `pasted`, `from Greenhouse`, `from freehire`, `read from acme.com`.
fn source(row: &PostingRow) -> String {
    if let Some(yours) = &row.your_url {
        return host(yours).unwrap_or(yours).to_owned();
    }
    let p = &row.posting;
    let board = match p.method {
        Method::Pasted => return "pasted".to_owned(),
        Method::Greenhouse => "Greenhouse",
        Method::Lever => "Lever",
        Method::Ashby => "Ashby",
        Method::Linkedin => "LinkedIn",
        Method::Workday => "Workday",
        Method::SmartRecruiters => "SmartRecruiters",
        Method::Workable => "Workable",
        Method::Recruitee => "Recruitee",
        Method::Freehire => "freehire",
        Method::Fantastic => "Fantastic.jobs",
        Method::JsonLd | Method::Html => {
            let host = p
                .url
                .as_deref()
                .or(p.source.as_deref())
                .and_then(host)
                .unwrap_or_default();
            return if host.is_empty() {
                "read from the web".to_owned()
            } else {
                format!("read from {host}")
            };
        }
        Method::Browser => {
            let host = p
                .url
                .as_deref()
                .or(p.source.as_deref())
                .and_then(host)
                .unwrap_or_default();
            return if host.is_empty() {
                "clipped from browser".to_owned()
            } else {
                format!("clipped from {host}")
            };
        }
    };
    format!("from {board}")
}

/// `https://www.acme.com/careers/…` → `acme.com`.
fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next()?;
    Some(host.strip_prefix("www.").unwrap_or(host)).filter(|h| !h.is_empty())
}

impl From<resume_store::AppStatus> for crate::dto::AppStatus {
    fn from(s: resume_store::AppStatus) -> Self {
        use resume_store::AppStatus as S;
        match s {
            S::Saved => Self::Saved,
            S::Applied => Self::Applied,
            S::Interviewing => Self::Interviewing,
            S::Offer => Self::Offer,
            S::Rejected => Self::Rejected,
        }
    }
}

impl From<crate::dto::AppStatus> for resume_store::AppStatus {
    fn from(s: crate::dto::AppStatus) -> Self {
        use crate::dto::AppStatus as S;
        match s {
            S::Saved => Self::Saved,
            S::Applied => Self::Applied,
            S::Interviewing => Self::Interviewing,
            S::Offer => Self::Offer,
            S::Rejected => Self::Rejected,
        }
    }
}

impl From<Salary> for SalaryRange {
    fn from(s: Salary) -> Self {
        Self {
            min_cents: s.min_cents,
            max_cents: s.max_cents,
            currency: s.currency,
            period: match s.period {
                Period::Year => SalaryPeriod::Year,
                Period::Hour => SalaryPeriod::Hour,
            },
        }
    }
}

impl From<SalaryPeriod> for Period {
    fn from(p: SalaryPeriod) -> Self {
        match p {
            SalaryPeriod::Year => Self::Year,
            SalaryPeriod::Hour => Self::Hour,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::link;

    #[test]
    fn a_link_is_a_web_page_to_open() {
        assert_eq!(link(" acme.com/jobs/1 ").unwrap(), "https://acme.com/jobs/1");
        assert_eq!(link("http://acme.com/jobs/1?gh_jid=2").unwrap(), "http://acme.com/jobs/1?gh_jid=2");
        for bad in [
            "",
            "acme",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "mailto:you@acme.com",
            "ftp://acme.com/jobs",
            "https://user:pass@acme.com/",
        ] {
            assert!(link(bad).is_err(), "{bad:?} isn't a link to open");
        }
    }
}
