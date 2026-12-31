//! Scenarios: the pages that people walk through, one after the other, with what happens to their
//! answers. They belong to a company, to a campaign, or are in the library.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZero;
use std::sync::LazyLock;

use serde_json::{Map, Value, json};
use siphon_db::scenarios::{About, ScenarioRow, StageContent, StageRow, Whole};
use siphon_protocol::rules::{self, Field, Handling, Rule, Step};
use siphon_protocol::text;
use tokio::sync::Semaphore;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::access::{self, Caller, CompanyAccess};
use crate::audit::{self, Event, Subject};
use crate::blocks::{self, Around};
use crate::companies::Company;
use crate::emails::{self, Email};
use crate::files::{self, StoredFile};
use crate::input::{Input, NAME_MAX};
pub use crate::library::Place;
use crate::page_files::{self, NewFile, Owner};
use crate::pages::{
    self, Brand, File, HTML_MAX, Imported, Kind, Problem, RULES_MAX, STAGES_MAX, StageField, View,
    all_or_none, megabytes,
};
use crate::{ApiError, AppContext, agents, campaigns, library, services};

pub type Scenario = ScenarioRow;

const SLUG_MAX: usize = 40;
pub(crate) const URL_MAX: usize = 2000;
const DESCRIPTION_MAX: usize = 500;
const TAGS_MAX: usize = 20;
const TAG_MAX: usize = 40;

/// A page of a scenario.
#[derive(Clone, Debug)]
pub struct Stage {
    pub id: Uuid,
    pub version: i32,
    pub name: String,
    pub slug: String,
    pub html: String,
    pub service: Option<Uuid>,
    pub service_kind: Option<String>,
    pub fields: Vec<StageField>,
    pub rules: Vec<Rule>,
    row: StageRow,
}

impl TryFrom<StageRow> for Stage {
    type Error = ApiError;

    fn try_from(row: StageRow) -> Result<Self, ApiError> {
        let c = &row.content;
        Ok(Self {
            id: row.id,
            version: row.version,
            name: c.name.clone(),
            slug: c.slug.clone(),
            html: c.html.clone(),
            service: c.service_id,
            service_kind: c.service_kind.clone(),
            fields: serde_json::from_value(c.fields.clone()).map_err(ApiError::internal)?,
            rules: serde_json::from_value(c.rules.clone()).map_err(ApiError::internal)?,
            row,
        })
    }
}

/// Something without which a scenario cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// `None` when it is about the scenario.
    pub stage: Option<Uuid>,
    /// `email`, `page`, `problems`, `form` or `service`.
    pub about: &'static str,
    pub text: String,
}

// ---- reading ----

/// The scenario, when the caller has anything to do with its company, or may see the library.
pub async fn get(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
) -> Result<(Scenario, Place), ApiError> {
    let row = siphon_db::scenarios::get(&ctx.db.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let place = match row.company_id {
        Some(company) => Place::Company(access::company(ctx, caller, company).await?),
        None => Place::Library(library::access(ctx, caller).await?),
    };
    Ok((row, place))
}

/// The pages in their order.
pub(crate) async fn stages(ctx: &AppContext, scenario: Uuid) -> Result<Vec<Stage>, ApiError> {
    let rows = siphon_db::scenarios::stages(&ctx.db.pool, &[scenario]).await?;
    rows.into_iter().map(Stage::try_from).collect()
}

pub async fn stage(ctx: &AppContext, s: &Scenario, id: Uuid) -> Result<Stage, ApiError> {
    siphon_db::scenarios::stage(&ctx.db.pool, s.id, id)
        .await?
        .ok_or_else(ApiError::not_found)?
        .try_into()
}

/// The company as its pages show it.
pub async fn brand(ctx: &AppContext, company: &Company) -> Result<Brand, ApiError> {
    let logo = match company.logo_file_id {
        Some(id) => {
            let file = files::get(ctx, id).await?;
            Some(File {
                data: files::read(ctx, &file).await?,
                content_type: file.content_type,
            })
        }
        None => None,
    };
    Ok(Brand {
        name: company.fields.name.clone(),
        support_address: company.fields.support_address.clone(),
        colour: company.fields.colour.clone(),
        logo,
    })
}

/// The first page on which people type something that must not travel openly: everything of which
/// more is kept than that it was filled in, and codes.
pub(crate) fn needs_https(stages: &[Stage]) -> Option<&Stage> {
    stages.iter().find(|s| asks(&s.fields))
}

pub(crate) fn asks(fields: &[StageField]) -> bool {
    fields.iter().any(|f| f.handling != Handling::RecordOnly)
}

/// Says it about the page with this name.
pub(crate) fn https_missing(page: &str) -> String {
    format!(
        "“{page}” asks for answers, so its web address needs HTTPS. Without HTTPS all its fields \
         must be “Only record that it was filled in”."
    )
}

/// The kind of service whose password a page asks for, as long as it names no service.
fn asked_kind(stage: &Stage) -> Option<String> {
    let password = |f: &StageField| f.handling.is_password();
    let asks = stage.fields.iter().any(password);
    stage.service_kind.clone().filter(|_| asks)
}

/// What the agent and the rules know of a page.
pub fn fields(stage: &[StageField]) -> Vec<Field> {
    let fields = stage.iter().map(|f| Field {
        name: f.name.clone(),
        handling: f.handling,
    });
    fields.collect()
}

/// Everything that stops a page from being saved: the page itself first, then its rules with
/// their number. Only a company has people whom a rule can be about.
fn problems(
    html: &str,
    stage_fields: &[StageField],
    rules: &[Rule],
    stages: &[Uuid],
    in_library: bool,
) -> Vec<(Problem, Option<usize>)> {
    let page = pages::check(html, stage_fields).into_iter();
    let known = fields(stage_fields);
    let rules = rules.iter().enumerate().filter_map(|(number, rule)| {
        let text = match rule.person() {
            Some(person) if in_library => format!(
                "Only a scenario of a company can ask for the {}. Choose a field, or remove the rule.",
                person.name()
            ),
            _ => rules::problem(rule, &known, stages)?,
        };
        Some((Problem { line: 0, text }, Some(number)))
    });
    page.map(|p| (p, None)).chain(rules).collect()
}

/// Which of the pages have a form to send.
pub(crate) fn forms(stages: &[Stage]) -> Vec<bool> {
    let forms = stages.iter().map(|s| pages::inspect(&s.html).has_form);
    forms.collect()
}

/// What is missing in a scenario with this email and these pages, in their order. Without an email
/// it can still be tried out. In the library a page names only a kind of service.
pub fn missing(
    email: Option<&Email>,
    stages: &[Stage],
    forms: &[bool],
    in_library: bool,
) -> Vec<Missing> {
    let mut found = Vec::new();
    let mut about = |about, text| {
        found.push(Missing {
            stage: None,
            about,
            text,
        });
    };
    if let Some(text) = email.and_then(emails::missing) {
        about("email", text);
    }
    if stages.is_empty() {
        about("page", "This scenario has no page yet.".into());
    }
    let ids: Vec<Uuid> = stages.iter().map(|s| s.id).collect();
    for (number, stage) in stages.iter().enumerate() {
        let mut add = |about, text: String| {
            found.push(Missing {
                stage: Some(stage.id),
                about,
                text,
            });
        };
        let problems = problems(&stage.html, &stage.fields, &stage.rules, &ids, in_library).len();
        if problems > 0 {
            let s = if problems == 1 { "" } else { "s" };
            let text = format!("This page has {problems} problem{s}. Open it to see more.");
            add("problems", text);
        }
        if number + 1 < stages.len() && !forms[number] {
            let text = "People cannot get on from here: the page has no form.";
            add("form", text.into());
        }
        let password = stage.fields.iter().any(|f| f.handling.is_password());
        if password && in_library && stage.service_kind.is_none() {
            let text = "Choose the kind of service that this page asks a password for.";
            add("service", text.into());
        }
        if password && !in_library && stage.service.is_none() {
            let text = "Choose the service that this page asks a password for.";
            add("service", text.into());
        }
    }
    found
}

/// However many pages there are to work on, half of the processors stay free for the rest.
static AT_ONCE: LazyLock<Semaphore> = LazyLock::new(|| {
    let processors = std::thread::available_parallelism().map_or(1, NonZero::get);
    Semaphore::new((processors / 2).max(1))
});

/// Work on pages takes a while, so it does not run where requests are answered.
pub(crate) async fn aside<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    let turn = AT_ONCE.acquire().await.map_err(ApiError::internal)?;
    // The turn is over when the work is, also if nobody waits for it any more.
    let work = move || {
        let _turn = turn;
        work()
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(ApiError::internal)
}

fn stage_short(stage: &Stage) -> Value {
    json!({
        "id": stage.id,
        "name": stage.name,
        "slug": stage.slug,
        "service": stage.service,
        "service_kind": stage.service_kind,
        "version": stage.version,
        "updated": stage.row.updated,
        "fields": stage.fields,
        "rules": stage.rules,
        // Whether there is a report about what was changed then.
        "imported": stage.row.content.report.is_some(),
    })
}

fn problem_json((problem, rule): &(Problem, Option<usize>)) -> Value {
    json!({"line": problem.line, "text": problem.text, "rule": rule})
}

/// A page with everything that its editor shows.
pub async fn stage_json(ctx: &AppContext, stage: Stage) -> Result<Value, ApiError> {
    let files = files_json(ctx, &stage).await?;
    aside(move || {
        let mut shown = stage_short(&stage);
        shown["scenario"] = json!(stage.row.scenario_id);
        shown["html"] = json!(stage.html);
        shown["report"] = json!(stage.row.content.report);
        shown["inspection"] = json!(pages::inspect(&stage.html));
        shown["files"] = json!(files);
        shown
    })
    .await
}

pub async fn to_json(ctx: &AppContext, s: &Scenario, place: &Place) -> Result<Value, ApiError> {
    let stages = stages(ctx, s.id).await?;
    let email = emails::of(ctx, s).await?;
    let email_shown = email.as_ref().map(emails::short);
    let in_library = s.company_id.is_none();
    let redirect = s.about.redirect_url.clone();
    let (shown, missing) = aside(move || {
        let forms = forms(&stages);
        let steps = stages.iter().map(|s| Step {
            id: s.id,
            rules: &s.rules,
        });
        let ways = rules::ways(&steps.collect::<Vec<_>>(), &forms, redirect.as_deref());
        let shown = stages.iter().zip(ways).map(|(stage, way)| {
            let mut shown = stage_short(stage);
            shown["reached"] = json!(way.reached);
            shown["leads_on"] = json!(way.leads_on);
            shown
        });
        let shown: Vec<Value> = shown.collect();
        (shown, missing(email.as_ref(), &stages, &forms, in_library))
    })
    .await?;
    let campaign = campaigns::around(ctx, s).await?;
    let missing: Vec<Value> = missing
        .iter()
        .map(|m| json!({"stage": m.stage, "about": m.about, "text": m.text}))
        .collect();
    let (company, library) = place.json();
    Ok(json!({
        "id": s.id,
        // One of these two is `null`.
        "company": company,
        "library": library,
        "created": s.created,
        "updated": s.updated,
        "name": s.about.name,
        "description": s.about.description,
        "language": s.about.language,
        "tags": s.about.tags,
        "redirect_url": s.about.redirect_url,
        // Whose copy it is, if it is one.
        "campaign": campaign,
        "email": email_shown,
        "stages": shown,
        "missing": missing,
    }))
}

pub async fn list(ctx: &AppContext, access: &CompanyAccess) -> Result<Vec<Value>, ApiError> {
    let rows = siphon_db::scenarios::list(&ctx.db.pool, access.company.id).await?;
    list_of(ctx, rows).await
}

/// The tags in use at a place, to choose from. Others never learn what a company calls its own.
pub async fn tags(ctx: &AppContext, place: &Place) -> Result<Vec<String>, ApiError> {
    let mut all = siphon_db::scenarios::tags(&ctx.db.pool, place.company_id()).await?;
    all.sort();
    Ok(tidy(all))
}

/// Each tag once, however it is written, in the order of the alphabet.
fn tidy(tags: Vec<String>) -> Vec<String> {
    let mut each = BTreeMap::new();
    for tag in tags {
        each.entry(text::same_name(&tag)).or_insert(tag);
    }
    each.into_values().collect()
}

pub(crate) async fn list_of(ctx: &AppContext, rows: Vec<Scenario>) -> Result<Vec<Value>, ApiError> {
    let mut out = Vec::with_capacity(rows.len());
    // One after the other: together their pages could be large.
    for row in rows {
        let stages = stages(ctx, row.id).await?;
        let email = emails::of(ctx, &row).await?;
        let fields_first = stages.first().map(|s| s.fields.len());
        let in_library = row.company_id.is_none();
        let asks: BTreeSet<String> = stages.iter().filter_map(asked_kind).collect();
        let (pages, missing) = aside(move || {
            let names: Vec<String> = stages.iter().map(|s| s.name.clone()).collect();
            (
                names,
                missing(email.as_ref(), &stages, &forms(&stages), in_library).len(),
            )
        })
        .await?;
        out.push(json!({
            "id": row.id,
            "created": row.created,
            "updated": row.updated,
            "name": row.about.name,
            "description": row.about.description,
            "language": row.about.language,
            "tags": row.about.tags,
            "asks": asks,
            "pages": pages,
            "missing": missing,
            "fields_first": fields_first,
        }));
    }
    Ok(out)
}

// ---- changing ----

/// Before a scenario changes: not everybody can do that, and nobody after the end of its campaign.
pub(crate) async fn change(ctx: &AppContext, place: &Place, s: &Scenario) -> Result<(), ApiError> {
    place.require_change()?;
    campaigns::check_change(ctx, s).await
}

/// After a change: tells the agents, and writes the audit entry.
async fn record(
    ctx: &AppContext,
    event: Event,
    place: &Place,
    s: &Scenario,
    page: Option<(Uuid, &str)>,
    mut details: Value,
) {
    ctx.agents.changed();
    // What people typed before may have to be read again.
    ctx.arrived.notify_one();
    place.note(&mut details);
    if let Some(campaign) = s.campaign_id {
        details["campaign_id"] = json!(campaign);
    }
    let subject = match page {
        Some((id, name)) => {
            details["scenario"] = json!(s.about.name);
            details["scenario_id"] = json!(s.id);
            Subject::new("page", id, name)
        }
        None => Subject::new("scenario", s.id, &s.about.name),
    };
    let actor = Some(&place.caller().user);
    audit::record(ctx, event, actor, Some(subject), details).await;
}

/// After there is a new scenario.
pub(crate) async fn made(
    ctx: &AppContext,
    event: Event,
    place: &Place,
    s: &Scenario,
    details: Value,
) {
    record(ctx, event, place, s, None, details).await;
}

fn check_name(input: &mut Input, name: &str) {
    if name.is_empty() {
        input.error("name", "Enter a name.");
    }
}

/// `{name, description, language, tags, redirect_url}`: a scenario without a page.
pub async fn create(
    ctx: &AppContext,
    place: &Place,
    body: Map<String, Value>,
) -> Result<Scenario, ApiError> {
    place.require_change()?;
    let mut input = Input::new(body);
    let new = Whole {
        about: read_about(About::default(), &mut input),
        ..Whole::default()
    };
    input.finish()?;
    let s = siphon_db::scenarios::insert(&ctx.db.pool, place.company_id(), &new).await?;
    made(ctx, Event::ScenarioCreated, place, &s, json!({})).await;
    Ok(s)
}

/// The address as a browser writes it, or what is wrong with it.
pub(crate) fn read_url(typed: &str) -> Result<Option<String>, &'static str> {
    if typed.is_empty() {
        return Ok(None);
    }
    if typed.contains("{{") {
        return Err("Placeholders are not possible here.");
    }
    let url = reqwest::Url::parse(typed).ok();
    let web = url.filter(|u| ["http", "https"].contains(&u.scheme()) && u.has_host());
    let web = web.ok_or("Enter a whole address, such as https://intranet.example.com/thanks.")?;
    Ok(Some(web.to_string()))
}

/// Puts `{name, description, language, tags, redirect_url}` over what is there.
pub(crate) fn read_about(mut a: About, input: &mut Input) -> About {
    let mut typed = a.redirect_url.unwrap_or_default();
    input.text("name", NAME_MAX, &mut a.name);
    input.text("description", DESCRIPTION_MAX, &mut a.description);
    input.text("language", 20, &mut a.language);
    read_tags(input, &mut a.tags);
    input.text("redirect_url", URL_MAX, &mut typed);
    check_name(input, &a.name);
    let two = a.language.len() == 2 && a.language.bytes().all(|b| b.is_ascii_lowercase());
    if !two && !a.language.is_empty() {
        input.error(
            "language",
            "Enter the two letters of the language, such as en or pl.",
        );
    }
    a.redirect_url = read_url(&typed).unwrap_or_else(|message| {
        input.error("redirect_url", message);
        None
    });
    a
}

fn read_tags(input: &mut Input, tags: &mut Vec<String>) {
    let Some(typed) = input.list("tags", TAGS_MAX) else {
        return;
    };
    let words = |tag: &String| tag.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut typed: Vec<String> = typed.iter().map(words).collect();
    typed.retain(|tag| !tag.is_empty());
    if typed.iter().any(|tag| tag.chars().count() > TAG_MAX) {
        input.error("tags", format!("A tag has at most {TAG_MAX} characters."));
    } else if typed.iter().any(|tag| tag.chars().any(char::is_control)) {
        input.error("tags", "Use tags without control characters.");
    } else {
        *tags = tidy(typed);
    }
}

pub async fn update(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    body: Map<String, Value>,
) -> Result<Scenario, ApiError> {
    change(ctx, place, s).await?;
    let mut input = Input::new(body);
    let about = read_about(s.about.clone(), &mut input);
    input.finish()?;
    let now = siphon_db::scenarios::save(&ctx.db.pool, s.id, &about)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (old, new) = (s.about.clone(), now.about.clone());
    let changes = audit::changes([
        ("name", old.name, new.name),
        ("description", old.description, new.description),
        ("language", old.language, new.language),
        ("tags", old.tags.join(", "), new.tags.join(", ")),
        (
            "redirect_url",
            old.redirect_url.unwrap_or_default(),
            new.redirect_url.unwrap_or_default(),
        ),
    ]);
    if changes["changed"] != json!([]) {
        record(ctx, Event::ScenarioUpdated, place, &now, None, changes).await;
    }
    Ok(now)
}

pub async fn delete(ctx: &AppContext, place: &Place, s: &Scenario) -> Result<(), ApiError> {
    place.require_change()?;
    if s.campaign_id.is_some() {
        return Err(ApiError::conflict(
            "This belongs to a campaign and goes only together with it.",
        ));
    }
    if let Some(keys) = siphon_db::scenarios::delete(&ctx.db.pool, s.id).await? {
        files::remove_content(ctx, &keys).await;
        record(ctx, Event::ScenarioDeleted, place, s, None, json!({})).await;
    }
    Ok(())
}

/// `{stages: [id]}`: every page once, in its new order.
pub async fn reorder(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    body: Map<String, Value>,
) -> Result<(), ApiError> {
    change(ctx, place, s).await?;
    const MESSAGE: &str = "Name every page of the scenario exactly once.";
    let mut input = Input::new(body);
    let order: Option<Vec<Uuid>> = input.json("stages", MESSAGE);
    input.finish()?;
    let order = order.unwrap_or_default();
    if !siphon_db::scenarios::reorder(&ctx.db.pool, s.id, &order).await? {
        return Err(ApiError::field("stages", MESSAGE));
    }
    let details = json!({"changed": ["order"]});
    record(ctx, Event::ScenarioUpdated, place, s, None, details).await;
    Ok(())
}

// ---- pages ----

/// An address made of a name: "Dziękujemy!" becomes "dziekujemy".
pub(crate) fn slug_of(name: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().nfd() {
        match c {
            'ł' => slug.push('l'),
            'ß' => slug.push_str("ss"),
            'ø' => slug.push('o'),
            'đ' => slug.push('d'),
            c if c.is_ascii_alphanumeric() => slug.push(c),
            // The marks that `nfd` takes off the letters.
            '\u{300}'..='\u{36f}' => {}
            _ if slug.is_empty() || slug.ends_with('-') => {}
            _ => slug.push('-'),
        }
    }
    // Room for the number that a second one of its kind gets.
    slug.truncate(SLUG_MAX - 4);
    match slug.trim_end_matches('-') {
        "" => "page".into(),
        slug => slug.into(),
    }
}

pub(crate) fn is_slug(slug: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=SLUG_MAX).contains(&slug.len()) && slug.chars().all(plain)
}

fn too_many_pages() -> ApiError {
    ApiError::bad_request(format!("A scenario can have up to {STAGES_MAX} pages."))
}

/// A page to begin with: a heading, a form and a button.
fn first_draft(name: &str) -> String {
    let name = text::escaped(name);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name}</title>
<style>
body {{ font: 16px/1.5 system-ui, sans-serif; max-width: 26rem; margin: 10vh auto; padding: 0 1rem; }}
label {{ display: block; margin: 1rem 0 .25rem; }}
input, button {{ font: inherit; padding: .5rem .75rem; box-sizing: border-box; }}
input {{ width: 100%; }}
button {{ margin-top: 1rem; }}
</style>
</head>
<body>
<h1>{name}</h1>
<form method="post">
<button type="submit">Continue</button>
</form>
</body>
</html>
"#
    )
}

/// `{name}`: a new page at the end.
pub async fn create_stage(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    body: Map<String, Value>,
) -> Result<Stage, ApiError> {
    change(ctx, place, s).await?;
    let mut input = Input::new(body);
    let mut name = String::new();
    input.text("name", NAME_MAX, &mut name);
    check_name(&mut input, &name);
    input.finish()?;
    let content = StageContent {
        slug: slug_of(&name),
        html: first_draft(&name),
        name,
        fields: json!([]),
        rules: json!([]),
        ..StageContent::default()
    };
    let row = siphon_db::scenarios::insert_stage(&ctx.db.pool, s.id, &content, &[], STAGES_MAX)
        .await?
        .ok_or_else(too_many_pages)?;
    let page = Some((row.id, row.content.name.as_str()));
    record(ctx, Event::PageCreated, place, s, page, json!({})).await;
    row.try_into()
}

/// What somebody uploads or pastes as a page.
pub struct Upload {
    pub file_name: String,
    pub data: Vec<u8>,
    /// One of several pages in a ZIP.
    pub page: Option<String>,
    /// For the page; else its title.
    pub name: Option<String>,
}

/// A page that gets a new content, in the version that somebody has seen.
#[derive(Clone, Copy, Debug)]
pub struct Replaced {
    pub stage: Uuid,
    pub version: i32,
}

/// A new page from a file, or a new content for the page `replaces`: then its name, address,
/// service and rules stay, and so does what was decided about fields that are still there.
pub async fn import(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    replaces: Option<Replaced>,
    upload: Upload,
) -> Result<Stage, ApiError> {
    change(ctx, place, s).await?;
    let old = match replaces {
        Some(r) => {
            let old = stage(ctx, s, r.stage).await?;
            if old.version != r.version {
                return Err(changed_meanwhile());
            }
            Some(old)
        }
        None => None,
    };
    let named = upload.name.clone();
    let brand = place.brand(ctx).await?;
    let made = aside(move || -> Result<Imported, ApiError> {
        let made = pages::import(&upload.file_name, &upload.data, upload.page.as_deref())?;
        // It must be possible to finish it, too.
        pages::render(&made.html, &made.files, &brand, View::Page)?;
        Ok(made)
    })
    .await??;
    let name = named.filter(|n| !n.trim().is_empty()).unwrap_or(made.name);
    let name: String = name.trim().chars().take(NAME_MAX).collect();
    let mut fields = made.fields;
    let mut content = match &old {
        Some(old) => {
            keep_decided(&mut fields, &old.fields);
            old.row.content.clone()
        }
        None => StageContent {
            slug: slug_of(&name),
            name: if name.is_empty() { "Page".into() } else { name },
            rules: json!([]),
            ..StageContent::default()
        },
    };
    check_travels(ctx, s, &content.name, &fields).await?;
    content.html = made.html;
    content.fields = json!(fields);
    content.report = Some(json!(made.report));

    let stored = page_files::store(ctx, place, &made.files).await?;
    let pool = &ctx.db.pool;
    let saved = match &old {
        Some(old) => {
            siphon_db::scenarios::save_stage(pool, old.id, old.version, &content, Some(&stored))
                .await
                .map(|saved| saved.ok_or_else(changed_meanwhile))
        }
        None => siphon_db::scenarios::insert_stage(pool, s.id, &content, &stored, STAGES_MAX)
            .await
            .map(|row| Ok((row.ok_or_else(too_many_pages)?, Vec::new()))),
    };
    let (row, keys) = match saved.map_err(ApiError::from).flatten() {
        Ok(saved) => saved,
        Err(e) => {
            page_files::drop_stored(ctx, &stored).await;
            return Err(e);
        }
    };
    files::remove_content(ctx, &keys).await;
    let page = Some((row.id, row.content.name.as_str()));
    let details = json!({"files": stored.len(), "replaced": old.is_some()});
    record(ctx, Event::PageImported, place, s, page, details).await;
    row.try_into()
}

fn changed_meanwhile() -> ApiError {
    ApiError::conflict(
        "Somebody changed this page meanwhile. Copy your changes, then load it again.",
    )
}

/// Reads the parts of a page over those it has.
fn read_content(old: &Stage, input: &mut Input) -> Result<StageContent, ApiError> {
    let mut c = old.row.content.clone();
    input.text("name", NAME_MAX, &mut c.name);
    check_name(input, &c.name);
    input.text("slug", SLUG_MAX, &mut c.slug);
    if !is_slug(&c.slug) {
        input.error("slug", "Use small letters a to z, digits and hyphens.");
    }
    if let Some(html) = input.json::<String>("html", "This must be text.") {
        c.html = html;
    }
    if c.html.len() > HTML_MAX {
        let size = megabytes(c.html.len());
        let max = megabytes(HTML_MAX);
        input.error(
            "html",
            format!("This page has {size} of HTML. It can have up to {max}."),
        );
    }
    if let Some(service) = input.json("service", "This must be the id of a service.") {
        c.service_id = service;
    }
    if let Some(kind) = input.json("service_kind", "This must be the kind of a service.") {
        c.service_kind = kind;
    }
    let fields = "This must be a list of {name, label, handling}.";
    if let Some(mut fields) = input.json::<Vec<StageField>>("fields", fields) {
        for field in &mut fields {
            let label: String = field.label.trim().chars().take(NAME_MAX).collect();
            field.label = if label.is_empty() {
                field.name.clone()
            } else {
                label
            };
        }
        all_or_none(&mut fields);
        c.fields = json!(fields);
    }
    let rules = "This must be a list of {field, test, then}.";
    if let Some(rules) = input.json::<Vec<Rule>>("rules", rules) {
        if rules.len() > RULES_MAX {
            input.error("rules", format!("A page can have up to {RULES_MAX} rules."));
        }
        c.rules = json!(rules);
    }
    // The database cannot keep this character.
    for (name, text) in [
        ("html", &c.html),
        ("fields", &c.fields.to_string()),
        ("rules", &c.rules.to_string()),
    ] {
        if text.contains('\0') || name != "html" && text.contains("\\u0000") {
            input.error(name, "Remove the character with the number 0.");
        }
    }
    Ok(c)
}

/// `{version, name, slug, html, service, fields, rules}`. Only `version` has to be there: the one
/// that was changed.
pub async fn update_stage(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    id: Uuid,
    body: Map<String, Value>,
) -> Result<Stage, ApiError> {
    change(ctx, place, s).await?;
    let old = stage(ctx, s, id).await?;
    let mut input = Input::new(body);
    let version = input.json::<i32>("version", "This must be a number.");
    let new = read_content(&old, &mut input)?;
    let pool = &ctx.db.pool;
    if let Some(service) = new.service_id.filter(|_| new.service_id != old.service) {
        let there = match place.company_id() {
            Some(company) => siphon_db::services::get(pool, company, service).await?,
            None => None,
        };
        if there.is_none() {
            let text = match place {
                Place::Company(_) => "This company has no such service.",
                Place::Library(_) => "In the library a page names only the kind of service.",
            };
            input.error("service", text);
        }
    }
    if new.service_kind != old.service_kind {
        let known = |kind: &String| services::KINDS.contains(&kind.as_str());
        if place.company().is_some() {
            input.error("service_kind", "Choose a service of the company instead.");
        } else if !new.service_kind.as_ref().is_none_or(known) {
            let kinds = services::KINDS.join(", ");
            input.error("service_kind", format!("Choose one of: {kinds}."));
        }
    }
    let Some(version) = version else {
        input.error("version", "Name the version that you changed.");
        return input.finish().and(Err(ApiError::not_found()));
    };
    input.finish()?;
    if version != old.version {
        return Err(changed_meanwhile());
    }
    let before = &old.row.content;
    if new == *before {
        return Ok(old);
    }
    let mut changed = Vec::new();
    for (name, same) in [
        ("name", new.name == before.name),
        ("slug", new.slug == before.slug),
        ("html", new.html == before.html),
        (
            "service",
            new.service_id == before.service_id && new.service_kind == before.service_kind,
        ),
        ("fields", new.fields == before.fields),
        ("rules", new.rules == before.rules),
    ] {
        if !same {
            changed.push(name);
        }
    }
    let fields: Vec<StageField> =
        serde_json::from_value(new.fields.clone()).map_err(ApiError::internal)?;
    check_travels(ctx, s, &new.name, &fields).await?;
    let rules: Vec<Rule> = serde_json::from_value(new.rules.clone()).map_err(ApiError::internal)?;
    if rules.iter().any(|r| r.person().is_some())
        && let Some(agent) = campaigns::is_led_by_older(ctx, s, agents::ignores_people).await?
    {
        return Err(ApiError::conflict(agents::too_old_for_people(&agent.name)));
    }
    if ["html", "fields", "rules"]
        .iter()
        .any(|part| changed.contains(part))
    {
        check_content(ctx, place, s, id, &new).await?;
    }
    let saved = siphon_db::scenarios::save_stage(pool, id, version, &new, None).await;
    let (row, _) = match saved {
        Err(e) if e.is_unique_violation() => {
            let message = "This is the address of another page. Choose another one.";
            return Err(ApiError::field("slug", message));
        }
        saved => saved?.ok_or_else(changed_meanwhile)?,
    };
    let page = Some((row.id, row.content.name.as_str()));
    let details = json!({"changed": changed});
    record(ctx, Event::PageUpdated, place, s, page, details).await;
    row.try_into()
}

/// People get a page of a running campaign right away, so what its start asks for holds here, too.
async fn check_travels(
    ctx: &AppContext,
    s: &Scenario,
    page: &str,
    fields: &[StageField],
) -> Result<(), ApiError> {
    if asks(fields) && campaigns::is_open(ctx, s).await? {
        return Err(ApiError::conflict(https_missing(page)));
    }
    Ok(())
}

/// Fields that somebody has decided about stay as they are.
fn keep_decided(suggested: &mut [StageField], decided: &[StageField]) {
    for field in &mut *suggested {
        if let Some(before) = decided.iter().find(|f| f.name == field.name) {
            *field = before.clone();
        }
    }
    all_or_none(suggested);
}

/// Refuses a page that would not work, and names every problem.
async fn check_content(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    id: Uuid,
    new: &StageContent,
) -> Result<(), ApiError> {
    let ids: Vec<Uuid> = stages(ctx, s.id).await?.iter().map(|s| s.id).collect();
    let files = page_files::read_all(ctx, Owner::Stage(id)).await?;
    let brand = place.brand(ctx).await?;
    let in_library = place.company().is_none();
    let new = new.clone();
    let found = aside(move || -> Result<_, ApiError> {
        let fields: Vec<StageField> =
            serde_json::from_value(new.fields).map_err(ApiError::internal)?;
        let rules: Vec<Rule> = serde_json::from_value(new.rules).map_err(ApiError::internal)?;
        let found = problems(&new.html, &fields, &rules, &ids, in_library);
        if found.is_empty() {
            // It must be possible to finish it, too.
            pages::render(&new.html, &files, &brand, View::Page)?;
        }
        Ok(found)
    })
    .await??;
    if found.is_empty() {
        return Ok(());
    }
    let count = match found.len() {
        1 => "one problem".to_string(),
        n => format!("{n} problems"),
    };
    let body = json!({
        "detail": format!("This page has {count}. Correct it, then save."),
        "code": "page_problems",
        "problems": found.iter().map(problem_json).collect::<Vec<_>>(),
    });
    Err(ApiError::with_body(400, body))
}

pub async fn delete_stage(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    id: Uuid,
) -> Result<(), ApiError> {
    change(ctx, place, s).await?;
    let old = stage(ctx, s, id).await?;
    let all = stages(ctx, s.id).await?;
    let leads = |rule: &Rule| rule.then == rules::Then::GoTo { stage: id };
    let mut others = all.iter().filter(|s| s.id != id);
    if let Some(other) = others.find(|s| s.rules.iter().any(leads)) {
        return Err(ApiError::conflict(format!(
            "A rule of the page “{}” leads to this page. Change that rule first.",
            other.name
        )));
    }
    let keys = siphon_db::scenarios::delete_stage(&ctx.db.pool, id).await?;
    files::remove_content(ctx, &keys).await;
    let page = Some((id, old.name.as_str()));
    record(ctx, Event::PageDeleted, place, s, page, json!({})).await;
    Ok(())
}

/// A page while somebody writes it: `{html, fields, rules, styles, view}`. Nothing is saved.
/// `fields` are those that were decided about; the answer has the fields that the page needs now.
/// `styles` are the texts of files with styles or drawings that are being changed, too. With the view "design"
/// it also has the page as the editor shows it.
pub async fn view(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    stage: &Stage,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    let mut input = Input::new(body);
    let mut view = "design".to_string();
    input.text("view", 20, &mut view);
    if view != "design" && view != "none" {
        input.error("view", "Choose one of: design, none.");
    }
    let new = read_content(stage, &mut input)?;
    let styles = page_files::unsaved(&mut input);
    input.finish()?;
    let decided: Vec<StageField> =
        serde_json::from_value(new.fields).map_err(ApiError::internal)?;
    let rules: Vec<Rule> = serde_json::from_value(new.rules).map_err(ApiError::internal)?;
    let html = new.html;
    let ids: Vec<Uuid> = stages(ctx, s.id).await?.iter().map(|s| s.id).collect();
    let mut files = page_files::read_all(ctx, Owner::Stage(stage.id)).await?;
    page_files::replace_styles(&mut files, styles);
    let brand = place.brand(ctx).await?;
    let in_library = place.company().is_none();
    aside(move || {
        let shown = match view.as_str() {
            "design" => Some(pages::render(&html, &files, &brand, View::Design)?),
            _ => None,
        };
        let mut fields = pages::suggested(&html);
        keep_decided(&mut fields, &decided);
        let problems = problems(&html, &fields, &rules, &ids, in_library);
        let needs = pages::needs(&html, &files);
        Ok(json!({
            "html": shown,
            "inspection": pages::inspect(&html),
            "fields": fields,
            "problems": problems.iter().map(problem_json).collect::<Vec<_>>(),
            "missing": needs.missing,
            "elsewhere": needs.elsewhere,
            "used": needs.used,
            "colour": brand.colour,
        }))
    })
    .await?
}

// ---- files of a page ----

pub async fn files_json(ctx: &AppContext, stage: &Stage) -> Result<Vec<Value>, ApiError> {
    page_files::list(ctx, Owner::Stage(stage.id)).await
}

pub async fn file(
    ctx: &AppContext,
    stage: &Stage,
    id: Uuid,
) -> Result<(StoredFile, Vec<u8>), ApiError> {
    page_files::read(ctx, Owner::Stage(stage.id), id).await
}

pub async fn put_file(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    stage: &Stage,
    new: NewFile,
) -> Result<Value, ApiError> {
    change(ctx, place, s).await?;
    let of = Owner::Stage(stage.id);
    let (path, file) = page_files::put(ctx, place, of, stage.html.clone(), new).await?;
    let page = Some((stage.id, stage.name.as_str()));
    let details = json!({"changed": ["files"], "file": path});
    record(ctx, Event::PageUpdated, place, s, page, details).await;
    Ok(file)
}

pub async fn delete_file(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    stage: &Stage,
    id: Uuid,
) -> Result<(), ApiError> {
    change(ctx, place, s).await?;
    let path = page_files::remove(ctx, Owner::Stage(stage.id), id).await?;
    let page = Some((stage.id, stage.name.as_str()));
    let details = json!({"changed": ["files"], "file": path});
    record(ctx, Event::PageUpdated, place, s, page, details).await;
    Ok(())
}

// ---- parts that somebody keeps ----

fn as_block(stage: &Stage) -> Around {
    Around {
        of: Owner::Stage(stage.id),
        kind: Kind::Page,
        html: stage.html.clone(),
    }
}

/// `{name, html}`: keeps a part of a page.
pub async fn keep_block(
    ctx: &AppContext,
    place: &Place,
    stage: &Stage,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    blocks::keep(ctx, place, as_block(stage), body).await
}

/// The files of a block come to a page. The answer has its HTML for the page.
pub async fn use_block(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    stage: &Stage,
    id: Uuid,
) -> Result<Value, ApiError> {
    change(ctx, place, s).await?;
    let block = blocks::bring(ctx, place, as_block(stage), id).await?;
    if block.files > 0 {
        let page = Some((stage.id, stage.name.as_str()));
        let details = json!({"changed": ["files"], "block": block.name});
        record(ctx, Event::PageUpdated, place, s, page, details).await;
    }
    Ok(json!({"html": block.html, "files": files_json(ctx, stage).await?}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_addresses() {
        for (name, slug) in [
            ("Company sign-in", "company-sign-in"),
            ("  Źdźbło, ŁÓDŹ & Straße! ", "zdzblo-lodz-strasse"),
            ("Вход", "page"),
            ("", "page"),
            ("--", "page"),
        ] {
            assert_eq!(slug_of(name), slug, "{name}");
        }
        let long = slug_of(&"ab ".repeat(40));
        assert!(long.len() <= 36 && !long.ends_with('-'), "{long}");
    }
}
