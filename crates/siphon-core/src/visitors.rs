//! Who may open the pages of an engagement: people who come from certain networks or countries.
//!
//! The rule only narrows what the client signed for, so it is no part of the scope: operators can
//! change it at any time.

use std::net::IpAddr;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use siphon_protocol::state::Blob;
use siphon_protocol::visitors::{Network, Ranges};
use tokio::time::Instant;

use crate::access::{CompanyAccess, CompanyRole};
use crate::audit::Event;
use crate::countries::Now;
use crate::engagements::{self, Engagement};
use crate::finished::Content;
use crate::input::Input;
use crate::{ApiError, AppContext};

const NETWORKS_MAX: usize = 500;
const COUNTRIES_MAX: usize = 300;

/// Everybody with a link when it names nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Visitors {
    pub networks: Vec<Network>,
    /// Two letters each.
    pub countries: Vec<String>,
}

impl Visitors {
    pub(crate) fn stored(networks: &[String], countries: Vec<String>) -> Result<Self, ApiError> {
        let networks = networks.iter().map(|n| n.parse());
        Ok(Self {
            networks: networks
                .collect::<Result<_, _>>()
                .map_err(ApiError::internal)?,
            countries,
        })
    }

    pub fn is_everybody(&self) -> bool {
        self.networks.is_empty() && self.countries.is_empty()
    }

    fn networks_text(&self) -> Vec<String> {
        self.networks.iter().map(Network::to_string).collect()
    }

    pub fn json(&self) -> Value {
        json!({"networks": self.networks_text(), "countries": self.countries})
    }

    /// The same text for the same rule; empty for everybody.
    pub(crate) fn text(&self) -> String {
        if self.is_everybody() {
            String::new()
        } else {
            self.json().to_string()
        }
    }

    /// The part that needs no country data.
    fn network_ranges(&self) -> Ranges {
        Ranges::new(self.networks.iter().copied())
    }
}

/// Whom an agent shall let in.
pub(crate) enum List {
    Everybody,
    /// The [`Ranges`] as a file.
    Only(Content),
    /// Not known yet: the country data is being read since then.
    Reading(Instant),
}

/// The list for an agent. Without readable country data nobody gets in by their country.
pub(crate) async fn list(ctx: &AppContext, rule: &Visitors) -> Result<List, ApiError> {
    if rule.is_everybody() {
        return Ok(List::Everybody);
    }
    if !rule.countries.is_empty() {
        match ctx.countries.now(ctx).await? {
            Now::Ready(data) => return Ok(List::Only(ctx.countries.list(rule, data).await?)),
            Now::Reading(since) => return Ok(List::Reading(since)),
            Now::Failed(_) => {}
        }
    }
    let list: Arc<[u8]> = rule.network_ranges().to_bytes().into();
    Ok(List::Only((Blob::of(&list), list)))
}

/// Networks as typed, in stored form and without repetitions.
fn read_networks(input: &mut Input, target: &mut Vec<Network>) {
    let Some(typed) = input.list("networks", NETWORKS_MAX) else {
        return;
    };
    let mut networks = Vec::with_capacity(typed.len());
    for t in &typed {
        match t.parse::<Network>() {
            Ok(n) if networks.contains(&n) => {}
            Ok(n) => networks.push(n),
            Err(problem) => return input.error("networks", format!("{}: {problem}.", t.trim())),
        }
    }
    *target = networks;
}

/// Countries by their codes. New ones must be in the data.
async fn read_countries(
    ctx: &AppContext,
    input: &mut Input,
    target: &mut Vec<String>,
) -> Result<(), ApiError> {
    let Some(typed) = input.list("countries", COUNTRIES_MAX) else {
        return Ok(());
    };
    let mut countries: Vec<String> = Vec::with_capacity(typed.len());
    for code in typed.iter().map(|t| t.trim().to_uppercase()) {
        if !countries.contains(&code) {
            countries.push(code);
        }
    }
    if countries.iter().any(|c| !target.contains(c)) {
        let data = match ctx.countries.data(ctx).await? {
            Ok(data) => data,
            Err(problem) => {
                input.error("countries", problem);
                return Ok(());
            }
        };
        let unknown = countries.iter().find(|c| !data.codes().any(|k| k == *c));
        if let Some(code) = unknown {
            input.error(
                "countries",
                format!("The country data does not know {code}."),
            );
            return Ok(());
        }
    }
    *target = countries;
    Ok(())
}

/// Changes who may open the pages (`{networks, countries}`). What is not named stays.
pub async fn set(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    body: Map<String, Value>,
) -> Result<Engagement, ApiError> {
    access.require(CompanyRole::Operator)?;
    let mut input = Input::new(body);
    let mut new = e.visitors.clone();
    read_networks(&mut input, &mut new.networks);
    read_countries(ctx, &mut input, &mut new.countries).await?;
    input.finish()?;
    if new == e.visitors {
        return Ok(e.clone());
    }
    let (pool, networks) = (&ctx.db.pool, new.networks_text());
    let row = siphon_db::engagements::save_visitors(pool, e.id, &networks, &new.countries)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let now = engagements::open_row(ctx, row)?;
    let details = json!({"old": e.visitors.json(), "new": now.visitors.json()});
    engagements::record(ctx, Event::VisitorsChanged, access, &now, details).await;
    Ok(now)
}

/// Whether somebody with a link gets in from this address, and where it is: `{allowed, country}`.
pub async fn check(ctx: &AppContext, e: &Engagement, address: &str) -> Result<Value, ApiError> {
    let address: IpAddr = address
        .trim()
        .parse()
        .map_err(|_| ApiError::field("address", "Enter one address, such as 192.0.2.10."))?;
    let data = ctx.countries.data(ctx).await?.ok();
    let country = data.as_ref().and_then(|d| d.country_of(address));
    let rule = &e.visitors;
    let allowed = rule.is_everybody()
        || rule.network_ranges().contains(address)
        || country.is_some_and(|c| rule.countries.iter().any(|named| named == c));
    Ok(json!({"allowed": allowed, "country": country}))
}
