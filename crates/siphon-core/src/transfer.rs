//! Scenarios as files: saved from a company or the library, and read into either.

use std::sync::Arc;

use serde_json::{Map, Value, json};
use siphon_db::emails::EmailContent;
use siphon_db::scenarios::{About, StageContent, Whole};
use siphon_protocol::rules::Rule;

use crate::audit::Event;
use crate::copies::{self, Looked, Stored, Wishes};
use crate::input::{Input, NAME_MAX};
use crate::page_files::{self, Owner};
use crate::pages::bundle::{self, BUNDLE_MAX, Bundle};
use crate::pages::{self, Files, Report, View};
use crate::scenarios::{self, Place, Scenario, aside};
use crate::{ApiError, AppContext, attachments, emails, mentions};

/// A file for somebody to save.
pub struct Saved {
    pub name: String,
    pub data: Vec<u8>,
}

/// `{seen, replace_name}`: the scenario as a file. What belongs to a company needs somebody who has
/// looked at what names it, as with a copy for the library.
pub async fn export(
    ctx: &AppContext,
    s: &Scenario,
    place: &Place,
    body: Map<String, Value>,
) -> Result<Saved, ApiError> {
    let company = place.company();
    if company.is_some() {
        place.require_change()?;
    }
    let mut input = Input::new(body);
    let looked = Looked::read(&mut input, company.is_some());
    input.finish()?;
    let mut about = s.about.clone();
    let mut wishes = Wishes::default();
    if let Some(company) = company {
        looked.check(ctx, s).await?;
        let names = Arc::new(mentions::names(ctx, company).await?);
        about.redirect_url = copies::end_without(about.redirect_url, &names);
        wishes.without = looked.replace_name.then_some(names);
    }

    let content = copies::content(ctx, s, true, &wishes).await?;
    let mut size = 0;
    let mut read = async |of| -> Result<Files, ApiError> {
        let files = page_files::read_all(ctx, of).await?;
        size += files.values().map(|f| f.data.len()).sum::<usize>();
        if size > BUNDLE_MAX {
            return Err(bundle::too_large());
        }
        Ok(files)
    };
    let mut made = Bundle {
        name: about.name,
        description: about.description,
        language: about.language,
        tags: about.tags,
        redirect_url: about.redirect_url,
        ..Bundle::default()
    };
    if let Some((id, email)) = content.email {
        made.email = Some(bundle::Email {
            subject: email.subject,
            html: email.html,
            text: email.text,
            attachments: email.attachments,
            files: read(Owner::Email(id)).await?,
            report: Report::default(),
        });
    }
    for (id, page) in content.stages {
        made.pages.push(bundle::Page {
            id,
            name: page.name,
            slug: page.slug,
            html: page.html,
            service_kind: page.service_kind,
            fields: serde_json::from_value(page.fields).map_err(ApiError::internal)?,
            rules: serde_json::from_value(page.rules).map_err(ApiError::internal)?,
            files: read(Owner::Stage(id)).await?,
            report: Report::default(),
        });
    }
    copies::unchanged(ctx, s).await?;
    let data = aside(move || bundle::write(&made)).await??;
    let details = json!({"replace_name": looked.replace_name});
    scenarios::made(ctx, Event::ScenarioExported, place, s, details).await;
    Ok(Saved {
        name: format!("{}.zip", scenarios::slug_of(&s.about.name)),
        data,
    })
}

/// What was changed, when there is something to tell.
fn told(report: &Report) -> Option<Value> {
    (*report != Report::default()).then(|| json!(report))
}

fn about(read: &mut Bundle) -> Result<About, ApiError> {
    let Value::Object(body) = json!({
        "name": read.name, "description": read.description, "language": read.language,
        "tags": read.tags, "redirect_url": read.redirect_url,
    }) else {
        return Err(ApiError::internal("an object is one"));
    };
    let mut input = Input::new(body);
    let about = scenarios::read_about(About::default(), &mut input);
    for page in &mut read.pages {
        let name = page.name.chars().filter(|c| !c.is_control());
        let name: String = name.take(NAME_MAX).collect();
        page.name = name.trim().into();
        if page.name.is_empty() {
            page.name = "Page".into();
        }
        if !scenarios::is_slug(&page.slug) {
            input.error(
                "pages",
                "The address of a page can have a to z, digits and hyphens.",
            );
        }
    }
    input.finish().map_err(|e| {
        let text = format!("This file cannot be used: {}", e.first_message());
        ApiError::bad_request(text)
    })?;
    Ok(about)
}

/// A new scenario of a company or of the library from a file that anybody can have written.
pub async fn import(ctx: &AppContext, place: &Place, data: Vec<u8>) -> Result<Scenario, ApiError> {
    place.require_change()?;
    let brand = place.brand(ctx).await?;
    let read = aside(move || -> Result<_, ApiError> {
        let mut read = bundle::read(&data)?;
        let about = about(&mut read)?;
        // It must be possible to finish everything, too.
        if let Some(email) = &mut read.email {
            emails::not_too_long(&email.text)?;
            let all = std::mem::take(&mut email.attachments).into_iter();
            email.attachments = all.map(attachments::tidy).collect();
            let wrong = attachments::check(&email.attachments, Some(&email.files));
            if let Some(problem) = wrong.into_iter().next() {
                let name = email
                    .attachments
                    .iter()
                    .find(|a| Some(a.id) == problem.attachment);
                let name = name.map_or("", |a| a.name.as_str());
                let text = format!("The attachment “{name}” cannot be used. {}", problem.text);
                return Err(ApiError::bad_request(text));
            }
            attachments::note_codes(&mut email.attachments, &email.files);
            pages::render(&email.html, &email.files, &brand, View::Email)?;
        }
        for page in &read.pages {
            pages::render(&page.html, &page.files, &brand, View::Page)
                .map_err(|e| bundle::about(&page.name, &e))?;
        }
        Ok((read, about))
    });
    let (read, about) = read.await??;
    let (ctx, place) = (ctx.clone(), place.clone());
    copies::to_the_end(async move { keep(&ctx, &place, read, about).await }).await
}

/// Makes a scenario of what was read.
async fn keep(
    ctx: &AppContext,
    place: &Place,
    read: Bundle,
    about: About,
) -> Result<Scenario, ApiError> {
    let mut stored = Stored::default();
    let made = async {
        let mut new = Whole {
            about,
            ..Whole::default()
        };
        if let Some(email) = read.email {
            let files = stored.keep(ctx, place, &email.files).await?;
            let content = EmailContent {
                report: told(&email.report),
                subject: email.subject,
                html: email.html,
                text: email.text,
                attachments: email.attachments,
            };
            new.email = Some((content, files));
        }
        for page in read.pages {
            let files = stored.keep(ctx, place, &page.files).await?;
            let rules: Vec<Rule> = page.rules;
            let content = StageContent {
                report: told(&page.report),
                name: page.name,
                slug: page.slug,
                html: page.html,
                service_id: None,
                service_kind: page.service_kind,
                fields: json!(page.fields),
                rules: json!(rules),
            };
            new.stages.push((page.id, content, files));
        }
        let row = siphon_db::scenarios::insert(&ctx.db.pool, place.company_id(), &new).await?;
        Ok::<_, ApiError>((row, new.stages.len()))
    };
    let (made, count) = match made.await {
        Ok(made) => made,
        Err(problem) => {
            stored.remove(ctx).await;
            return Err(problem);
        }
    };
    let details = json!({"pages": count});
    scenarios::made(ctx, Event::ScenarioImported, place, &made, details).await;
    Ok(made)
}
