//! The email of a scenario: what people get before they see its pages.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};
use siphon_db::emails::{EmailContent, EmailRow};
use siphon_protocol::link::{self, Attached};
use siphon_protocol::text;
use uuid::Uuid;

use crate::audit::{self, Event, Subject};
use crate::blocks::{self, Around};
use crate::files::{self, StoredFile};
use crate::input::Input;
use crate::page_files::{self, NewFile, Owner};
use crate::pages::email::{self, Imported, Problem, SUBJECT_MAX};
use crate::pages::{self, Brand, Files, HTML_MAX, Kind, View, megabytes};
use crate::preview::sample;
use crate::scenarios::{self, Place, Scenario, Upload, aside};
use crate::{ApiError, AppContext, code};

pub type Email = EmailRow;

/// Longest text without HTML, in bytes.
const TEXT_MAX: usize = 200 * 1024;
/// Where the link leads as long as there is no campaign.
const SAMPLE_LINK: &str = "https://www.example.com/a1b2c3d4";

/// Where everything leads that one person gets.
#[derive(Clone, Debug)]
pub struct Links {
    /// The first page.
    pub page: String,
    /// What all addresses of this person begin with.
    base: String,
}

impl Links {
    /// `page` ends with the name of a page, which can be empty.
    pub fn of(page: String) -> Self {
        let base = page.rsplit_once('/').map_or("", |(base, _)| base);
        Self {
            base: base.into(),
            page,
        }
    }

    pub(crate) fn sample() -> Self {
        Self {
            page: SAMPLE_LINK.into(),
            base: SAMPLE_LINK.into(),
        }
    }

    /// What the QR code in the email says.
    pub fn code(&self) -> String {
        format!("{}/{}", self.base, link::CODE)
    }

    /// The invisible picture in the email.
    pub fn picture(&self) -> String {
        format!("{}/{}", self.base, link::PICTURE)
    }

    pub fn attached(&self, what: Attached) -> String {
        format!("{}/{}", self.base, what.slug())
    }
}

pub async fn of(ctx: &AppContext, s: &Scenario) -> Result<Option<Email>, ApiError> {
    Ok(siphon_db::emails::of(&ctx.db.pool, s.id).await?)
}

async fn existing(ctx: &AppContext, s: &Scenario) -> Result<Email, ApiError> {
    let email = of(ctx, s).await?;
    email.ok_or_else(|| ApiError::new(404, "This scenario has no email yet.", "not_found"))
}

fn problems(c: &EmailContent) -> Vec<Problem> {
    email::check(&c.subject, &c.html, &c.text, !c.attachments.is_empty())
}

pub(crate) fn not_too_long(text: &str) -> Result<(), ApiError> {
    if text.len() <= TEXT_MAX {
        return Ok(());
    }
    let max = megabytes(TEXT_MAX);
    let text = format!("The text of this email is too long. It can have up to {max}.");
    Err(ApiError::bad_request(text))
}

/// What stops a scenario with this email from being used.
pub(crate) fn missing(email: &Email) -> Option<String> {
    let count = problems(&email.content).len();
    let s = if count == 1 { "" } else { "s" };
    (count > 0).then(|| format!("The email has {count} problem{s}. Open it to see more."))
}

pub(crate) fn short(email: &Email) -> Value {
    json!({
        "id": email.id,
        "subject": email.content.subject,
        "version": email.version,
        "updated": email.updated,
        // Whether there is a report about what was changed then.
        "imported": email.content.report.is_some(),
    })
}

async fn to_json(ctx: &AppContext, email: &Email) -> Result<Value, ApiError> {
    let mut shown = short(email);
    shown["scenario"] = json!(email.scenario_id);
    shown["html"] = json!(email.content.html);
    shown["text"] = json!(email.content.text);
    shown["report"] = json!(email.content.report);
    shown["files"] = json!(page_files::list(ctx, Owner::Email(email.id)).await?);
    Ok(shown)
}

/// The email with everything that its editor shows.
pub async fn detail(ctx: &AppContext, s: &Scenario) -> Result<Value, ApiError> {
    to_json(ctx, &existing(ctx, s).await?).await
}

/// An email to begin with.
fn first_draft(s: &Scenario) -> EmailContent {
    EmailContent {
        subject: s.about.name.clone(),
        html: r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
</head>
<body style="font: 16px/1.5 Arial, sans-serif; color: #1f2933;">
<p>Hello {{ first_name }},</p>
<p><a href="{{ link }}">Open the page</a></p>
<p>{{ company.name }}</p>
</body>
</html>
"#
        .into(),
        ..EmailContent::default()
    }
}

/// Reads the parts of an email over those it has.
fn read_content(old: &EmailContent, input: &mut Input) -> EmailContent {
    let mut c = old.clone();
    input.text("subject", SUBJECT_MAX, &mut c.subject);
    for (name, max, to) in [
        ("html", HTML_MAX, &mut c.html),
        ("text", TEXT_MAX, &mut c.text),
    ] {
        let Some(new) = input.json::<String>(name, "This must be text.") else {
            continue;
        };
        if new.len() > max {
            let (size, max) = (megabytes(new.len()), megabytes(max));
            input.error(name, format!("This has {size}. It can have up to {max}."));
        } else if new.contains('\0') {
            // The database cannot keep it.
            input.error(name, "Remove the character with the number 0.");
        } else {
            *to = new;
        }
    }
    c
}

fn changed_meanwhile() -> ApiError {
    ApiError::conflict(
        "Somebody changed this email meanwhile. Copy your changes, then load it again.",
    )
}

/// The email that is there, if it is the one that somebody has seen.
async fn seen(
    ctx: &AppContext,
    s: &Scenario,
    version: Option<i32>,
) -> Result<Option<Email>, ApiError> {
    let old = of(ctx, s).await?;
    if old.as_ref().map(|e| e.version) != version {
        return Err(changed_meanwhile());
    }
    Ok(old)
}

async fn record(ctx: &AppContext, event: Event, place: &Place, s: &Scenario, mut details: Value) {
    place.note(&mut details);
    if let Some(campaign) = s.campaign_id {
        details["campaign_id"] = json!(campaign);
    }
    let subject = Subject::new("scenario", s.id, &s.about.name);
    let actor = Some(&place.caller().user);
    audit::record(ctx, event, actor, Some(subject), details).await;
}

/// `{version, subject, html, text}`. Without a version it is the first email of the scenario, and
/// what is not given is made up.
pub async fn save(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    scenarios::change(ctx, place, s).await?;
    let mut input = Input::new(body);
    let version = input.json::<Option<i32>>("version", "This must be a number.");
    let old = of(ctx, s).await?;
    let before = old.as_ref().map(|e| e.content.clone());
    let new = read_content(
        &before.clone().unwrap_or_else(|| first_draft(s)),
        &mut input,
    );
    input.finish()?;
    if old.as_ref().map(|e| e.version) != version.flatten() {
        return Err(changed_meanwhile());
    }
    if let Some(old) = old.as_ref().filter(|old| old.content == new) {
        return to_json(ctx, old).await;
    }
    let files = match &old {
        Some(old) => page_files::read_all(ctx, Owner::Email(old.id)).await?,
        None => pages::Files::new(),
    };
    let (checked, brand) = (new.clone(), place.brand(ctx).await?);
    let found = aside(move || -> Result<_, ApiError> {
        let found = problems(&checked);
        if found.is_empty() {
            // It must be possible to finish it, too.
            pages::render(&checked.html, &files, &brand, View::Email)?;
        }
        Ok(found)
    })
    .await??;
    if !found.is_empty() {
        let count = match found.len() {
            1 => "one problem".to_string(),
            n => format!("{n} problems"),
        };
        let body = json!({
            "detail": format!("This email has {count}. Correct it, then save."),
            "code": "page_problems",
            "problems": found,
        });
        return Err(ApiError::with_body(400, body));
    }
    let pool = &ctx.db.pool;
    let row = match &old {
        Some(old) => {
            let saved = siphon_db::emails::save(pool, old.id, old.version, &new, None).await?;
            saved.map(|(row, _)| row)
        }
        None => siphon_db::emails::insert(pool, s.id, &new, &[]).await?,
    };
    let row = row.ok_or_else(changed_meanwhile)?;
    let (event, details) = match before {
        None => (Event::EmailCreated, json!({})),
        Some(before) => {
            let parts = [
                ("subject", before.subject == new.subject),
                ("html", before.html == new.html),
                ("text", before.text == new.text),
            ];
            let changed = parts.iter().filter(|(_, same)| !same);
            let changed: Vec<&str> = changed.map(|(name, _)| *name).collect();
            (Event::EmailUpdated, json!({"changed": changed}))
        }
    };
    record(ctx, event, place, s, details).await;
    to_json(ctx, &row).await
}

/// Makes the email from a file, in place of the one with this version. A file without a subject
/// leaves the one that is there.
pub async fn import(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    version: Option<i32>,
    upload: Upload,
) -> Result<Value, ApiError> {
    scenarios::change(ctx, place, s).await?;
    let old = seen(ctx, s, version).await?;
    let brand = place.brand(ctx).await?;
    let made = aside(move || -> Result<Imported, ApiError> {
        let made = email::import(&upload.file_name, &upload.data, upload.page.as_deref())?;
        // It must be possible to finish it, too.
        pages::render(&made.html, &made.files, &brand, View::Email)?;
        Ok(made)
    })
    .await??;
    not_too_long(&made.text)?;
    let mut new = EmailContent {
        subject: made.subject,
        html: made.html,
        text: made.text,
        report: Some(json!(made.report)),
        // The file replaces what people read, and not what comes with it.
        attachments: Vec::new(),
    };
    if let Some(old) = old.as_ref().filter(|_| new.subject.is_empty()) {
        new.subject.clone_from(&old.content.subject);
    }
    let stored = page_files::store(ctx, place, &made.files).await?;
    let pool = &ctx.db.pool;
    let saved = match &old {
        Some(old) => siphon_db::emails::save(pool, old.id, old.version, &new, Some(&stored)).await,
        None => siphon_db::emails::insert(pool, s.id, &new, &stored)
            .await
            .map(|row| Some((row?, Vec::new()))),
    };
    let saved = saved.map_err(ApiError::from);
    let (row, keys) = match saved.and_then(|saved| saved.ok_or_else(changed_meanwhile)) {
        Ok(saved) => saved,
        Err(e) => {
            page_files::drop_stored(ctx, &stored).await;
            return Err(e);
        }
    };
    files::remove_content(ctx, &keys).await;
    let details = json!({"files": stored.len(), "replaced": old.is_some()});
    record(ctx, Event::EmailImported, place, s, details).await;
    to_json(ctx, &row).await
}

/// An email while somebody writes it: `{subject, html, text, view}`. Nothing is saved. With the
/// view "design" the answer has the email as the editor shows it.
pub async fn view(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    let email = existing(ctx, s).await?;
    let mut input = Input::new(body);
    let mut view = "design".to_string();
    input.text("view", 20, &mut view);
    if view != "design" && view != "none" {
        input.error("view", "Choose one of: design, none.");
    }
    let new = read_content(&email.content, &mut input);
    input.finish()?;
    let files = page_files::read_all(ctx, Owner::Email(email.id)).await?;
    let brand = place.brand(ctx).await?;
    aside(move || {
        let shown = match view.as_str() {
            "design" => Some(pages::render(&new.html, &files, &brand, View::Design)?),
            _ => None,
        };
        let needs = pages::needs_of_email(&new.html, &files);
        Ok(json!({
            "html": shown,
            "links": email::links(&new.html),
            "plain": email::as_text(&new.html),
            "problems": problems(&new),
            "missing": needs.missing,
            "elsewhere": needs.elsewhere,
            "colour": brand.colour,
        }))
    })
    .await?
}

/// `{html, text}` with every link to a web page leading to the campaign. Nothing is saved.
pub async fn point_links(body: Map<String, Value>) -> Result<Value, ApiError> {
    let mut input = Input::new(body);
    let c = read_content(&EmailContent::default(), &mut input);
    input.finish()?;
    aside(move || json!({"html": email::point_links(&c.html), "text": email::point_text(&c.text)}))
        .await
}

/// What goes into the placeholders of an email.
pub struct Values<'a> {
    pub person: BTreeMap<String, String>,
    pub links: &'a Links,
}

/// Whether an email shows everybody a QR code of their own.
pub(crate) fn has_code(rendered: &str) -> bool {
    let mut names = text::placeholders(rendered).into_iter();
    names.any(|(_, name)| name == text::QR_CODE)
}

/// An email as one person gets it.
pub(crate) struct Finished {
    pub subject: String,
    pub html: String,
    pub text: String,
}

/// Fills in an email whose HTML `rendered` already has everything about the company. `code` is the
/// address under which it shows the QR code.
pub(crate) fn fill(
    c: &EmailContent,
    rendered: &str,
    brand: &Brand,
    values: &Values<'_>,
    code: &str,
) -> Finished {
    let value = |name: &str| match name {
        text::LINK | text::QR_CODE => Some(values.links.page.clone()),
        "company.name" => Some(brand.name.clone()),
        "company.support_address" => Some(brand.support_address.clone()),
        name => values.person.get(name).cloned(),
    };
    let plain = match c.text.trim() {
        "" => email::as_text(&c.html),
        _ => c.text.clone(),
    };
    Finished {
        subject: email::tidy_subject(&text::fill_plain(&c.subject, value)),
        html: text::fill(rendered, |name| match name {
            text::QR_CODE => Some(code.to_string()),
            name => value(name),
        }),
        text: text::fill_plain(&plain, value),
    }
}

/// Other columns of a list show their name as long as there is no list.
pub(crate) fn name_columns(c: &EmailContent, person: &mut BTreeMap<String, String>) {
    for part in [&c.subject, &c.html, &c.text] {
        for (_, name) in text::placeholders(part) {
            if let Some(column) = name.strip_prefix(text::EXTRA) {
                person.insert(name.into(), column.replace('_', " "));
            }
        }
    }
}

/// The email as a made-up person would get it.
pub async fn preview(ctx: &AppContext, place: &Place, s: &Scenario) -> Result<Value, ApiError> {
    let email = existing(ctx, s).await?;
    let files = page_files::read_all(ctx, Owner::Email(email.id)).await?;
    let brand = place.brand(ctx).await?;
    for_sample(email.content, files, brand).await
}

pub(crate) async fn for_sample(
    c: EmailContent,
    files: Files,
    brand: Brand,
) -> Result<Value, ApiError> {
    aside(move || {
        let mut person = sample();
        name_columns(&c, &mut person);
        let links = Links::sample();
        let values = Values {
            person,
            links: &links,
        };
        let rendered = pages::render(&c.html, &files, &brand, View::Email)?;
        let picture = has_code(&rendered).then(|| STANDARD.encode(code::png(&links.code())));
        let picture = picture.map(|data| format!("data:image/png;base64,{data}"));
        let done = fill(&c, &rendered, &brand, &values, &picture.unwrap_or_default());
        Ok(json!({
            "subject": done.subject,
            "without_pictures": email::without_pictures(&done.html)?,
            "html": done.html,
            "text": done.text,
        }))
    })
    .await?
}

// ---- files ----

pub async fn files_json(ctx: &AppContext, s: &Scenario) -> Result<Vec<Value>, ApiError> {
    page_files::list(ctx, Owner::Email(existing(ctx, s).await?.id)).await
}

pub async fn file(
    ctx: &AppContext,
    s: &Scenario,
    id: Uuid,
) -> Result<(StoredFile, Vec<u8>), ApiError> {
    page_files::read(ctx, Owner::Email(existing(ctx, s).await?.id), id).await
}

pub async fn put_file(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    new: NewFile,
) -> Result<Value, ApiError> {
    scenarios::change(ctx, place, s).await?;
    let email = existing(ctx, s).await?;
    let of = Owner::Email(email.id);
    let (path, file) = page_files::put(ctx, place, of, email.content.html, new).await?;
    let details = json!({"changed": ["files"], "file": path});
    record(ctx, Event::EmailUpdated, place, s, details).await;
    Ok(file)
}

pub async fn delete_file(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    id: Uuid,
) -> Result<(), ApiError> {
    scenarios::change(ctx, place, s).await?;
    let email = existing(ctx, s).await?;
    let path = page_files::remove(ctx, Owner::Email(email.id), id).await?;
    let details = json!({"changed": ["files"], "file": path});
    record(ctx, Event::EmailUpdated, place, s, details).await;
    Ok(())
}

fn as_block(email: &Email) -> Around {
    Around {
        of: Owner::Email(email.id),
        kind: Kind::Email,
        html: email.content.html.clone(),
    }
}

/// `{name, html}`: keeps a part of the email.
pub async fn keep_block(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    place.require_change()?;
    let email = existing(ctx, s).await?;
    blocks::keep(ctx, place, as_block(&email), body).await
}

/// The files of a block come to the email. The answer has its HTML for the email.
pub async fn use_block(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    id: Uuid,
) -> Result<Value, ApiError> {
    scenarios::change(ctx, place, s).await?;
    let email = existing(ctx, s).await?;
    let block = blocks::bring(ctx, place, as_block(&email), id).await?;
    if block.files > 0 {
        let details = json!({"changed": ["files"], "block": block.name});
        record(ctx, Event::EmailUpdated, place, s, details).await;
    }
    Ok(json!({"html": block.html, "files": files_json(ctx, s).await?}))
}
