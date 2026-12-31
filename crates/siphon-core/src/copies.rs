//! Copies of scenarios: out of the library into companies and campaigns, back into it, and beside
//! the first one.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use siphon_db::emails::EmailContent;
use siphon_db::scenarios::{StageContent, Whole};
use siphon_protocol::rules::{Rule, Then};
use uuid::Uuid;

use crate::access::{self, Caller};
use crate::audit::Event;
use crate::input::Input;
use crate::page_files::{self, Owner};
use crate::pages::mentions::{Names, without};
use crate::pages::{self, Files, Kind};
use crate::scenarios::{self, Place, Scenario};
use crate::{ApiError, AppContext, attachments, library, mentions};

/// For pages of the source: which service of the company they imitate in the copy.
pub(crate) type Services = HashMap<Uuid, Option<Uuid>>;

pub(crate) fn read_services(input: &mut Input) -> Services {
    let message = "This must say for ids of pages which service they imitate.";
    input.json("services", message).unwrap_or_default()
}

/// How a copy differs from its source.
#[derive(Default)]
pub(crate) struct Wishes {
    pub services: Services,
    /// Puts a placeholder where these names stand.
    pub without: Option<Arc<Names>>,
}

/// The files in the storage that a new scenario got so far.
#[derive(Default)]
pub(crate) struct Stored(Vec<(String, Uuid)>);

impl Stored {
    pub async fn keep(
        &mut self,
        ctx: &AppContext,
        to: &Place,
        files: &Files,
    ) -> Result<Vec<(String, Uuid)>, ApiError> {
        let stored = page_files::store(ctx, to, files).await?;
        self.0.extend(stored.iter().cloned());
        Ok(stored)
    }

    async fn copy(
        &mut self,
        ctx: &AppContext,
        to: &Place,
        from: Owner,
    ) -> Result<Vec<(String, Uuid)>, ApiError> {
        self.keep(ctx, to, &page_files::read_all(ctx, from).await?)
            .await
    }

    /// When there will be no scenario for them.
    pub async fn remove(self, ctx: &AppContext) {
        page_files::drop_stored(ctx, &self.0).await;
    }
}

/// Goes on when the caller hangs up, so that it is there with everything, or not at all.
pub(crate) async fn to_the_end<T: Send + 'static>(
    work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::spawn(work).await.map_err(ApiError::internal)?
}

/// Refuses when the scenario changed since it was looked up. After everything of it was read, this
/// says that all of it belongs together.
pub(crate) async fn unchanged(ctx: &AppContext, s: &Scenario) -> Result<(), ApiError> {
    let now = siphon_db::scenarios::get(&ctx.db.pool, s.id).await?;
    if now.is_some_and(|now| now.updated == s.updated) {
        return Ok(());
    }
    Err(ApiError::conflict(
        "Somebody changed this scenario just now. Load it again.",
    ))
}

/// The texts of a scenario with the ids that they have there.
pub(crate) struct Content {
    pub email: Option<(Uuid, EmailContent)>,
    pub stages: Vec<(Uuid, StageContent)>,
}

/// What a copy gets. When it leaves its company, services become only their kind, and the rules
/// about its people stay there.
pub(crate) async fn content(
    ctx: &AppContext,
    s: &Scenario,
    leaves: bool,
    wishes: &Wishes,
) -> Result<Content, ApiError> {
    let pool = &ctx.db.pool;
    let mut email = siphon_db::emails::of(pool, s.id).await?;
    if let Some(email) = email.as_mut().map(|row| &mut row.content) {
        if leaves {
            email.report = None;
        }
        if let Some(names) = &wishes.without {
            let of_text = |text: &str| without(text, &names.in_text(text));
            email.subject = of_text(&email.subject);
            email.text = of_text(&email.text);
            for a in &mut email.attachments {
                for part in [&mut a.name, &mut a.title, &mut a.text, &mut a.button] {
                    *part = of_text(part);
                }
            }
            let designs = email.attachments.iter_mut().map(|a| &mut a.html);
            for html in designs.chain([&mut email.html]) {
                *html = without_names(names, std::mem::take(html), Kind::Email).await?;
            }
        }
    }
    let mut stages = Vec::new();
    for row in siphon_db::scenarios::stages(pool, &[s.id]).await? {
        let mut content = row.content;
        if let Some(names) = &wishes.without {
            content.html = without_names(names, content.html, Kind::Page).await?;
        }
        if let Some(service) = wishes.services.get(&row.id) {
            content.service_id = *service;
        }
        if leaves {
            // Its name says something about the company.
            if let Some((company, id)) = s.company_id.zip(content.service_id.take())
                && let Some(service) = siphon_db::services::get(pool, company, id).await?
            {
                content.service_kind = Some(service.fields.kind);
            }
            content.report = None;
            content.rules = rules_without_people(&content.rules)?;
        }
        stages.push((row.id, content));
    }
    Ok(Content {
        email: email.map(|row| (row.id, row.content)),
        stages,
    })
}

/// Everything of a scenario for a copy at `to`, under new ids.
pub(crate) async fn whole(
    ctx: &AppContext,
    s: &Scenario,
    to: &Place,
    wishes: &Wishes,
    stored: &mut Stored,
) -> Result<Whole, ApiError> {
    let content = content(ctx, s, to.company().is_none(), wishes).await?;
    let ids = content.stages.iter().map(|(id, _)| (*id, Uuid::new_v4()));
    let ids: HashMap<Uuid, Uuid> = ids.collect();
    check_services(ctx, to, &ids, &wishes.services).await?;
    let mut whole = Whole {
        about: s.about.clone(),
        ..Whole::default()
    };
    if let Some((id, email)) = content.email {
        let mut files = page_files::read_all(ctx, Owner::Email(id)).await?;
        attachments::drop_unused(&email.attachments, &mut files);
        let files = stored.keep(ctx, to, &files).await?;
        whole.email = Some((email, files));
    }
    for (id, mut page) in content.stages {
        page.rules = rules_with(&page.rules, &ids)?;
        let files = stored.copy(ctx, to, Owner::Stage(id)).await?;
        whole.stages.push((ids[&id], page, files));
    }
    unchanged(ctx, s).await?;
    Ok(whole)
}

/// The address after the last page, unless it names the company.
pub(crate) fn end_without(url: Option<String>, names: &Names) -> Option<String> {
    url.filter(|url| names.in_text(url).is_empty())
}

async fn without_names(names: &Arc<Names>, html: String, kind: Kind) -> Result<String, ApiError> {
    let names = names.clone();
    let html = scenarios::aside(move || without(&html, &names.in_html(&html))).await?;
    pages::not_too_long(&html, kind)?;
    Ok(html)
}

async fn check_services(
    ctx: &AppContext,
    to: &Place,
    pages: &HashMap<Uuid, Uuid>,
    services: &Services,
) -> Result<(), ApiError> {
    let wrong = |text: &str| Err(ApiError::field("services", text));
    if services.keys().any(|page| !pages.contains_key(page)) {
        return wrong("The scenario has no such page. Load it again.");
    }
    for service in services.values().flatten() {
        let Some(company) = to.company_id() else {
            return wrong("In the library a page names only the kind of service.");
        };
        let there = siphon_db::services::get(&ctx.db.pool, company, *service).await?;
        if there.is_none() {
            return wrong("This company has no such service.");
        }
    }
    Ok(())
}

/// The rules of a page without those about departments and positions.
fn rules_without_people(rules: &Value) -> Result<Value, ApiError> {
    let mut rules: Vec<Rule> = serde_json::from_value(rules.clone()).map_err(ApiError::internal)?;
    rules.retain(|rule| rule.person().is_none());
    Ok(json!(rules))
}

/// The rules of a page whose pages have new ids.
fn rules_with(rules: &Value, ids: &HashMap<Uuid, Uuid>) -> Result<Value, ApiError> {
    let mut rules: Vec<Rule> = serde_json::from_value(rules.clone()).map_err(ApiError::internal)?;
    for rule in &mut rules {
        if let Then::GoTo { stage } = &mut rule.then
            && let Some(new) = ids.get(stage)
        {
            *stage = *new;
        }
    }
    Ok(json!(rules))
}

/// What somebody saw before a scenario leaves its company.
pub(crate) struct Looked {
    seen: Option<DateTime<Utc>>,
    pub replace_name: bool,
}

impl Looked {
    pub fn read(input: &mut Input, needed: bool) -> Self {
        let mut looked = Self {
            seen: input.json("seen", "This must be a time."),
            replace_name: false,
        };
        input.flag("replace_name", &mut looked.replace_name);
        if needed && looked.seen.is_none() {
            input.error("seen", "Look first at what still names the company.");
        }
        looked
    }

    /// Refuses when the scenario is not as it was then.
    pub async fn check(&self, ctx: &AppContext, s: &Scenario) -> Result<(), ApiError> {
        let now = siphon_db::scenarios::get(&ctx.db.pool, s.id).await?;
        if now.is_some_and(|now| Some(now.updated) == self.seen) {
            return Ok(());
        }
        Err(ApiError::conflict(
            "This scenario changed meanwhile. Look at the list again.",
        ))
    }
}

/// Where a copy goes, when the caller may put it there.
async fn target(
    ctx: &AppContext,
    caller: &Caller,
    from: &Place,
    company: Option<Uuid>,
) -> Result<Place, ApiError> {
    let to = match company {
        Some(id) => Place::Company(access::company(ctx, caller, id).await?),
        None => Place::Library(library::access(ctx, caller).await?),
    };
    to.require_change()?;
    if from.company().is_some() {
        from.require_change()?;
        if company.is_some() && company != from.company_id() {
            return Err(ApiError::field(
                "company",
                "Save it to the library first. There you see what still names the first company.",
            ));
        }
    }
    Ok(to)
}

/// `{company, name, description, language, tags, services, seen, replace_name}`: a copy for a
/// company, or with `company: null` for the library. What is not given stays as it is. `seen` is
/// what the list of [`crate::mentions`] said to somebody who looked at it.
pub async fn copy(
    ctx: &AppContext,
    s: &Scenario,
    from: &Place,
    body: Map<String, Value>,
) -> Result<(Scenario, Place), ApiError> {
    const WHERE: &str = "Say where to: the id of a company, or null for the library.";
    let mut input = Input::new(body);
    let Some(company) = input.json::<Option<Uuid>>("company", WHERE) else {
        return Err(ApiError::field("company", WHERE));
    };
    let to = target(ctx, from.caller(), from, company).await?;
    let about = scenarios::read_about(s.about.clone(), &mut input);
    let mut wishes = Wishes {
        services: read_services(&mut input),
        without: None,
    };
    let leaves = from.company().filter(|_| to.company().is_none());
    let looked = Looked::read(&mut input, leaves.is_some());
    input.finish()?;
    let mut about = about;
    if let Some(company) = leaves {
        let names = Arc::new(mentions::names(ctx, company).await?);
        about.redirect_url = end_without(about.redirect_url, &names);
        wishes.without = looked.replace_name.then_some(names);
        looked.check(ctx, s).await?;
    }

    let mut details = json!({"from": s.about.name, "from_id": s.id});
    match from.company() {
        Some(company) => details["from_company"] = json!(company.name()),
        None => details["from_library"] = json!(true),
    }
    if let Some(campaign) = s.campaign_id {
        details["from_campaign"] = json!(campaign);
    }
    let (ctx, s) = (ctx.clone(), s.clone());
    to_the_end(async move {
        let mut stored = Stored::default();
        let made = async {
            let mut whole = whole(&ctx, &s, &to, &wishes, &mut stored).await?;
            whole.about = about;
            let row = siphon_db::scenarios::insert(&ctx.db.pool, to.company_id(), &whole);
            row.await.map_err(ApiError::from)
        };
        let made = match made.await {
            Ok(made) => made,
            Err(problem) => {
                stored.remove(&ctx).await;
                return Err(problem);
            }
        };
        scenarios::made(&ctx, Event::ScenarioCopied, &to, &made, details).await;
        Ok((made, to))
    })
    .await
}
