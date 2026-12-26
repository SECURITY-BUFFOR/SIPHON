//! A walk through the pages of a scenario, one step at a time, as somebody would see them.
//! Nothing that is typed on the way is kept.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use siphon_protocol::masked::Masked;
use siphon_protocol::rules::{self, Handling, Next, Step};
use siphon_protocol::text;
use uuid::Uuid;

use crate::input::Input;
use crate::page_files::{self, Owner};
use crate::pages::{self, Brand, Files, View};
use crate::scenarios::{self, Place, Scenario, aside};
use crate::{ApiError, AppContext};

/// Whose name is on the pages as long as nobody real is there.
const SAMPLE: [(&str, &str); 6] = [
    ("first_name", "Anna"),
    ("last_name", "Kowalska"),
    ("full_name", "Anna Kowalska"),
    ("email", "anna.kowalska@example.com"),
    ("department", "Finance"),
    ("position", "Accountant"),
];

pub fn sample() -> BTreeMap<String, String> {
    let values = SAMPLE.iter();
    values
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

fn is_whole(password: &str) -> bool {
    !password.trim().is_empty() && Masked::read(password).is_none()
}

/// `{at, answers: [[name, value]]}`: the page that follows when the form of the page `at` is sent
/// with these answers, and what would be stored of them. Without `answers` it is the page `at`
/// itself, and without both the first one.
pub async fn step(
    ctx: &AppContext,
    place: &Place,
    s: &Scenario,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    let mut input = Input::new(body);
    let at: Option<Option<Uuid>> = input.json("at", "This must be the id of a page.");
    let answers = "This must be a list of [name, value].";
    let answers: Option<Vec<(String, String)>> = input.json("answers", answers);
    input.finish()?;

    let stages = scenarios::stages(ctx, s.id).await?;
    let Some(first) = stages.first() else {
        return Err(ApiError::bad_request("This scenario has no page yet."));
    };
    let at = at.flatten();
    let page = match at {
        Some(at) => stages.iter().find(|s| s.id == at),
        None => Some(first),
    };
    let page = page.ok_or_else(|| ApiError::field("at", "This page is gone. Start again."))?;
    let mut stored = Vec::new();
    let mut next = Next::Stage(page.id);
    if let (Some(_), Some(mut answers)) = (at, answers) {
        let fields = scenarios::fields(&page.fields);
        answers.retain(|(name, _)| fields.iter().any(|f| f.name == *name));
        for (name, value) in rules::kept(&fields, &answers, true) {
            let field = page.fields.iter().find(|f| f.name == name);
            let label = field.map_or(&name, |f| &f.label);
            // Then the script of the page did not shorten it.
            let whole = field.is_some_and(|f| f.handling == Handling::MaskedPassword)
                && answers
                    .iter()
                    .any(|(n, typed)| *n == name && is_whole(typed));
            stored.push(json!({"label": label, "value": value, "whole": whole}));
        }
        let steps = stages.iter().map(|s| Step {
            id: s.id,
            rules: &s.rules,
        });
        let steps: Vec<Step<'_>> = steps.collect();
        let redirect = s.about.redirect_url.as_deref();
        next = rules::next(&steps, redirect, page.id, &answers).unwrap_or(next);
    }
    let (id, message) = match next {
        Next::Stage(id) => (id, None),
        Next::AskAgain(message) => (page.id, Some(message.to_string())),
        Next::Redirect(url) => {
            return Ok(json!({"stage": null, "html": null, "stored": stored, "redirect": url}));
        }
    };
    let html = match stages.iter().find(|s| s.id == id) {
        Some(stage) => stage.html.clone(),
        None => return Err(ApiError::not_found()),
    };
    let files = page_files::read_all(ctx, Owner::Stage(id)).await?;
    let brand = place.brand(ctx).await?;
    let html = for_sample(html, files, brand, message).await?;
    Ok(json!({"stage": id, "html": html, "stored": stored, "redirect": null}))
}

/// A page as the made-up person sees it, again with `message` when it asked again.
pub(crate) async fn for_sample(
    html: String,
    files: Files,
    brand: Brand,
    message: Option<String>,
) -> Result<String, ApiError> {
    aside(move || {
        let view = match message {
            Some(_) => View::Again,
            None => View::Page,
        };
        let page = pages::render(&html, &files, &brand, view)?;
        let person = sample();
        let page = text::fill(&page, |name| match name {
            text::MESSAGE => message.clone(),
            _ => person.get(name).cloned(),
        });
        pages::without_refresh(&page)
    })
    .await?
}
