//! How the scenarios of campaigns go, for a drawing of them in a report and the places of its
//! pictures. A rule that asks for a certain user name does not say for which one.

use siphon_protocol::rules::{self, Step, Then};
use siphon_protocol::text;
use uuid::Uuid;

use super::language::Language;
use super::markdown;
use super::numbers::{Asked, Page, Scenario, Way};
use crate::campaigns::Campaign;
use crate::companies::Company;
use crate::scenarios::{self, Stage, aside};
use crate::{ApiError, AppContext, flow, web_addresses};

/// What stands for a placeholder that is different for each person: "[first name]".
fn stands_for(name: &str, language: Language) -> Option<String> {
    let name = match (name, language) {
        ("first_name", Language::Polish) => "imię",
        ("last_name", Language::Polish) => "nazwisko",
        ("full_name", Language::Polish) => "imię i nazwisko",
        ("email", Language::Polish) => "adres e-mail",
        ("department", Language::Polish) => "dział",
        ("position", Language::Polish) => "stanowisko",
        (name, _) if text::PERSON.contains(&name) => name,
        (name, _) => name.strip_prefix(text::EXTRA)?,
    };
    Some(format!("[{}]", name.replace('_', " ")))
}

/// The subject of an email, or the name of a file, for nobody in particular.
pub fn filled(typed: &str, company: &Company, language: Language) -> String {
    text::fill_plain(typed, |name| match name {
        "company.name" => Some(company.fields.name.clone()),
        "company.support_address" => Some(company.fields.support_address.clone()),
        name => stands_for(name, language),
    })
}

/// The pages that people can get to. Every number of a page is its place among these.
fn pages(stages: &[Stage], redirect: Option<&str>, language: Language) -> Vec<Page> {
    let steps = stages.iter().map(|s| Step {
        id: s.id,
        rules: &s.rules,
    });
    let steps: Vec<Step<'_>> = steps.collect();
    let ways = rules::ways(&steps, &scenarios::forms(stages), redirect);
    let there = stages.iter().zip(&ways).filter(|(_, way)| way.reached);
    let there: Vec<_> = there.collect();
    let number = |id: Uuid| Some(there.iter().position(|(s, _)| s.id == id)? + 1);
    let end = there.len() + 1;
    let last = stages.last().map(|s| s.id);
    let page = |(stage, way): &(&Stage, &rules::Way)| {
        let is_last = Some(stage.id) == last;
        let to = |then: &Then| match then {
            Then::GoTo { stage } => number(*stage),
            Then::AskAgain { .. } => Some(0),
            Then::Finish if redirect.is_some() || is_last => Some(end),
            Then::Finish => last.and_then(number),
        };
        // A rule whose page is gone counts for nobody.
        let ways = stage.rules.iter().filter_map(|rule| {
            Some(Way {
                rule: markdown::plain(&flow::rule_of(rule, &stage.fields, language)),
                to: to(&rule.then)?,
            })
        });
        let asked = stage.fields.iter().map(|f| Asked {
            label: markdown::plain(&f.label),
            kept: flow::kept(f.handling, language).into(),
        });
        Page {
            name: markdown::plain(&stage.name),
            asks: flow::asks(&stage.fields, language),
            fields: asked.collect(),
            ways: ways.collect(),
            goes_on: way.leads_on || (is_last && redirect.is_none()),
        }
    };
    there.iter().map(page).collect()
}

fn end(redirect: Option<&str>, language: Language) -> String {
    match (redirect, language) {
        (Some(url), Language::English) => format!("People go to {}", markdown::plain(url)),
        (Some(url), Language::Polish) => format!("Przejście na {}", markdown::plain(url)),
        (None, Language::English) => "People stay on the last page".into(),
        (None, Language::Polish) => "Ostatnia strona pozostaje otwarta".into(),
    }
}

/// Those that went alike become one, with the names of all of their campaigns.
fn together(all: Vec<Scenario>) -> Vec<Scenario> {
    let mut found: Vec<Scenario> = Vec::new();
    let mut names: Vec<Vec<String>> = Vec::new();
    for mut one in all {
        let name = std::mem::take(&mut one.name);
        match found.iter().position(|other| *other == one) {
            Some(place) => names[place].push(name),
            None => {
                found.push(one);
                names.push(vec![name]);
            }
        }
    }
    for (one, names) in found.iter_mut().zip(names) {
        one.name = names.join(", ");
    }
    found
}

/// Reads these campaigns of a company as they are now.
pub async fn read(
    ctx: &AppContext,
    company: &Company,
    campaigns: &[Campaign],
    language: Language,
) -> Result<Vec<Scenario>, ApiError> {
    let pool = &ctx.db.pool;
    let mut all = Vec::new();
    for c in campaigns {
        let sender = match c.settings.sender_id {
            Some(id) => siphon_db::senders::get(pool, id).await?,
            None => None,
        };
        let sender = sender.map(|row| {
            let (name, address) = (row.fields.from_name, row.fields.from_address);
            match name.trim() {
                "" => address,
                name => format!("{name} <{address}>"),
            }
        });
        // As it was in the emails, also when somebody has changed it since.
        let address = match (&c.link_origin, c.settings.web_address_id) {
            (Some(origin), _) => Some(origin.clone()),
            (None, Some(id)) => match siphon_db::web_addresses::by_id(pool, id).await? {
                Some(row) => Some(web_addresses::open_row(ctx, row)?.origin()),
                None => None,
            },
            (None, None) => None,
        };
        let email = siphon_db::emails::of(pool, c.scenario_id).await?;
        let (subject, files) = email.map_or_else(Default::default, |e| {
            let files = e.content.attachments.into_iter().map(|a| a.name);
            (e.content.subject, files.collect::<Vec<_>>().join(", "))
        });
        let scenario = siphon_db::scenarios::get(pool, c.scenario_id).await?;
        let redirect = scenario.and_then(|s| s.about.redirect_url);
        let stages = scenarios::stages(ctx, c.scenario_id).await?;
        let to = redirect.clone();
        let pages = aside(move || pages(&stages, to.as_deref(), language)).await?;
        all.push(Scenario {
            name: markdown::plain(&c.settings.name),
            sender: markdown::plain(&sender.unwrap_or_default()),
            subject: markdown::plain(&filled(&subject, company, language)),
            attachments: markdown::plain(&filled(&files, company, language)),
            address: address.unwrap_or_default(),
            pages,
            end: end(redirect.as_deref(), language),
        });
    }
    Ok(together(all))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scenario(name: &str, subject: &str) -> Scenario {
        Scenario {
            name: name.into(),
            sender: String::new(),
            subject: subject.into(),
            attachments: String::new(),
            address: String::new(),
            pages: Vec::new(),
            end: String::new(),
        }
    }

    #[test]
    fn campaigns_that_went_alike_are_shown_once() {
        let all = [("May", "Survey"), ("June", "Parking"), ("July", "Survey")];
        let all = together(all.map(|(name, subject)| scenario(name, subject)).into());
        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["May, July", "June"]);
        assert_eq!(all[0].subject, "Survey");
    }
}
