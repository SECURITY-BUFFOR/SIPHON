//! What one agent shall do right now, put together from the engagements with addresses on it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use siphon_db::agents::{self as db, Serves};
use siphon_protocol::message::{
    PROTOCOL_ANSWERS, PROTOCOL_BEFORE, PROTOCOL_CAMPAIGNS, PROTOCOL_MASKED, PROTOCOL_PEOPLE,
    PROTOCOL_VISITORS,
};
use siphon_protocol::rules::{Field, Handling, Known, Rule};
use siphon_protocol::seal::PublicKey;
use siphon_protocol::state::{
    Blob, Campaign, Digest, Neutral, Person, SignedState, Site, Stage, Tls, Version, WantedState,
};
use siphon_protocol::text;
use uuid::Uuid;

use super::server_key;
use crate::campaigns::{Campaign as CampaignRow, participants};
use crate::engagements::{self, Engagement};
use crate::finished::{Content, Finished, FinishedStage, Pages};
use crate::pages::StageField;
use crate::visitors::{self, List};
use crate::web_addresses::{self, CertificateKind, WebAddress};
use crate::{ApiError, AppContext, finished, neutral, preview, scenarios, testpage};

pub struct Wanted {
    /// How the agent talks.
    protocol: u16,
    pub state: WantedState,
    /// Everything the state names by its hash.
    pub blobs: BTreeMap<Digest, Arc<[u8]>>,
    /// The engagements that are going, also those whose pages are still being made, each with its
    /// rule about visitors.
    going: BTreeMap<Uuid, String>,
    /// The campaigns that are served to everybody in them.
    everybody: Vec<Uuid>,
    /// Whether it is worth to wait for pages.
    waits: bool,
}

impl Wanted {
    fn add(&mut self, data: Vec<u8>) -> Blob {
        let blob = Blob::of(&data);
        self.blobs.insert(blob.sha256, data.into());
        blob
    }

    fn keep(&mut self, (blob, data): Content) -> Blob {
        self.blobs.insert(blob.sha256, data);
        blob
    }

    /// An agent that cannot leave passwords out would understand nothing of the state, or collect
    /// them. It only says that there was one.
    fn fields(&self, fields: &[StageField]) -> Vec<Field> {
        let mut fields = scenarios::fields(fields);
        for field in &mut fields {
            if field.handling == Handling::MaskedPassword && self.protocol < PROTOCOL_MASKED {
                field.handling = Handling::RecordOnly;
            }
        }
        fields
    }

    /// Whether the agent can lead people through these pages.
    fn can_lead(&self, pages: &[FinishedStage]) -> bool {
        self.protocol >= PROTOCOL_PEOPLE || about_people(pages).next().is_none()
    }

    /// The pages of a scenario. An older agent could not read the state with a rule that it does not
    /// know, and would miss a stop.
    fn stages(&mut self, pages: Vec<FinishedStage>) -> Vec<Stage> {
        let knows = self.protocol >= PROTOCOL_PEOPLE;
        let stage = |s: FinishedStage| Stage {
            id: s.stage.id,
            slug: s.stage.slug,
            page: self.keep(s.page),
            again: s.again.map(|again| self.keep(again)),
            fields: self.fields(&s.stage.fields),
            rules: {
                let rules = s.stage.rules.into_iter();
                rules.filter(|r| knows || r.person().is_none()).collect()
            },
        };
        pages.into_iter().map(stage).collect()
    }

    fn serves(&self, engagement: Uuid) -> Option<Serves> {
        let rule = self.going.get(&engagement)?.clone();
        Some(Serves { engagement, rule })
    }
}

/// What the rules of these pages ask about people.
fn about_people(pages: &[FinishedStage]) -> impl Iterator<Item = Known> {
    let rules = pages.iter().flat_map(|s| &s.stage.rules);
    rules.filter_map(Rule::person)
}

/// One damaged address must never keep an agent from hearing the rest, such as a stop.
fn whole<T>(address: Uuid, part: Result<T, ApiError>) -> Option<T> {
    part.inspect_err(|e| {
        tracing::error!(
            "web address {address} is damaged, so nothing is served there: {}",
            e.message()
        );
    })
    .ok()
}

/// The state without a version, for an agent that talks as `protocol` says.
async fn build(
    ctx: &AppContext,
    agent: Uuid,
    protocol: u16,
    now: DateTime<Utc>,
) -> Result<Wanted, ApiError> {
    let pool = &ctx.db.pool;
    let nothing = Version {
        epoch: 0,
        counter: 0,
    };
    let mut wanted = Wanted {
        protocol,
        state: WantedState::empty(agent, nothing),
        blobs: BTreeMap::new(),
        going: BTreeMap::new(),
        everybody: Vec::new(),
        waits: false,
    };
    if protocol < PROTOCOL_BEFORE {
        return Ok(wanted);
    }
    let rows = siphon_db::web_addresses::of_agent(pool, agent).await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let engagements: Vec<Uuid> = rows.iter().map(|r| r.engagement_id).collect();
    let engagements = engagements::by_id(ctx, &engagements).await?;
    let mut certificates: HashMap<Uuid, _> = siphon_db::certificates::of(pool, &ids)
        .await?
        .into_iter()
        .map(|c| (c.web_address_id, c))
        .collect();
    // Older ones would take the pages for those of a test, and never delete them.
    let mut campaigns = match protocol {
        PROTOCOL_CAMPAIGNS.. => siphon_db::campaigns::at_addresses(pool, &ids).await?,
        _ => Vec::new(),
    };
    for row in rows {
        let Some(e) = engagements.get(&row.engagement_id) else {
            continue;
        };
        let id = row.id;
        let Some(address) = whole(id, web_addresses::open_row(ctx, row)) else {
            continue;
        };
        let certificate = certificates.remove(&address.id);
        let tls = match address.certificate {
            CertificateKind::None => None,
            CertificateKind::Local => Some(Tls::Issued {
                chain: certificate.and_then(|c| c.chain),
            }),
            CertificateKind::Own => {
                let uploaded = certificate.and_then(|c| Some((c.chain?, c.private_key?)));
                let Some((chain, key)) = uploaded else {
                    // There is nothing to answer with yet.
                    continue;
                };
                let Some(key) = whole(id, ctx.cipher.dec_str(&key).map_err(ApiError::from)) else {
                    continue;
                };
                Some(Tls::Own { chain, key })
            }
        };
        let Some(place) = add_address(ctx, &mut wanted, e, &address, tls, protocol, now).await?
        else {
            continue;
        };
        let here = campaigns.extract_if(.., |c| c.settings.web_address_id == Some(address.id));
        for c in here {
            // One damaged campaign must never keep an agent from hearing the rest, such as a stop.
            if let Err(problem) = add_campaign(ctx, &mut wanted, &place, &c).await {
                let reason = problem.message();
                tracing::error!("campaign {} is left out: {reason}", c.id);
            }
        }
    }
    Ok(wanted)
}

/// What all campaigns at a web address have in common.
struct Place {
    site: Uuid,
    engagement: Uuid,
    public_key: PublicKey,
    /// Whether anything may be served now.
    open: bool,
    https: bool,
    from: DateTime<Utc>,
    until: DateTime<Utc>,
    visitors: Option<Blob>,
}

/// What is behind the test link of an address.
struct Shown {
    stages: Vec<Stage>,
    redirect: Option<String>,
    /// Not while its pages are being made.
    ready: bool,
}

/// A scenario that somebody needs, and whether that can be said yet: not while its pages are
/// being made.
async fn scenario_of(
    ctx: &AppContext,
    wanted: &mut Wanted,
    who: impl Fn() -> String,
    id: Uuid,
) -> (Option<Finished>, bool) {
    match finished::pages(ctx, id).await {
        Ok(Pages::Ready(scenario)) => (scenario, true),
        Ok(Pages::Making(since)) => {
            wanted.waits |= since.elapsed() < ctx.agents.timing().pages;
            (None, false)
        }
        Ok(Pages::Failed) => (None, true),
        Err(e) => {
            // One scenario must never keep an agent from hearing the rest, such as a stop.
            let (who, reason) = (who(), e.message());
            tracing::error!("{who} goes on without scenario {id}: {reason}");
            (None, true)
        }
    }
}

/// What everybody gets at an address who has no valid link.
async fn for_strangers(
    ctx: &AppContext,
    wanted: &mut Wanted,
    address: &WebAddress,
) -> Option<Neutral> {
    match &address.neutral {
        neutral::Neutral::NotFound(own) => {
            let page = wanted.add(own.clone()?.into_bytes());
            Some(Neutral::Page { page })
        }
        neutral::Neutral::Redirect(url) => Some(Neutral::Redirect { url: url.clone() }),
        // An older agent could not read the state, and would miss a stop.
        neutral::Neutral::Answer(_) if wanted.protocol < PROTOCOL_ANSWERS => None,
        neutral::Neutral::Answer(answer) => {
            let headers = answer.headers.iter().cloned();
            Some(Neutral::Answer {
                status: answer.status,
                headers: headers.map(|h| (h.name, h.value)).collect(),
                body: wanted.add(answer.content.clone().into_bytes()),
            })
        }
        neutral::Neutral::Page(scenario) => {
            let (scenario, _) = scenario_of(ctx, wanted, || address.origin(), (*scenario)?).await;
            let first = scenario?.stages.into_iter().next()?;
            // Somebody may have added one later.
            if !first.stage.fields.is_empty() {
                return None;
            }
            let page = wanted.keep(first.page);
            Some(Neutral::Page { page })
        }
    }
}

async fn test_pages(ctx: &AppContext, wanted: &mut Wanted, address: &WebAddress) -> Shown {
    let (scenario, ready) = match address.test_scenario {
        Some(id) => scenario_of(ctx, wanted, || address.origin(), id).await,
        None => (None, true),
    };
    if let Some(scenario) = scenario {
        let ready = ready && wanted.can_lead(&scenario.stages);
        return Shown {
            stages: wanted.stages(scenario.stages),
            redirect: scenario.redirect,
            ready,
        };
    }
    let stages = testpage::STAGES.iter().map(|s| Stage {
        id: s.id,
        slug: s.slug.into(),
        page: wanted.add(s.page.as_bytes().to_vec()),
        again: None,
        fields: s.fields.iter().map(|f| only_recorded(f)).collect(),
        rules: Vec::new(),
    });
    Shown {
        stages: stages.collect(),
        redirect: None,
        ready,
    }
}

fn only_recorded(name: &str) -> Field {
    Field {
        name: name.into(),
        handling: Handling::RecordOnly,
    }
}

/// The address with its own test link. `None` when nothing can be there.
async fn add_address(
    ctx: &AppContext,
    wanted: &mut Wanted,
    e: &Engagement,
    address: &WebAddress,
    tls: Option<Tls>,
    protocol: u16,
    now: DateTime<Utc>,
) -> Result<Option<Place>, ApiError> {
    let window = e.scope.window();
    // Also when it was stopped before.
    if window.is_some_and(|(_, until)| now >= until) {
        return Ok(None);
    }
    let key = PublicKey::from_bytes(&e.public_key).map_err(ApiError::internal);
    let Some(public_key) = whole(address.id, key) else {
        return Ok(None);
    };
    let going = engagements::state(e, now).is_served();
    if going {
        wanted.going.insert(e.id, e.visitors.text());
    }
    let (from, until) = window.unwrap_or_default();
    let shown = test_pages(ctx, wanted, address).await;
    let neutral = if going {
        for_strangers(ctx, wanted, address).await
    } else {
        None
    };
    let people = [Person {
        id: address.id,
        token: address.test_token.hash(),
        test: true,
        values: preview::sample(),
    }];
    let people = wanted.add(serde_json::to_vec(&people)?);
    // An agent that does not know the rule would let everybody in.
    let mut can_check = e.visitors.is_everybody() || protocol >= PROTOCOL_VISITORS;
    let visitors = match visitors::list(ctx, &e.visitors).await? {
        List::Everybody => None,
        List::Only((blob, list)) => {
            wanted.blobs.insert(blob.sha256, list);
            Some(blob)
        }
        List::Reading(since) => {
            wanted.waits |= since.elapsed() < ctx.agents.timing().pages;
            can_check = false;
            None
        }
    };
    wanted.state.sites.push(Site {
        id: address.id,
        host: address.host.clone(),
        port: address.port,
        tls,
        neutral,
    });
    wanted.state.campaigns.push(Campaign {
        id: address.id,
        engagement: e.id,
        site: address.id,
        public_key: public_key.clone(),
        serve: going && can_check && shown.ready,
        from,
        until,
        stages: shown.stages,
        redirect: shown.redirect,
        close_links: false,
        people,
        visitors,
    });
    Ok(Some(Place {
        site: address.id,
        engagement: e.id,
        public_key,
        open: going && can_check,
        https: address.https,
        from,
        until,
        visitors,
    }))
}

/// What these pages show of people, and what their rules must know.
fn needed_of_people(pages: &[FinishedStage]) -> BTreeSet<String> {
    let names = pages.iter().flat_map(|s| text::placeholders(&s.stage.html));
    let names = names.map(|(_, name)| name);
    let of_people = names.filter(|name| text::PERSON.contains(name));
    let of_rules = about_people(pages).map(Known::name);
    let mut all: BTreeSet<String> = of_people.map(String::from).collect();
    all.extend(of_rules.map(String::from));
    all
}

/// A campaign without its pages, or without its people, is not served. It never shows anything
/// else instead.
async fn add_campaign(
    ctx: &AppContext,
    wanted: &mut Wanted,
    place: &Place,
    c: &CampaignRow,
) -> Result<(), ApiError> {
    let who = || format!("campaign {}", c.id);
    let (scenario, _) = scenario_of(ctx, wanted, who, c.scenario_id).await;
    let (pages, redirect) = scenario.map_or_else(Default::default, |s| (s.stages, s.redirect));
    let people = if pages.is_empty() {
        None
    } else {
        match participants::list(ctx, c, needed_of_people(&pages))? {
            participants::List::Ready(people) => Some(people),
            participants::List::Making(since) => {
                wanted.waits |= since.elapsed() < ctx.agents.timing().pages;
                None
            }
            participants::List::Failed => None,
        }
    };
    // Saving such a page is refused, but it must not depend on that alone.
    let openly = c.started_at.is_some()
        && !place.https
        && pages.iter().any(|p| scenarios::asks(&p.stage.fields));
    let serve = place.open && people.is_some() && !openly && wanted.can_lead(&pages);
    let people = match people {
        Some(people) => people,
        None => participants::only_tester(ctx, c)?,
    };
    let campaign = Campaign {
        id: c.id,
        engagement: place.engagement,
        site: place.site,
        public_key: place.public_key.clone(),
        serve,
        from: place.from,
        until: place.until,
        stages: wanted.stages(pages),
        redirect,
        close_links: c.settings.close_links,
        people: wanted.keep(people),
        visitors: place.visitors,
    };
    if serve && c.started_at.is_some() {
        wanted.everybody.push(c.id);
    }
    wanted.state.campaigns.push(campaign);
    Ok(())
}

/// One at a time: each call holds a database connection while it needs another.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const ATTEMPTS: usize = 5;

/// The signed state for an agent. Its version is higher than the last one only when something
/// changed. What the agent may serve is noted before anybody can send the state.
///
/// `None` when pages for it are being made: then there is a change soon. But nothing waits that has
/// to stop, or that other people may open now.
pub async fn next(
    ctx: &AppContext,
    agent: Uuid,
    protocol: u16,
) -> Result<Option<(SignedState, Wanted)>, ApiError> {
    let _turn = ONE_AT_A_TIME.lock().await;
    for _ in 0..ATTEMPTS {
        let mut wanted = build(ctx, agent, protocol, Utc::now()).await?;
        if wanted.waits {
            let going = wanted.going.keys().filter_map(|e| wanted.serves(*e));
            let going: Vec<Serves> = going.collect();
            if !db::serves_others(&ctx.db.pool, agent, &going).await? {
                return Ok(None);
            }
        }
        let hash = Digest::of(&serde_json::to_vec(&wanted.state)?);
        let going = wanted.state.campaigns.iter().filter(|c| c.serve);
        let mut serves: Vec<Uuid> = going.map(|c| c.engagement).collect();
        serves.sort();
        serves.dedup();
        let serves: Vec<Serves> = serves.iter().filter_map(|e| wanted.serves(*e)).collect();
        let (hash, everybody) = (hash.as_bytes(), &wanted.everybody);
        let version = db::next_state(&ctx.db.pool, agent, hash, &serves, everybody).await?;
        // Otherwise somebody pulled a kill switch while the state was put together.
        if let Some((epoch, counter)) = version {
            wanted.state.version = Version { epoch, counter };
            let signed = wanted.state.sign(&server_key(ctx).await?)?;
            return Ok(Some((signed, wanted)));
        }
    }
    Err(ApiError::internal(format!(
        "no state for agent {agent}: it is unknown, or its engagements change all the time"
    )))
}
