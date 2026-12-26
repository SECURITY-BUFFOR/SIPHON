//! What people chose where a page offers answers. What they wrote themselves is not counted.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use siphon_db::progress::{self as db, FormRow, ShownPage};
use siphon_protocol::rules::Handling;
use siphon_protocol::text;
use uuid::Uuid;

use super::Answer;
use crate::campaigns::Campaign;
use crate::companies::Company;
use crate::pages::{Choice, StageField, inspect};
use crate::scenarios::aside;
use crate::{ApiError, AppContext};

/// A question of a page as it was for some time.
struct Asked {
    name: String,
    label: String,
    choices: Vec<Choice>,
}

/// A page as it was for some time.
struct Shown {
    id: Uuid,
    name: String,
    /// `None` when it still is like this.
    until: Option<DateTime<Utc>>,
    asks: Vec<Asked>,
}

/// A form that somebody sent.
struct Form {
    at: DateTime<Utc>,
    answers: Vec<Answer>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Chosen {
    pub text: String,
    pub people: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct Question {
    pub stage: Value,
    pub label: String,
    /// People who sent a form with this question in it.
    pub answers: usize,
    pub choices: Vec<Chosen>,
    /// They sent something that the page did not offer.
    pub other: usize,
    pub empty: usize,
}

/// As it is compared: what a browser does with spaces and line ends differs.
fn plain(value: &str) -> String {
    let words: Vec<&str> = value.split_whitespace().collect();
    words.join(" ")
}

impl Shown {
    /// `options` are those of every input of this page.
    fn of(page: ShownPage, options: &[(String, Vec<Choice>)]) -> Self {
        let fields: Vec<StageField> = serde_json::from_value(page.fields).unwrap_or_default();
        let kept = |name: &str| {
            let field = fields.iter().find(|f| f.name == name)?;
            (field.handling == Handling::Keep).then(|| field.label.clone())
        };
        let asks = options.iter().filter_map(|(name, choices)| {
            Some(Asked {
                label: kept(name)?,
                name: name.clone(),
                choices: choices.clone(),
            })
        });
        Self {
            asks: asks.collect(),
            id: page.id,
            name: page.name,
            until: page.until,
        }
    }

    fn asked(&self, name: &str) -> Option<&Asked> {
        self.asks.iter().find(|a| a.name == name)
    }
}

/// What each input of a page offers. Company placeholders are filled in as people saw them.
fn options(html: &str, company: &Company) -> Vec<(String, Vec<Choice>)> {
    let c = &company.fields;
    let filled = |text: &str| {
        text::fill_plain(text, |name| match name {
            "company.name" => Some(c.name.clone()),
            "company.support_address" => Some(c.support_address.clone()),
            _ => None,
        })
    };
    let inputs = inspect(html).inputs.into_iter();
    let inputs = inputs.filter(|i| !i.options.is_empty()).map(|i| {
        let choice = |c: Choice| Choice {
            value: plain(&filled(&c.value)),
            text: filled(&c.text),
        };
        (i.name, i.options.into_iter().map(choice).collect())
    });
    inputs.collect()
}

/// One question on all versions of its page, the newest first.
fn count(name: &str, versions: &[&Shown], forms: &[Form]) -> Option<Question> {
    let newest = versions.iter().find_map(|p| Some((p, p.asked(name)?)));
    let (page, question) = newest?;
    let mut texts: Vec<&str> = Vec::new();
    let mut people: HashMap<&str, usize> = HashMap::new();
    let (mut answers, mut other, mut empty) = (0, 0, 0);
    // First what is offered now, and then what was only there before, as far as somebody chose it.
    for choice in &question.choices {
        if !texts.contains(&choice.text.as_str()) {
            texts.push(&choice.text);
        }
    }
    let offered = texts.len();
    for form in forms {
        // What they had before them, and then, because an agent can be behind, the others.
        let then = versions
            .iter()
            .rposition(|p| p.until.is_none_or(|u| form.at < u));
        let then = then.unwrap_or(0);
        let (after, before) = versions.split_at(then);
        let near = || before.iter().chain(after.iter().rev());
        let mine = || form.answers.iter().filter(|a| a.name == name);
        if mine().any(|a| a.handling != Handling::Keep) {
            continue;
        }
        let values: Vec<String> = mine()
            .filter_map(|a| a.value.as_deref().map(plain))
            .filter(|v| !v.is_empty())
            .collect();
        if values.is_empty() {
            let was_asked = mine().next().is_some() || before[0].asked(name).is_some();
            answers += usize::from(was_asked);
            empty += usize::from(was_asked);
            continue;
        }
        let text = |value: &String| {
            let mut all = near()
                .filter_map(|p| p.asked(name))
                .flat_map(|a| &a.choices);
            all.find(|c| c.value == *value).map(|c| c.text.as_str())
        };
        let chosen: BTreeSet<Option<&str>> = values.iter().map(text).collect();
        answers += 1;
        other += usize::from(chosen.contains(&None));
        for text in chosen.into_iter().flatten() {
            *people.entry(text).or_default() += 1;
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
    }
    texts[offered..].sort_unstable();
    if page.until.is_some() && answers == 0 {
        return None;
    }
    let choices = texts.into_iter().map(|text| Chosen {
        text: text.into(),
        people: people.get(text).copied().unwrap_or_default(),
    });
    Some(Question {
        stage: json!({"id": page.id, "name": versions[0].name}),
        label: question.label.clone(),
        answers,
        choices: choices.collect(),
        other,
        empty,
    })
}

/// Every question of these pages, in the order of the pages. The newest are the first.
fn questions(pages: &[Shown], mut forms: HashMap<Uuid, Vec<Form>>) -> Vec<Question> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for id in pages.iter().map(|p| p.id).filter(|id| seen.insert(*id)) {
        let versions: Vec<&Shown> = pages.iter().filter(|p| p.id == id).collect();
        let forms = forms.remove(&id).unwrap_or_default();
        let names = versions
            .iter()
            .flat_map(|p| &p.asks)
            .map(|a| a.name.as_str());
        let mut once = HashSet::new();
        let names = names.filter(|name| once.insert(*name));
        found.extend(names.filter_map(|name| count(name, &versions, &forms)));
    }
    found
}

pub async fn choices(ctx: &AppContext, company: &Company, c: &Campaign) -> Result<Value, ApiError> {
    Ok(json!(read(ctx, company, c).await?))
}

/// Every question with something to choose from.
pub(crate) async fn read(
    ctx: &AppContext,
    company: &Company,
    c: &Campaign,
) -> Result<Vec<Question>, ApiError> {
    let pool = &ctx.db.pool;
    let (rows, htmls) = tokio::try_join!(db::shown_pages(pool, c.id), db::htmls(pool, c.id))?;
    let company = company.clone();
    let pages = aside(move || {
        let read = htmls
            .into_iter()
            .map(|(key, html)| (key, options(&html, &company)));
        let read: HashMap<String, _> = read.collect();
        let none = Vec::new();
        let page = |p: ShownPage| {
            let options = read.get(&p.html).unwrap_or(&none);
            Shown::of(p, options)
        };
        rows.into_iter().map(page).collect::<Vec<Shown>>()
    });
    let pages = pages.await?;
    let asking = pages.iter().filter(|p| !p.asks.is_empty());
    let asking: Vec<Uuid> = asking
        .map(|p| p.id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let rows = db::last_forms(pool, c.id, &asking).await?;
    let cipher = ctx.cipher.clone();
    let found = aside(move || {
        let mut forms: HashMap<Uuid, Vec<Form>> = HashMap::new();
        for FormRow { stage, at, answers } in rows {
            match cipher.dec_json::<Vec<Answer>>(&answers) {
                Ok(answers) => forms.entry(stage).or_default().push(Form { at, answers }),
                Err(e) => tracing::error!("a form of page {stage} is damaged: {e}"),
            }
        }
        questions(&pages, forms)
    });
    found.await
}
