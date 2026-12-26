//! The pages of a scenario in one piece, as agents get them. What an agent is told is put
//! together at every change, so a page is made only once, as long as an agent has it. Pages are
//! made in the background: nobody who tells an agent something waits for one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use siphon_protocol::rules::Then;
use siphon_protocol::state::Blob;
use tokio::time::Instant;
use uuid::Uuid;

use crate::companies::Company;
use crate::page_files::{self, Owner};
use crate::pages::{self, Brand, View};
use crate::scenarios::{self, Stage, aside};
use crate::{ApiError, AppContext};

/// Agents take new pages in this time. Then they are held only by those who did.
const HANDED_OVER: Duration = Duration::from_secs(60);
/// After this time it is tried again, because the reason may be gone.
const TRIED_AGAIN: Duration = Duration::from_secs(60);

/// Everything that a finished page depends on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    stage: Uuid,
    version: i32,
    again: bool,
    files: Vec<Uuid>,
    /// Name, support address and colour of the company.
    company: [String; 3],
    logo: Option<Uuid>,
}

/// With the name an agent asks for it.
pub type Content = (Blob, Arc<[u8]>);
/// Gone when no agent has it any more.
type Held = (Blob, Weak<[u8]>);

#[derive(Debug)]
struct Failure {
    /// The pages that were to be made.
    keys: Vec<Key>,
    at: Instant,
    reason: String,
}

#[derive(Debug, Default)]
struct Known {
    pages: HashMap<Key, Held>,
    /// The scenarios in work, and since when.
    making: HashMap<Uuid, Instant>,
    failures: HashMap<Uuid, Failure>,
}

/// The pages that somebody still holds, and the scenarios that are in work or cannot be shown.
#[derive(Debug, Default)]
pub struct FinishedPages(Mutex<Known>);

impl FinishedPages {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, key: &Key) -> Option<Content> {
        let known = self.known();
        let (blob, data) = known.pages.get(key)?;
        Some((*blob, data.upgrade()?))
    }

    /// Returns what is kept: of equal pages only one, because an agent gets them once, too.
    fn keep(&self, key: Key, (blob, data): Content) -> Content {
        let pages = &mut self.known().pages;
        pages.retain(|_, (_, data)| data.strong_count() > 0);
        let equal = pages.values().find(|(b, _)| b.sha256 == blob.sha256);
        let data = equal.and_then(|(_, data)| data.upgrade()).unwrap_or(data);
        pages.insert(key, (blob, Arc::downgrade(&data)));
        (blob, data)
    }

    /// Why a scenario cannot be shown, as far as an agent was to show it.
    pub fn problem(&self, scenario: Uuid) -> Option<String> {
        let known = self.known();
        known.failures.get(&scenario).map(|f| f.reason.clone())
    }
}

pub struct FinishedStage {
    pub stage: Stage,
    pub page: Content,
    /// With a place for a message, when a rule asks again.
    pub again: Option<Content>,
}

pub struct Finished {
    pub redirect: Option<String>,
    pub stages: Vec<FinishedStage>,
}

/// What an agent can be told about the pages of a scenario at the moment.
pub enum Pages {
    /// `None` when the scenario is gone or has no page.
    Ready(Option<Finished>),
    /// They are in work since then. Afterwards [`crate::agents::hub::Hub::changed`] is called.
    Making(Instant),
    /// [`FinishedPages::problem`] knows why.
    Failed,
}

/// A page and how it is to be made: once, or also with a place for a message.
struct Planned {
    stage: Stage,
    views: Vec<(View, Key)>,
}

struct Plan {
    redirect: Option<String>,
    company: Company,
    stages: Vec<Planned>,
}

impl Plan {
    async fn of(ctx: &AppContext, id: Uuid) -> Result<Option<Self>, ApiError> {
        let pool = &ctx.db.pool;
        let Some(scenario) = siphon_db::scenarios::get(pool, id).await? else {
            return Ok(None);
        };
        // Agents serve nothing of the library.
        let Some(company) = scenario.company_id else {
            return Ok(None);
        };
        let Some(company) = siphon_db::companies::get(pool, company).await? else {
            return Ok(None);
        };
        let company = Company::try_from(company)?;
        let stages = scenarios::stages(ctx, id).await?;
        let ids: Vec<Uuid> = stages.iter().map(|s| s.id).collect();
        let files = siphon_db::page_files::of_stages(pool, &ids).await?;
        let plan = |stage: Stage| {
            let of_stage = files.iter().filter(|(of, _)| *of == stage.id);
            let key = Key {
                stage: stage.id,
                version: stage.version,
                again: false,
                files: of_stage.map(|(_, file)| *file).collect(),
                company: [
                    company.fields.name.clone(),
                    company.fields.support_address.clone(),
                    company.fields.colour.clone(),
                ],
                logo: company.logo_file_id,
            };
            let asks = |then: &Then| matches!(then, Then::AskAgain { .. });
            let mut views = vec![(View::Page, key.clone())];
            if stage.rules.iter().any(|r| asks(&r.then)) {
                views.push((View::Again, Key { again: true, ..key }));
            }
            Planned { stage, views }
        };
        let stages: Vec<Planned> = stages.into_iter().map(plan).collect();
        Ok((!stages.is_empty()).then_some(Self {
            redirect: scenario.about.redirect_url,
            company,
            stages,
        }))
    }

    fn keys(&self) -> Vec<Key> {
        let views = self.stages.iter().flat_map(|s| &s.views);
        views.map(|(_, key)| key.clone()).collect()
    }

    /// The scenario, if every page of it is there.
    fn ready(&self, pages: &FinishedPages) -> Option<Finished> {
        let stages = self.stages.iter().map(|planned| {
            let mut contents = planned.views.iter().map(|(_, key)| pages.get(key));
            Some(FinishedStage {
                stage: planned.stage.clone(),
                page: contents.next()??,
                again: match contents.next() {
                    Some(again) => Some(again?),
                    None => None,
                },
            })
        });
        Some(Finished {
            redirect: self.redirect.clone(),
            stages: stages.collect::<Option<_>>()?,
        })
    }

    /// Makes what is missing. Whatever the result holds stays there.
    async fn make(&self, ctx: &AppContext) -> Result<Vec<Content>, ApiError> {
        let cache = &ctx.agents.pages;
        let mut brand: Option<Brand> = None;
        let mut contents = Vec::new();
        for planned in &self.stages {
            for (view, key) in &planned.views {
                if let Some(content) = cache.get(key) {
                    contents.push(content);
                    continue;
                }
                let brand = match &brand {
                    Some(brand) => brand.clone(),
                    None => brand
                        .insert(scenarios::brand(ctx, &self.company).await?)
                        .clone(),
                };
                let html = planned.stage.html.clone();
                let files = page_files::read_all(ctx, Owner::Stage(planned.stage.id)).await?;
                let view = *view;
                let content = aside(move || -> Result<Content, ApiError> {
                    let page = pages::render(&html, &files, &brand, view)?.into_bytes();
                    Ok((Blob::of(&page), page.into()))
                })
                .await??;
                contents.push(cache.keep(key.clone(), content));
            }
        }
        Ok(contents)
    }
}

/// The pages of a scenario, if they are ready. If not, this begins to make them.
pub async fn pages(ctx: &AppContext, id: Uuid) -> Result<Pages, ApiError> {
    let Some(plan) = Plan::of(ctx, id).await? else {
        return Ok(Pages::Ready(None));
    };
    if let Some(finished) = plan.ready(&ctx.agents.pages) {
        return Ok(Pages::Ready(Some(finished)));
    }
    let mut known = ctx.agents.pages.known();
    let failure = known.failures.get(&id);
    if failure.is_some_and(|f| f.at.elapsed() < TRIED_AGAIN && f.keys == plan.keys()) {
        return Ok(Pages::Failed);
    }
    if let Some(since) = known.making.get(&id) {
        return Ok(Pages::Making(*since));
    }
    let since = Instant::now();
    known.making.insert(id, since);
    drop(known);
    tokio::spawn(work(ctx.clone(), id, plan));
    Ok(Pages::Making(since))
}

/// Notes that a scenario is not in work any more, however that ended.
struct InWork(AppContext, Uuid);

impl Drop for InWork {
    fn drop(&mut self) {
        self.0.agents.pages.known().making.remove(&self.1);
        self.0.agents.changed();
    }
}

async fn work(ctx: AppContext, id: Uuid, plan: Plan) {
    let in_work = InWork(ctx.clone(), id);
    let made = plan.make(&ctx).await;
    {
        let failures = &mut ctx.agents.pages.known().failures;
        match &made {
            Ok(_) => drop(failures.remove(&id)),
            Err(e) => {
                let reason = e.message();
                tracing::error!("scenario {id} cannot be shown: {reason}");
                let failure = Failure {
                    keys: plan.keys(),
                    at: Instant::now(),
                    reason,
                };
                failures.insert(id, failure);
            }
        }
    }
    drop((in_work, plan, ctx));
    if let Ok(held) = made {
        tokio::time::sleep(HANDED_OVER).await;
        drop(held);
    }
}
