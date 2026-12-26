//! Which country an address belongs to: the built-in data of DB-IP, or a newer file that an
//! administrator uploaded. It is read in the background when somebody needs it for the first
//! time, so nobody who tells an agent something waits for it.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::net::IpAddr;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use chrono::{DateTime, Utc};
use flate2::read::GzDecoder;
use maxminddb::{PathElement, Reader, WithinOptions};
use serde_json::{Value, json};
use siphon_protocol::state::Blob;
use siphon_protocol::visitors::{Network, Ranges};
use tokio::sync::Notify;
use tokio::time::Instant;
use uuid::Uuid;

use crate::access::Caller;
use crate::audit::{self, Event};
use crate::finished::Content;
use crate::scenarios::aside;
use crate::visitors::Visitors;
use crate::{ApiError, AppContext, files};

/// `countries/README.md` says where it is from.
const BUILT_IN: &[u8] = include_bytes!("countries/dbip-country-lite.mmdb.gz");

/// Largest file that can be uploaded.
pub const FILE_MAX: usize = 32 * 1024 * 1024;
const UNPACKED_MAX: u64 = 128 * 1024 * 1024;
/// The built-in file has 1.4 million, with those that belong to nobody.
const NETWORKS_MAX: usize = 5_000_000;
/// After this time a file that could not be read is tried again, because the reason may be gone.
const TRIED_AGAIN: Duration = Duration::from_secs(60);

const NO_DATA: &str = "This is not country data. Choose a file in the format MMDB, such as \
                       “IP to Country Lite” of DB-IP or “GeoLite2 Country” of MaxMind.";

/// What a file says, by country.
#[derive(Debug)]
pub struct Data {
    by_code: BTreeMap<String, Ranges>,
    /// The name of the product.
    pub kind: String,
    pub built: DateTime<Utc>,
}

/// Two letters, as in ISO 3166. `ZZ` is no country: files use it for what nobody knows.
fn is_code(code: &str) -> bool {
    code.len() == 2 && code != "ZZ" && code.bytes().all(|b| b.is_ascii_uppercase())
}

fn unpacked(file: &[u8]) -> Option<Vec<u8>> {
    if !file.starts_with(&[0x1f, 0x8b]) {
        return Some(file.to_vec());
    }
    let mut out = Vec::new();
    let mut unpack = GzDecoder::new(file).take(UNPACKED_MAX + 1);
    unpack.read_to_end(&mut out).ok()?;
    (out.len() as u64 <= UNPACKED_MAX).then_some(out)
}

impl Data {
    /// Reads a file in the format of MaxMind, packed or not. The error is for people.
    pub fn read(file: &[u8]) -> Result<Self, &'static str> {
        let file = unpacked(file).ok_or(NO_DATA)?;
        let reader = Reader::from_source(file).map_err(|_| NO_DATA)?;
        // Also the empty ones: a small file can stand for more networks than anybody can count.
        let options = WithinOptions::default().include_networks_without_data();
        let networks = reader.networks(options).map_err(|_| NO_DATA)?;
        let mut by_code: BTreeMap<String, Vec<Network>> = BTreeMap::new();
        // Many networks share one record.
        let mut records: HashMap<usize, Option<String>> = HashMap::new();
        for (number, found) in networks.enumerate() {
            if number >= NETWORKS_MAX {
                return Err("This file has too many networks. Choose one with country data.");
            }
            let found = found.map_err(|_| NO_DATA)?;
            let Some(record) = found.offset() else {
                continue;
            };
            let code = records.entry(record).or_insert_with(|| {
                let path = [PathElement::Key("country"), PathElement::Key("iso_code")];
                let code = found.decode_path::<String>(&path).ok().flatten();
                code.filter(|c| is_code(c))
            });
            let Some(code) = code else { continue };
            let network = found.network().map_err(|_| NO_DATA)?;
            let network = Network::new(network.ip(), network.prefix()).ok_or(NO_DATA)?;
            match by_code.get_mut(code) {
                Some(networks) => networks.push(network),
                None => {
                    by_code.insert(code.clone(), vec![network]);
                }
            }
        }
        if by_code.is_empty() {
            return Err("This file names no countries. Choose one with country data.");
        }
        let meta = reader.metadata();
        let built = i64::try_from(meta.build_epoch).ok();
        let by_code = by_code.into_iter().map(|(c, n)| (c, Ranges::new(n)));
        Ok(Self {
            by_code: by_code.collect(),
            kind: meta.database_type.clone(),
            built: built
                .and_then(|s| DateTime::from_timestamp(s, 0))
                .ok_or(NO_DATA)?,
        })
    }

    /// Read once, however many ask.
    pub fn built_in() -> Arc<Self> {
        static READ: LazyLock<Arc<Data>> = LazyLock::new(|| {
            // It is a part of the program, and a test reads it.
            Arc::new(Data::read(BUILT_IN).expect("the built-in country data is sound"))
        });
        READ.clone()
    }

    pub fn codes(&self) -> impl Iterator<Item = &str> {
        self.by_code.keys().map(String::as_str)
    }

    pub fn country_of(&self, address: IpAddr) -> Option<&str> {
        let mut all = self.by_code.iter();
        all.find(|(_, ranges)| ranges.contains(address))
            .map(|(code, _)| code.as_str())
    }

    /// Every address in these countries.
    pub fn ranges(&self, codes: &[String]) -> Ranges {
        Ranges::join(codes.iter().filter_map(|c| self.by_code.get(c)))
    }
}

/// The uploaded file, or `None` for the built-in data.
type Source = Option<Uuid>;

#[derive(Debug)]
struct Done {
    source: Source,
    at: Instant,
    /// Otherwise why it cannot be read, for people.
    data: Result<Arc<Data>, String>,
}

/// A rule with the data that decides it.
type Rule = (Source, Visitors);

#[derive(Debug, Default)]
struct Known {
    done: Option<Done>,
    /// What is being read, and since when.
    reading: Option<(Source, Instant)>,
    /// The lists that some agent has: they can be large.
    lists: HashMap<Rule, (Blob, Weak<[u8]>)>,
}

/// The country data in use.
#[derive(Debug, Default)]
pub struct Countries {
    known: Mutex<Known>,
    /// Something was read.
    news: Notify,
}

/// What is known at the moment.
pub enum Now {
    Ready(Arc<Data>),
    /// It is being read since then. Afterwards [`crate::agents::hub::Hub::changed`] is called.
    Reading(Instant),
    /// It cannot be read, for this reason.
    Failed(String),
}

async fn source(ctx: &AppContext) -> Result<Source, ApiError> {
    let row = siphon_db::country_data::get(&ctx.db.pool).await?;
    Ok(row.map(|r| r.file_id))
}

async fn read(ctx: &AppContext, source: Source) -> Result<Arc<Data>, String> {
    let read = async {
        let Some(id) = source else {
            return aside(Data::built_in).await;
        };
        let file = files::read(ctx, &files::get(ctx, id).await?).await?;
        let data = aside(move || Data::read(&file)).await?;
        data.map(Arc::new).map_err(ApiError::internal)
    };
    read.await.map_err(|e: ApiError| {
        tracing::error!("the country data cannot be read: {}", e.message());
        "The uploaded country data cannot be read. Upload it again, or go back to the built-in \
         data."
            .to_string()
    })
}

impl Countries {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, source: Source, data: Result<Arc<Data>, String>) {
        let mut known = self.known();
        // Not when another file took its place meanwhile.
        if known.reading.is_some_and(|(s, _)| s == source) {
            known.reading = None;
            let at = Instant::now();
            known.done = Some(Done { source, at, data });
        }
    }

    /// What can be said without waiting. Starts reading what is not known.
    pub async fn now(&self, ctx: &AppContext) -> Result<Now, ApiError> {
        let source = source(ctx).await?;
        let since = Instant::now();
        {
            let mut known = self.known();
            if let Some(done) = known.done.as_ref().filter(|d| d.source == source) {
                match &done.data {
                    Ok(data) => return Ok(Now::Ready(data.clone())),
                    Err(e) if done.at.elapsed() < TRIED_AGAIN => {
                        return Ok(Now::Failed(e.clone()));
                    }
                    Err(_) => {}
                }
            }
            if let Some((_, since)) = known.reading.filter(|(s, _)| *s == source) {
                return Ok(Now::Reading(since));
            }
            known.reading = Some((source, since));
        }
        let ctx = ctx.clone();
        tokio::spawn(async move {
            let data = read(&ctx, source).await;
            ctx.countries.keep(source, data);
            ctx.countries.news.notify_waiters();
            ctx.agents.changed();
        });
        Ok(Now::Reading(since))
    }

    /// The data, or why it cannot be read. For people: they can wait a moment.
    pub async fn data(&self, ctx: &AppContext) -> Result<Result<Arc<Data>, String>, ApiError> {
        loop {
            let news = self.news.notified();
            tokio::pin!(news);
            news.as_mut().enable();
            match self.now(ctx).await? {
                Now::Ready(data) => return Ok(Ok(data)),
                Now::Failed(reason) => return Ok(Err(reason)),
                Now::Reading(_) => news.await,
            }
        }
    }

    /// Countries of a rule that the data does not know, as far as somebody needed it.
    pub fn unknown(&self, rule: &Visitors) -> Vec<String> {
        let known = self.known();
        let Some(Ok(data)) = known.done.as_ref().map(|d| &d.data) else {
            return Vec::new();
        };
        let named = rule.countries.iter();
        let unknown = named.filter(|c| !data.by_code.contains_key(*c));
        unknown.cloned().collect()
    }

    /// Whether the data could not be read, as far as somebody needed it.
    pub fn is_broken(&self) -> bool {
        let known = self.known();
        known.done.as_ref().is_some_and(|d| d.data.is_err())
    }

    /// The list of everybody whom a rule lets in, as agents get it. Kept while an agent has it.
    pub async fn list(&self, rule: &Visitors, data: Arc<Data>) -> Result<Content, ApiError> {
        let source = {
            let known = self.known();
            let done = known.done.as_ref();
            let of = |d: &&Done| d.data.as_ref().is_ok_and(|d| Arc::ptr_eq(d, &data));
            done.filter(of).map(|d| d.source)
        };
        // Data that is not in use any more: its lists are not kept.
        let key = source.map(|s| (s, rule.clone()));
        if let Some(key) = &key
            && let Some((blob, list)) = self.known().lists.get(key)
            && let Some(list) = list.upgrade()
        {
            return Ok((*blob, list));
        }
        let rule = rule.clone();
        // Not `aside`: somebody may wait for this with a stop, and pages can take long.
        let work = move || {
            let countries = data.ranges(&rule.countries);
            let networks = Ranges::new(rule.networks);
            let list: Arc<[u8]> = Ranges::join([&countries, &networks]).to_bytes().into();
            (Blob::of(&list), list)
        };
        let made = tokio::task::spawn_blocking(work).await;
        let (blob, list) = made.map_err(ApiError::internal)?;
        let mut known = self.known();
        known.lists.retain(|_, (_, list)| list.strong_count() > 0);
        if let Some(key) = key {
            known.lists.insert(key, (blob, Arc::downgrade(&list)));
        }
        Ok((blob, list))
    }
}

/// What is known about the data, with the codes of its countries.
pub async fn about(ctx: &AppContext) -> Result<Value, ApiError> {
    let row = siphon_db::country_data::get(&ctx.db.pool).await?;
    let data = ctx.countries.data(ctx).await?;
    let (data, problem) = match data {
        Ok(data) => (Some(data), None),
        Err(problem) => (None, Some(problem)),
    };
    let codes: Vec<&str> = data.iter().flat_map(|d| d.codes()).collect();
    Ok(json!({
        "codes": codes,
        "type": data.as_ref().map(|d| &d.kind),
        "built": data.as_ref().map(|d| d.built),
        "uploaded": row.map(|r| r.uploaded),
        "problem": problem,
    }))
}

async fn used(
    ctx: &AppContext,
    caller: &Caller,
    event: Event,
    new: Source,
    details: Value,
) -> Result<(), ApiError> {
    let new = new.map(|file| (file, caller.id()));
    let before = siphon_db::country_data::replace(&ctx.db.pool, new).await?;
    ctx.agents.changed();
    audit::record(ctx, event, Some(&caller.user), None, details).await;
    if let Some(before) = before {
        files::remove(ctx, before).await?;
    }
    Ok(())
}

/// Uses an uploaded file from now on, if it is a good one.
pub async fn upload(
    ctx: &AppContext,
    caller: &Caller,
    name: &str,
    file: Vec<u8>,
) -> Result<(), ApiError> {
    caller.require_admin()?;
    if file.len() > FILE_MAX {
        return Err(ApiError::field("file", "This file is too large."));
    }
    let (file, data) = aside(move || {
        let data = Data::read(&file);
        (file, data)
    })
    .await?;
    let data = data.map_err(|e| ApiError::field("file", e))?;
    let kind = "application/octet-stream";
    let stored = files::store(ctx, None, Some(caller.id()), name, kind, &file).await?;
    let details = json!({"name": stored.name, "type": data.kind, "built": data.built});
    let done = used(
        ctx,
        caller,
        Event::CountriesUploaded,
        Some(stored.id),
        details,
    )
    .await;
    if done.is_err() && source(ctx).await? != Some(stored.id) {
        files::remove(ctx, stored.id).await?;
    }
    done
}

/// Goes back to the built-in data.
pub async fn reset(ctx: &AppContext, caller: &Caller) -> Result<(), ApiError> {
    caller.require_admin()?;
    if source(ctx).await?.is_some() {
        used(ctx, caller, Event::CountriesReset, None, json!({})).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use rand::Rng;

    use super::*;

    /// The ranges are put together from half a million networks.
    #[test]
    fn the_ranges_say_the_same_as_the_file() {
        let reader = Reader::from_source(unpacked(BUILT_IN).unwrap()).unwrap();
        let data = Data::built_in();
        let mut rng = rand::thread_rng();
        let mut known = 0;
        for n in 0..20_000 {
            let address: IpAddr = if n % 2 == 0 {
                Ipv4Addr::from_bits(rng.r#gen()).into()
            } else {
                // Where IPv6 addresses are given out: 2000::/3.
                Ipv6Addr::from_bits(rng.r#gen::<u128>() >> 3 | 1 << 125).into()
            };
            // Old ways to write IPv4 addresses, which the list leaves out.
            if ["2002::/16", "2001::/32"].iter().any(|n| {
                let old: Network = n.parse().unwrap();
                Ranges::new([old]).contains(address)
            }) {
                continue;
            }
            let path = [PathElement::Key("country"), PathElement::Key("iso_code")];
            let found = reader.lookup(address).unwrap();
            let code = found.decode_path::<String>(&path).unwrap();
            let code = code.filter(|c| is_code(c));
            known += usize::from(code.is_some());
            assert_eq!(data.country_of(address), code.as_deref(), "{address}");
        }
        assert!(known > 5_000, "{known}");
    }
}
