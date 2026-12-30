//! The people of a company who get emails, and the lists they are on.

pub mod table;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use siphon_db::instance::Kept;
use siphon_db::people::{self as db, Changing, ListRow, PersonRow};
use siphon_protocol::text;
use uuid::Uuid;

use crate::access::{self, Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Event, Subject};
use crate::engagements::normalize_domain;
use crate::export::{self, Cell, Saved};
use crate::input::{Input, NAME_MAX};
use crate::pagination::{Page, PageRequest};
use crate::{ApiError, AppContext, kept_secret};
use table::{Part, Refused, Table};

pub const FILE_MAX: usize = 10 * 1024 * 1024;
/// More refused rows than this are only counted.
const REFUSED_SHOWN: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub department: String,
    pub position: String,
    /// Everything else a list says, by the name of its placeholder.
    pub extra: BTreeMap<String, String>,
}

impl Person {
    /// This person with what a list says about them now. Columns it does not have stay.
    fn updated(&self, now: Person, columns: &[Part]) -> Person {
        let mut person = self.clone();
        for part in columns {
            match part {
                Part::Email => person.email = now.email.clone(),
                Part::FirstName => person.first_name = now.first_name.clone(),
                Part::LastName => person.last_name = now.last_name.clone(),
                Part::Department => person.department = now.department.clone(),
                Part::Position => person.position = now.position.clone(),
                Part::Extra | Part::Ignore => {}
            }
        }
        for (name, value) in now.extra {
            // An empty cell says nothing new of somebody who has no such information.
            if !value.is_empty() || person.extra.contains_key(&name) {
                person.extra.insert(name, value);
            }
        }
        person
    }

    /// What a placeholder stands for; `None` when nothing is known.
    pub fn value(&self, placeholder: &str) -> Option<String> {
        Some(match placeholder {
            "first_name" => self.first_name.clone(),
            "last_name" => self.last_name.clone(),
            "full_name" => format!("{} {}", self.first_name, self.last_name)
                .trim()
                .to_string(),
            "email" => self.email.clone(),
            "department" => self.department.clone(),
            "position" => self.position.clone(),
            other => self.extra.get(other.strip_prefix(text::EXTRA)?)?.clone(),
        })
    }

    fn texts(&self) -> impl Iterator<Item = &String> {
        let own = [
            &self.first_name,
            &self.last_name,
            &self.email,
            &self.department,
            &self.position,
        ];
        own.into_iter().chain(self.extra.values())
    }

    /// Whether each of these words, in small letters, is somewhere in what is known of them.
    pub fn matches(&self, words: &[&str]) -> bool {
        let texts: Vec<String> = self.texts().map(|t| t.to_lowercase()).collect();
        words.iter().all(|w| texts.iter().any(|t| t.contains(w)))
    }

    /// People are listed by last name.
    pub fn order(&self) -> [String; 3] {
        [&self.last_name, &self.first_name, &self.email].map(|t| t.to_lowercase())
    }

    fn json(&self, id: Uuid) -> Value {
        let mut v = json!(self);
        v["id"] = json!(id);
        v
    }
}

/// The address as emails are sent to it, or what is wrong with it.
pub(crate) fn read_address(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("There is no address.".into());
    }
    let address = typed.split_once('@').and_then(|(local, domain)| {
        let domain = normalize_domain(domain)
            .ok()
            .filter(|_| !domain.contains('@'))?;
        lettre::Address::new(local, &domain).ok()?;
        Some(format!("{local}@{domain}"))
    });
    let address = address.filter(|a| a.len() <= 254);
    address.ok_or_else(|| format!("“{typed}” is not an email address."))
}

/// Equal for addresses that reach the same person.
fn same(address: &str) -> String {
    address.to_lowercase()
}

/// Finds people by their address without keeping it readable.
struct Finder {
    key: Vec<u8>,
    company: Uuid,
}

impl Finder {
    async fn new(ctx: &AppContext, company: Uuid) -> Result<Self, ApiError> {
        let new = || Ok(siphon_crypto::hash::random_bytes(32));
        let key = kept_secret(ctx, Kept::PeopleKey, new).await?;
        Ok(Self { key, company })
    }

    fn hash(&self, address: &str) -> Vec<u8> {
        let mut message = self.company.as_bytes().to_vec();
        message.extend_from_slice(same(address).as_bytes());
        siphon_crypto::hash::hmac_sha3_256(&self.key, &message)
    }
}

/// Encrypting thousands of people takes a while.
async fn aside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(ApiError::internal)?
}

// ---- lists ----

pub type List = ListRow;

fn short_json(list: &List) -> Value {
    json!({
        "id": list.id,
        "created": list.created,
        "updated": list.updated,
        "name": list.name,
        "people": list.people,
    })
}

pub fn list_json(list: &List, access: &CompanyAccess) -> Value {
    let mut v = short_json(list);
    v["company"] = json!({
        "id": access.company.id,
        "name": access.company.name(),
        "roles": access.role_names(),
    });
    v
}

pub async fn lists(ctx: &AppContext, access: &CompanyAccess) -> Result<Vec<Value>, ApiError> {
    let rows = db::lists(&ctx.db.pool, access.company.id).await?;
    Ok(rows.iter().map(short_json).collect())
}

/// The list, when the caller has anything to do with its company.
pub async fn get(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
) -> Result<(List, CompanyAccess), ApiError> {
    let row = db::list(&ctx.db.pool, id).await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    let access = access::company(ctx, caller, row.company_id).await?;
    Ok((row, access))
}

fn subject(list: &List) -> Option<Subject> {
    Some(Subject::new("list", list.id, &list.name))
}

/// The audit entry holds no names and addresses of people.
fn details(access: &CompanyAccess, mut details: Value) -> Value {
    details["company"] = json!(access.company.name());
    details["company_id"] = json!(access.company.id);
    details
}

async fn record(ctx: &AppContext, event: Event, access: &CompanyAccess, list: &List, more: Value) {
    let by = Some(&access.caller.user);
    audit::record(ctx, event, by, subject(list), details(access, more)).await;
}

fn read_name(body: Map<String, Value>, mut name: String) -> Result<String, ApiError> {
    let mut input = Input::new(body);
    input.text("name", NAME_MAX, &mut name);
    if name.is_empty() {
        input.error("name", "Enter a name.");
    }
    input.finish()?;
    Ok(name)
}

pub async fn create(
    ctx: &AppContext,
    access: &CompanyAccess,
    body: Map<String, Value>,
) -> Result<List, ApiError> {
    access.require(CompanyRole::Operator)?;
    let name = read_name(body, String::new())?;
    let list = db::insert_list(&ctx.db.pool, access.company.id, &name).await?;
    record(ctx, Event::ListCreated, access, &list, json!({})).await;
    Ok(list)
}

pub async fn rename(
    ctx: &AppContext,
    access: &CompanyAccess,
    list: &List,
    body: Map<String, Value>,
) -> Result<List, ApiError> {
    access.require(CompanyRole::Operator)?;
    let name = read_name(body, list.name.clone())?;
    let now = db::rename_list(&ctx.db.pool, list.id, &name).await?;
    let now = now.ok_or_else(ApiError::not_found)?;
    let changes = audit::changes([("name", list.name.clone(), now.name.clone())]);
    if changes["changed"] != json!([]) {
        record(ctx, Event::ListUpdated, access, &now, changes).await;
    }
    Ok(now)
}

pub async fn delete(ctx: &AppContext, access: &CompanyAccess, list: &List) -> Result<(), ApiError> {
    access.require(CompanyRole::Operator)?;
    let mut changing = Changing::begin(&ctx.db.pool, access.company.id).await?;
    let gone = changing.delete_list(list.id).await?;
    changing.finish().await?;
    if gone {
        let details = json!({"people": list.people});
        record(ctx, Event::ListDeleted, access, list, details).await;
    }
    Ok(())
}

// ---- people on a list ----

fn open(ctx: &AppContext, rows: Vec<PersonRow>) -> Result<Vec<(Uuid, Person)>, ApiError> {
    let open = |r: PersonRow| Ok((r.id, ctx.cipher.dec_json(&r.data)?));
    rows.into_iter().map(open).collect()
}

/// Everybody who is on at least one of these lists.
pub(crate) async fn on_lists(
    ctx: &AppContext,
    lists: &[Uuid],
) -> Result<Vec<(Uuid, Person)>, ApiError> {
    let rows = db::on_lists(&ctx.db.pool, lists).await?;
    let ctx = ctx.clone();
    aside(move || open(&ctx, rows)).await
}

/// By last name. Every word of `search` must be somewhere in what is known of a person.
pub async fn on_list(
    ctx: &AppContext,
    list: &List,
    search: &str,
    page: PageRequest,
) -> Result<Page<Value>, ApiError> {
    let rows = db::members(&ctx.db.pool, list.id).await?;
    let (ctx, search) = (ctx.clone(), search.to_lowercase());
    aside(move || {
        let mut people = open(&ctx, rows)?;
        let words: Vec<&str> = search.split_whitespace().collect();
        people.retain(|(_, p)| p.matches(&words));
        people.sort_by_cached_key(|(_, p)| p.order());
        Ok(page.slice(people).map(|(id, p)| p.json(id)))
    })
    .await
}

/// Everybody on the list as a CSV file that can be imported again. Whoever sees the list may save
/// it, and the audit log keeps who did.
pub async fn export(
    ctx: &AppContext,
    access: &CompanyAccess,
    list: &List,
    separator: u8,
) -> Result<Saved, ApiError> {
    let rows = db::members(&ctx.db.pool, list.id).await?;
    let count = rows.len();
    let context = ctx.clone();
    let data = aside(move || {
        let mut people = open(&context, rows)?;
        people.sort_by_cached_key(|(_, p)| p.order());
        let extra = people.iter().flat_map(|(_, p)| p.extra.keys());
        let extra: BTreeSet<&String> = extra.collect();
        let own = table::COLUMNS.into_iter().map(String::from);
        let columns: Vec<String> = own.chain(extra.iter().map(|e| e.to_string())).collect();
        let row = |p: &Person| {
            let own = [
                &p.email,
                &p.first_name,
                &p.last_name,
                &p.department,
                &p.position,
            ];
            let own = own.into_iter().map(Some);
            let cells = own.chain(extra.iter().map(|name| p.extra.get(*name)));
            cells
                .map(|text| text.map_or(Cell::Empty, Cell::text))
                .collect()
        };
        let rows: Vec<Vec<Cell>> = people.iter().map(|(_, p)| row(p)).collect();
        export::csv::lines(&columns, &rows, separator)
    })
    .await?;
    let by = Some(&access.caller.user);
    let more = details(access, json!({"people": count}));
    audit::record_required(ctx, Event::ListExported, by, subject(list), more).await?;
    let today = Utc::now().with_timezone(&access.company.time_zone);
    let name = export::plain_name(&list.name, "People");
    Ok(Saved {
        name: format!("{name} {}.csv", today.date_naive()),
        content_type: "text/csv; charset=utf-8",
        data,
    })
}

/// How many people have each of these, by the names that most of them have. Without those who have
/// none.
fn counted<'a>(all: impl Iterator<Item = &'a String>) -> Vec<Value> {
    let mut found: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for name in all.filter(|name| !name.trim().is_empty()) {
        let words: Vec<&str> = name.split_whitespace().collect();
        let written = found.entry(text::same_name(name)).or_default();
        *written.entry(words.join(" ")).or_default() += 1;
    }
    let groups = found.into_values().map(|written| {
        let people: usize = written.values().sum();
        let name = written.into_iter().rev().max_by_key(|(_, n)| *n);
        json!({"name": name.map(|(name, _)| name), "people": people})
    });
    groups.collect()
}

/// The departments and positions of the people who are on a list of the company.
pub async fn groups(ctx: &AppContext, access: &CompanyAccess) -> Result<Value, ApiError> {
    let lists = db::lists(&ctx.db.pool, access.company.id).await?;
    let lists: Vec<Uuid> = lists.iter().map(|l| l.id).collect();
    let people = on_lists(ctx, &lists).await?;
    aside(move || {
        Ok(json!({
            "people": people.len(),
            "departments": counted(people.iter().map(|(_, p)| &p.department)),
            "positions": counted(people.iter().map(|(_, p)| &p.position)),
        }))
    })
    .await
}

/// How a file is to be imported.
#[derive(Clone, Debug, Default)]
pub struct Import {
    /// What each column holds; guessed without it.
    pub columns: Option<Vec<Part>>,
    /// Only says what would happen.
    pub check: bool,
    /// Takes everybody off the list who is not in the file.
    pub remove_absent: bool,
}

fn columns_json(table: &Table, columns: &[Part]) -> Value {
    let example = |n: usize| {
        let mut cells = table.rows.iter().filter_map(|(_, cells)| cells.get(n));
        cells.find(|c| !c.is_empty()).cloned().unwrap_or_default()
    };
    let headers = table.headers.iter().zip(columns).enumerate();
    headers
        .map(|(n, (name, part))| json!({"name": name, "part": part, "example": example(n)}))
        .collect()
}

pub async fn import(
    ctx: &AppContext,
    access: &CompanyAccess,
    list: &List,
    how: Import,
    file: Vec<u8>,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    let chosen = how.columns;
    let (table, columns, read) = aside(move || {
        let table = table::read_csv(&file).map_err(|e| ApiError::field("file", e))?;
        let columns = chosen.unwrap_or_else(|| table.guess());
        let read = table.people(&columns);
        let read = read.map_err(|e| ApiError::field("columns", e))?;
        Ok((table, columns, read))
    })
    .await?;
    let refused: Vec<&Refused> = read.refused.iter().take(REFUSED_SHOWN).collect();
    let mut result = json!({
        "columns": columns_json(&table, &columns),
        "refused": refused,
        "refused_count": read.refused.len(),
    });

    let finder = Finder::new(ctx, access.company.id).await?;
    let mut changing = Changing::begin(&ctx.db.pool, access.company.id).await?;
    let hashes: Vec<Vec<u8>> = read.people.iter().map(|p| finder.hash(&p.email)).collect();
    let known = changing.find(&hashes).await?;
    // Something else in their row is wrong, but they are in the file.
    let refused = read.refused_people.iter();
    let refused: Vec<Vec<u8>> = refused.map(|address| finder.hash(address)).collect();
    let refused = changing.find(&refused).await?;
    let on_list: HashSet<Uuid> = changing.member_ids(list.id).await?.into_iter().collect();
    let context = ctx.clone();
    let (stored, ids, counts) = aside(move || {
        let known: HashMap<Vec<u8>, PersonRow> = known
            .into_iter()
            .map(|r| (r.email_hash.clone(), r))
            .collect();
        let (mut stored, mut ids) = (Vec::new(), Vec::new());
        let [mut added, mut updated, mut unchanged] = [0; 3];
        for (now, email_hash) in read.people.into_iter().zip(hashes) {
            let before = known.get(&email_hash);
            let id = before.map_or_else(Uuid::new_v4, |r| r.id);
            let (person, changed) = match before {
                Some(row) => {
                    let old: Person = context.cipher.dec_json(&row.data)?;
                    let person = old.updated(now, &columns);
                    let changed = person != old;
                    (person, changed)
                }
                None => (now, true),
            };
            // Added means: to this list.
            match on_list.contains(&id) {
                false => added += 1,
                true if changed => updated += 1,
                true => unchanged += 1,
            }
            if changed {
                let data = context.cipher.enc_json(&person)?;
                stored.push(PersonRow {
                    id,
                    email_hash,
                    data,
                });
            }
            ids.push(id);
        }
        let refused = refused.iter().map(|row| &row.id);
        let in_file: HashSet<&Uuid> = ids.iter().chain(refused).collect();
        let absent = on_list.iter().filter(|id| !in_file.contains(id));
        let absent: Vec<Uuid> = absent.copied().collect();
        Ok((stored, ids, (added, updated, unchanged, absent)))
    })
    .await?;
    let (added, updated, unchanged, absent) = counts;
    let removed = if how.remove_absent { absent.len() } else { 0 };
    for (name, count) in [
        ("added", added),
        ("updated", updated),
        ("unchanged", unchanged),
        ("absent", absent.len()),
        ("removed", removed),
    ] {
        result[name] = json!(count);
    }
    if how.check {
        return Ok(result);
    }
    changing.store(&stored).await?;
    changing.put_on(list.id, &ids).await?;
    if how.remove_absent {
        changing.take_off(list.id, &absent).await?;
    }
    changing.finish().await?;
    let details = json!({
        "added": added,
        "updated": updated,
        "removed": removed,
        "refused": result["refused_count"],
    });
    record(ctx, Event::PeopleImported, access, list, details).await;
    Ok(result)
}

/// Puts the fields of a request over a person.
fn read_person(mut p: Person, body: Map<String, Value>) -> Result<Person, ApiError> {
    let mut input = Input::new(body);
    let mut typed = p.email.clone();
    input.text("email", 254, &mut typed);
    for (field, target) in [
        ("first_name", &mut p.first_name),
        ("last_name", &mut p.last_name),
        ("department", &mut p.department),
        ("position", &mut p.position),
    ] {
        input.text(field, table::VALUE_MAX, target);
    }
    match read_address(&typed) {
        Ok(address) => p.email = address,
        Err(message) => input.error("email", message),
    }
    let wrong = "Use one text for each name.";
    if let Some(extra) = input.json::<BTreeMap<String, String>>("extra", wrong) {
        p.extra.clear();
        for (name, value) in extra {
            let value = value.trim();
            match (table::extra_name(&name), table::check_value(value)) {
                (Some(name), Ok(())) => {
                    p.extra.insert(name, value.to_string());
                }
                (None, _) => input.error("extra", "Enter a name with letters."),
                (_, Err(problem)) => input.error("extra", format!("“{name}” {problem}.")),
            }
        }
        if p.extra.len() > table::COLUMNS_MAX {
            input.error("extra", "These are too many.");
        }
    }
    input.finish()?;
    Ok(p)
}

/// Somebody who is on another list of the company already only comes onto this one, too, and gets
/// what was entered here.
pub async fn add(
    ctx: &AppContext,
    access: &CompanyAccess,
    list: &List,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    let email = read_person(Person::default(), body.clone())?.email;
    let finder = Finder::new(ctx, access.company.id).await?;
    let mut changing = Changing::begin(&ctx.db.pool, access.company.id).await?;
    let known = changing.find(&[finder.hash(&email)]).await?.pop();
    if let Some(row) = &known
        && changing.member_ids(list.id).await?.contains(&row.id)
    {
        return Err(ApiError::field(
            "email",
            "This person is on the list already.",
        ));
    }
    let (id, before) = match &known {
        Some(row) => (row.id, ctx.cipher.dec_json(&row.data)?),
        None => (Uuid::new_v4(), Person::default()),
    };
    let person = read_person(before, body)?;
    let row = PersonRow {
        id,
        email_hash: finder.hash(&person.email),
        data: ctx.cipher.enc_json(&person)?,
    };
    changing.store(&[row]).await?;
    changing.put_on(list.id, &[id]).await?;
    changing.finish().await?;
    record(ctx, Event::PersonAdded, access, list, json!({"person": id})).await;
    Ok(person.json(id))
}

/// Holds for all lists the person is on.
pub async fn change(
    ctx: &AppContext,
    access: &CompanyAccess,
    list: &List,
    id: Uuid,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    let finder = Finder::new(ctx, access.company.id).await?;
    let mut changing = Changing::begin(&ctx.db.pool, access.company.id).await?;
    let before = changing.member(list.id, id).await?;
    let before: Person = ctx
        .cipher
        .dec_json(&before.ok_or_else(ApiError::not_found)?)?;
    let person = read_person(before.clone(), body)?;
    let email_hash = finder.hash(&person.email);
    let others = changing.find(std::slice::from_ref(&email_hash)).await?;
    if others.iter().any(|r| r.id != id) {
        let message = "Somebody else in this company has this address.";
        return Err(ApiError::field("email", message));
    }
    if person != before {
        let data = ctx.cipher.enc_json(&person)?;
        changing.change(id, &email_hash, &data).await?;
        changing.finish().await?;
        record(
            ctx,
            Event::PersonUpdated,
            access,
            list,
            json!({"person": id}),
        )
        .await;
    }
    Ok(person.json(id))
}

pub async fn take_off(
    ctx: &AppContext,
    access: &CompanyAccess,
    list: &List,
    id: Uuid,
) -> Result<(), ApiError> {
    access.require(CompanyRole::Operator)?;
    let mut changing = Changing::begin(&ctx.db.pool, access.company.id).await?;
    if changing.take_off(list.id, &[id]).await? == 0 {
        return Err(ApiError::not_found());
    }
    changing.finish().await?;
    record(
        ctx,
        Event::PersonRemoved,
        access,
        list,
        json!({"person": id}),
    )
    .await;
    Ok(())
}
