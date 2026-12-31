//! Mail servers from which the campaigns of a company are sent.

mod smtp;

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use lettre::message::Mailbox;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use siphon_db::campaigns::Uses;
use siphon_db::senders::{self as db, SenderFields, SenderRow};
use uuid::Uuid;
use x509_parser::certificate::X509Certificate;
use x509_parser::prelude::FromDer;

use crate::access::{self, Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Event, Subject};
use crate::companies::Company;
use crate::headers::{self, Header};
use crate::input::{Input, NAME_MAX, normalize_host};
use crate::people::read_address;
use crate::{ApiError, AppContext, campaigns, certificates, letter};

pub(crate) use smtp::tls_problem;
pub use smtp::{Connection, SendError, connect};

/// `none` sends everything readable, the password too.
pub(crate) const ENCRYPTIONS: [&str; 3] = ["starttls", "tls", "none"];
const AUTHORITY_MAX: usize = 64 * 1024;
const TEXT_MAX: usize = 200;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct SignIn {
    username: String,
    password: String,
}

impl fmt::Debug for SignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignIn")
    }
}

#[derive(Clone, Debug)]
pub struct Sender {
    row: SenderRow,
    /// Without it nobody signs in.
    sign_in: Option<SignIn>,
}

impl Sender {
    fn open(ctx: &AppContext, row: SenderRow) -> Result<Self, ApiError> {
        let sign_in = row.fields.sign_in.as_deref();
        let sign_in = sign_in.map(|s| ctx.cipher.dec_json(s)).transpose()?;
        Ok(Self { row, sign_in })
    }

    pub fn id(&self) -> Uuid {
        self.row.id
    }

    pub fn updated(&self) -> DateTime<Utc> {
        self.row.updated
    }

    pub fn name(&self) -> &str {
        &self.row.fields.name
    }

    /// Who the emails are from.
    pub fn mailbox(&self) -> Result<Mailbox, ApiError> {
        letter::mailbox(&self.row.fields.from_name, &self.row.fields.from_address)
    }

    /// What it puts in front of its emails.
    pub fn headers(&self) -> &[Header] {
        &self.row.fields.headers
    }

    fn json(&self) -> Value {
        let f = &self.row.fields;
        json!({
            "id": self.row.id,
            "created": self.row.created,
            "updated": self.row.updated,
            "name": f.name,
            "host": f.host,
            "port": f.port,
            "encryption": f.encryption,
            "username": self.sign_in.as_ref().map_or("", |s| &s.username),
            "has_password": self.sign_in.is_some(),
            "authority": f.authority.as_deref().and_then(authority_json),
            "from_name": f.from_name,
            "from_address": f.from_address,
            "per_minute": f.per_minute,
            "headers": f.headers,
        })
    }
}

// ---- the certificate of an authority ----

pub(crate) fn authority_json(pem: &str) -> Option<Value> {
    let first = CertificateDer::from_pem_slice(pem.as_bytes()).ok()?;
    let (_, certificate) = X509Certificate::from_der(&first).ok()?;
    let subject = certificate.subject();
    let common = subject.iter_common_name().next();
    let name = common.and_then(|n| n.as_str().ok()).map(str::to_string);
    let until = certificate.validity().not_after.timestamp();
    Some(json!({
        "name": name.unwrap_or_else(|| subject.to_string()),
        "until": DateTime::from_timestamp(until, 0),
    }))
}

/// Where a password goes, and who may say that they are that server.
pub(crate) struct Server<'a> {
    pub host: &'a str,
    pub port: i32,
    pub encryption: &'a str,
    pub authority: Option<&'a str>,
}

impl Server<'_> {
    /// Whether a password that was stored for this server could get to somebody else at the new
    /// one.
    pub fn moves(&self, new: &Server<'_>) -> bool {
        (self.host, self.port) != (new.host, new.port)
            || (self.encryption != new.encryption && new.encryption == "none")
            || trusts_another(self.authority, new.authority)
    }
}

/// Whoever has the key of an authority can say that they are any server.
pub(crate) fn trusts_another(old: Option<&str>, new: Option<&str>) -> bool {
    new.is_some() && new != old
}

/// Puts the authority from a request over the stored one: a file, or `null` for none.
pub(crate) fn put_authority(input: &mut Input, given: Option<Value>, stored: &mut Option<String>) {
    let Some(given) = given else { return };
    if given.is_null() {
        *stored = None;
        return;
    }
    let file = given.as_str().and_then(|s| STANDARD.decode(s).ok());
    let read = file.ok_or_else(|| "The file cannot be read.".to_string());
    match read.and_then(|file| read_authority(&file)) {
        Ok(pem) => *stored = Some(pem),
        Err(e) => input.error("authority_file", e),
    }
}

/// The certificates in an uploaded file as PEM. Anything else in it is left out.
fn read_authority(file: &[u8]) -> Result<String, String> {
    const UNREADABLE: &str =
        "This is not a certificate. Export it as “Base-64 encoded X.509” or “DER”.";
    if file.len() > AUTHORITY_MAX {
        return Err("The file is too large for a certificate.".into());
    }
    let chain: Vec<CertificateDer<'_>> = CertificateDer::pem_slice_iter(file)
        .collect::<Result<_, _>>()
        .map_err(|_| UNREADABLE)?;
    let chain = match chain.is_empty() {
        true => vec![CertificateDer::from(file)],
        false => chain,
    };
    for der in &chain {
        let (rest, certificate) = X509Certificate::from_der(der).map_err(|_| UNREADABLE)?;
        if !rest.is_empty() {
            return Err(UNREADABLE.into());
        }
        // A server can also have made its certificate itself.
        if !certificate.is_ca() && certificate.subject() != certificate.issuer() {
            return Err(
                "This is the certificate of a server, not of an authority. Upload the \
                        one of the authority that made it."
                    .into(),
            );
        }
        let until = certificate.validity().not_after.timestamp();
        if until <= Utc::now().timestamp() {
            let day = DateTime::from_timestamp(until, 0).unwrap_or_default();
            return Err(format!(
                "The certificate ended on {}. Upload a current one.",
                day.format("%Y-%m-%d")
            ));
        }
        rustls::RootCertStore::empty()
            .add(der.clone())
            .map_err(|_| UNREADABLE)?;
    }
    Ok(chain.iter().map(|der| certificates::pem(der)).collect())
}

// ---- in the API ----

pub async fn list(ctx: &AppContext, access: &CompanyAccess) -> Result<Vec<Value>, ApiError> {
    let rows = db::list(&ctx.db.pool, access.company.id).await?;
    let json = |row| Ok(Sender::open(ctx, row)?.json());
    rows.into_iter().map(json).collect()
}

pub async fn by_id(ctx: &AppContext, id: Uuid) -> Result<Sender, ApiError> {
    let row = db::get(&ctx.db.pool, id).await?;
    Sender::open(ctx, row.ok_or_else(ApiError::not_found)?)
}

/// `None` when the company has no sender with this id.
pub async fn of_company(
    ctx: &AppContext,
    company: &Company,
    id: Uuid,
) -> Result<Option<Sender>, ApiError> {
    let row = db::get(&ctx.db.pool, id).await?;
    let row = row.filter(|row| row.company_id == company.id);
    row.map(|row| Sender::open(ctx, row)).transpose()
}

/// The sender, when the caller has anything to do with its company.
async fn reach(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
) -> Result<(Sender, CompanyAccess), ApiError> {
    let row = db::get(&ctx.db.pool, id).await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    let access = access::company(ctx, caller, row.company_id).await?;
    Ok((Sender::open(ctx, row)?, access))
}

pub async fn get(ctx: &AppContext, caller: &Caller, id: Uuid) -> Result<Value, ApiError> {
    Ok(reach(ctx, caller, id).await?.0.json())
}

/// A mail server is named or has an address in the local network.
pub(crate) fn read_host(typed: &str) -> Result<String, String> {
    match typed.parse::<std::net::IpAddr>() {
        Ok(ip) => Ok(ip.to_string()),
        Err(_) if typed.contains(|c: char| c.is_alphabetic()) => normalize_host(typed),
        Err(_) if typed.is_empty() => Err("Enter the name of the mail server.".into()),
        Err(_) => Err("This is not a valid address.".into()),
    }
}

fn server(f: &SenderFields) -> Server<'_> {
    Server {
        host: &f.host,
        port: f.port,
        encryption: &f.encryption,
        authority: f.authority.as_deref(),
    }
}

/// Puts the fields of a request over what is stored and checks the result.
fn read_fields(
    ctx: &AppContext,
    old: Option<&Sender>,
    body: Map<String, Value>,
) -> Result<SenderFields, ApiError> {
    let mut f = old.map_or_else(
        || SenderFields {
            name: String::new(),
            host: String::new(),
            port: 587,
            encryption: "starttls".into(),
            sign_in: None,
            authority: None,
            from_name: String::new(),
            from_address: String::new(),
            per_minute: 30,
            headers: Vec::new(),
        },
        |s| s.row.fields.clone(),
    );
    let before = old.and_then(|s| s.sign_in.clone());
    let mut sign_in = before.clone().unwrap_or_default();
    let password = body.get("password").cloned();
    let authority = body.get("authority_file").cloned();
    let mut input = Input::new(body);

    input.text("name", NAME_MAX, &mut f.name);
    if f.name.is_empty() {
        input.error("name", "Enter a name.");
    }
    input.text("host", TEXT_MAX, &mut f.host);
    match read_host(&f.host) {
        Ok(host) => f.host = host,
        Err(e) => input.error("host", e),
    }
    for (field, range, target) in [
        ("port", 1..=65535, &mut f.port),
        ("per_minute", 1..=1000, &mut f.per_minute),
    ] {
        let mut number = Some(*target);
        input.number(field, range, &mut number);
        match number {
            Some(n) => *target = n,
            None => input.error(field, "Enter a number."),
        }
    }
    input.text("encryption", 20, &mut f.encryption);
    if !ENCRYPTIONS.contains(&f.encryption.as_str()) {
        let known = ENCRYPTIONS.join(", ");
        input.error("encryption", format!("Choose one of: {known}."));
    }
    input.text("from_name", TEXT_MAX, &mut f.from_name);
    input.text("from_address", 254, &mut f.from_address);
    match read_address(&f.from_address) {
        Ok(address) => f.from_address = address,
        Err(e) => input.error("from_address", e),
    }

    headers::read(&mut input, &mut f.headers);

    put_authority(&mut input, authority, &mut f.authority);
    input.text("username", TEXT_MAX, &mut sign_in.username);
    // Whoever changes the server could otherwise have the password sent to their own.
    let stored = old.map(|s| &s.row.fields).filter(|_| before.is_some());
    let moved = stored.is_some_and(|o| server(o).moves(&server(&f)));
    match password {
        // Taken as it is: a password can start with a space.
        Some(Value::String(p)) if p.len() > 1000 || p.contains(char::is_control) => {
            input.error("password", "This cannot be a password.");
        }
        Some(Value::String(p)) => sign_in.password = p,
        None if !moved => {}
        _ => sign_in.password.clear(),
    }
    if sign_in.username.is_empty() {
        f.sign_in = None;
    } else if sign_in.password.is_empty() {
        let message = match moved {
            true => "Enter the password again, because the server changes.",
            false => "Enter the password.",
        };
        input.error("password", message);
    } else if before.as_ref() != Some(&sign_in) {
        f.sign_in = Some(ctx.cipher.enc_json(&sign_in)?);
    }

    input.finish()?;
    Ok(f)
}

async fn record(
    ctx: &AppContext,
    event: Event,
    access: &CompanyAccess,
    sender: &Sender,
    mut details: Value,
) {
    details["company"] = json!(access.company.name());
    details["company_id"] = json!(access.company.id);
    audit::record(
        ctx,
        event,
        Some(&access.caller.user),
        Some(Subject::new("sender", sender.id(), &sender.row.fields.name)),
        details,
    )
    .await;
}

pub async fn create(
    ctx: &AppContext,
    access: &CompanyAccess,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    let fields = read_fields(ctx, None, body)?;
    let row = db::insert(&ctx.db.pool, access.company.id, &fields).await?;
    let sender = Sender::open(ctx, row)?;
    let details = json!({"host": fields.host, "encryption": fields.encryption});
    record(ctx, Event::SenderCreated, access, &sender, details).await;
    Ok(sender.json())
}

fn texts(headers: &[Header]) -> String {
    let texts: Vec<String> = headers.iter().map(headers::text).collect();
    texts.join("; ")
}

/// What the audit log keeps: of the password only that it changed.
fn changes(old: &SenderFields, new: &SenderFields) -> Value {
    let mut changes = audit::changes([
        ("name", old.name.clone(), new.name.clone()),
        ("host", old.host.clone(), new.host.clone()),
        ("port", old.port.to_string(), new.port.to_string()),
        ("encryption", old.encryption.clone(), new.encryption.clone()),
        ("from_name", old.from_name.clone(), new.from_name.clone()),
        (
            "from_address",
            old.from_address.clone(),
            new.from_address.clone(),
        ),
        (
            "per_minute",
            old.per_minute.to_string(),
            new.per_minute.to_string(),
        ),
        ("headers", texts(&old.headers), texts(&new.headers)),
    ]);
    if let Some(names) = changes["changed"].as_array_mut() {
        names.extend((old.sign_in != new.sign_in).then(|| json!("sign_in")));
        names.extend((old.authority != new.authority).then(|| json!("authority")));
    }
    changes
}

pub async fn update(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    let (old, access) = reach(ctx, caller, id).await?;
    access.require(CompanyRole::Operator)?;
    let fields = read_fields(ctx, Some(&old), body)?;
    let row = db::save(&ctx.db.pool, id, &fields).await?;
    let sender = Sender::open(ctx, row.ok_or_else(ApiError::not_found)?)?;
    let details = changes(&old.row.fields, &fields);
    if details["changed"] != json!([]) {
        siphon_db::sending::try_again(&ctx.db.pool, id).await?;
        record(ctx, Event::SenderUpdated, &access, &sender, details).await;
    }
    Ok(sender.json())
}

pub async fn delete(ctx: &AppContext, caller: &Caller, id: Uuid) -> Result<(), ApiError> {
    let (sender, access) = reach(ctx, caller, id).await?;
    access.require(CompanyRole::Operator)?;
    let gone = match db::delete(&ctx.db.pool, id).await {
        Err(e) if e.is_check_violation() => {
            campaigns::make_way(ctx, &access, Uses::Sender(id), e).await?;
            db::delete(&ctx.db.pool, id).await?
        }
        gone => gone?,
    };
    if gone {
        record(ctx, Event::SenderDeleted, &access, &sender, json!({})).await;
    }
    Ok(())
}

/// Connects and signs in without sending anything. Returns what the server said to it.
pub async fn attempt(ctx: &AppContext, sender: &Sender) -> Result<&'static str, SendError> {
    connect(ctx, sender).await?.close().await;
    Ok(match sender.sign_in {
        Some(_) => "The mail server accepts the sign-in.",
        None => "The mail server answers. Nobody signs in there.",
    })
}

/// The same for operators who set it up.
pub async fn check(ctx: &AppContext, caller: &Caller, id: Uuid) -> Result<Value, ApiError> {
    let (sender, access) = reach(ctx, caller, id).await?;
    access.require(CompanyRole::Operator)?;
    Ok(match attempt(ctx, &sender).await {
        Ok(message) => json!({"ok": true, "message": message}),
        Err(e) => json!({"ok": false, "message": e.to_string()}),
    })
}
