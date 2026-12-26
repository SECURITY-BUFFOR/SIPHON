//! The mailbox of a company in which it collects suspicious emails: setting it up and trying it.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{Days, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use siphon_db::mailboxes::{self as db, MailboxFields, MailboxRow};
use tokio::time::{Instant, timeout, timeout_at};
use uuid::Uuid;

use super::imap::{Inbox, Place, Trouble};
use super::recognise::{Known, Who};
use super::{microsoft, worker};
use crate::access::{self, Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Event, Subject};
use crate::input::Input;
use crate::people::read_address;
use crate::senders::{ENCRYPTIONS, authority_json, read_authority, read_host};
use crate::{ApiError, AppContext, engagements};

const TEXT_MAX: usize = 200;
const SECRET_MAX: usize = 1000;
/// A check looks at the last emails, as long as somebody likes to wait.
const CHECK_DAYS: Days = Days::new(7);
const CHECK_EMAILS: usize = 200;
const CHECK_TIME: Duration = Duration::from_secs(20);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum SignIn {
    Password {
        username: String,
        password: String,
    },
    /// At Microsoft 365.
    App {
        tenant: String,
        app: String,
        secret: String,
    },
}

impl SignIn {
    /// Together with the server it decides which mailbox opens.
    fn who(&self) -> [&str; 2] {
        match self {
            Self::Password { username, .. } => [username, ""],
            Self::App { tenant, app, .. } => [tenant, app],
        }
    }
}

impl fmt::Debug for SignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignIn")
    }
}

pub(super) struct Mailbox {
    pub row: MailboxRow,
    sign_in: SignIn,
}

impl Mailbox {
    pub fn new(ctx: &AppContext, row: MailboxRow) -> Result<Self, ApiError> {
        let sign_in = ctx.cipher.dec_json(&row.fields.sign_in)?;
        Ok(Self { row, sign_in })
    }

    pub fn address(&self) -> &str {
        &self.row.fields.address
    }

    /// Signs in and opens the folder. Returns also the number that the folder has now.
    pub async fn open(&self, ctx: &AppContext) -> Result<(Inbox, i64), Trouble> {
        let f = &self.row.fields;
        let patience = ctx.settings.email.timeout;
        let mut place = Place {
            host: &f.host,
            port: u16::try_from(f.port).unwrap_or_default(),
            encryption: &f.encryption,
            authority: f.authority.as_deref(),
            patience,
        };
        let mut inbox = match &self.sign_in {
            SignIn::Password { username, password } => {
                let mut inbox = Inbox::connect(place).await?;
                inbox.sign_in(username, password).await?;
                inbox
            }
            SignIn::App {
                tenant,
                app,
                secret,
            } => {
                let own = place.authority;
                let token = microsoft::token(ctx, tenant, app, secret, own, patience).await?;
                (place.host, place.port) = (
                    &ctx.settings.microsoft.mail.0,
                    ctx.settings.microsoft.mail.1,
                );
                place.encryption = "tls";
                let mut inbox = Inbox::connect(place).await?;
                if !inbox.sign_in_with(&f.address, &token).await? {
                    return Err(Trouble::Wrong(format!(
                        "Microsoft 365 does not let the app into the mailbox {}. The client's \
                         administrator has to give it the permission IMAP.AccessAsApp and, in \
                         Exchange, access to this mailbox (New-ServicePrincipal and \
                         Add-MailboxPermission).",
                        f.address
                    )));
                }
                inbox
            }
        };
        let number = inbox.open(&f.folder).await.map_err(|e| match e {
            // It can take the sign-in and still not let the app into the mailbox.
            Trouble::Wrong(_) if f.kind == "microsoft" => Trouble::Wrong(format!(
                "Microsoft 365 does not open the folder “{}” of {}. Check its name. If it is \
                 right, the client's administrator has to give the app access to this mailbox in \
                 Exchange (New-ServicePrincipal and Add-MailboxPermission).",
                f.folder, f.address
            )),
            e => e,
        })?;
        Ok((inbox, number))
    }

    async fn json(&self, ctx: &AppContext) -> Result<Value, ApiError> {
        let (row, f) = (&self.row, &self.row.fields);
        let mut v = json!({
            "address": f.address,
            "kind": f.kind,
            "folder": f.folder,
            "authority": f.authority.as_deref().and_then(authority_json),
            "read_at": row.read_at,
            "left_out": row.left_out,
            "problem": problem(ctx, row)?,
            "found": db::found(&ctx.db.pool, row.company_id).await?,
            "reads": !worker::watched(ctx, row.company_id).await?.is_empty(),
        });
        let more = match &self.sign_in {
            SignIn::Password { username, .. } => json!({
                "host": f.host,
                "port": f.port,
                "encryption": f.encryption,
                "username": username,
                "has_password": true,
            }),
            SignIn::App { tenant, app, .. } => {
                json!({"tenant": tenant, "app": app, "has_secret": true})
            }
        };
        if let (Some(v), Value::Object(more)) = (v.as_object_mut(), more) {
            v.extend(more);
        }
        Ok(v)
    }
}

fn problem(ctx: &AppContext, row: &MailboxRow) -> Result<Value, ApiError> {
    let Some((text, since)) = row.problem.as_ref().zip(row.problem_since) else {
        return Ok(Value::Null);
    };
    Ok(json!({"text": ctx.cipher.dec_str(text)?, "since": since}))
}

// ---- in the API ----

async fn stored(ctx: &AppContext, company: Uuid) -> Result<Option<Mailbox>, ApiError> {
    let row = db::get(&ctx.db.pool, company).await?;
    row.map(|row| Mailbox::new(ctx, row)).transpose()
}

/// `null` without one.
pub async fn get(ctx: &AppContext, access: &CompanyAccess) -> Result<Value, ApiError> {
    match stored(ctx, access.company.id).await? {
        Some(mailbox) => mailbox.json(ctx).await,
        None => Ok(Value::Null),
    }
}

/// A password or secret from a request: `None` when there is none.
fn read_secret(input: &mut Input, field: &str, given: Option<Value>) -> Option<String> {
    match given? {
        Value::String(s) if s.len() > SECRET_MAX || s.contains(char::is_control) => {
            input.error(field, "This cannot be right. Copy it once more.");
            None
        }
        Value::String(s) => Some(s).filter(|s| !s.is_empty()),
        _ => None,
    }
}

fn read_password(
    input: &mut Input,
    f: &mut MailboxFields,
    old: Option<&Mailbox>,
    given: Option<Value>,
) -> Option<SignIn> {
    input.text("host", TEXT_MAX, &mut f.host);
    match read_host(&f.host) {
        Ok(host) => f.host = host,
        Err(e) => input.error("host", e),
    }
    let mut port = Some(f.port);
    input.number("port", 1..=65535, &mut port);
    match port {
        Some(port) => f.port = port,
        None => input.error("port", "Enter a number."),
    }
    input.text("encryption", 20, &mut f.encryption);
    if !ENCRYPTIONS.contains(&f.encryption.as_str()) {
        let known = ENCRYPTIONS.join(", ");
        input.error("encryption", format!("Choose one of: {known}."));
    }
    let before = old.and_then(|o| match &o.sign_in {
        SignIn::Password { username, password } => Some((&o.row.fields, username, password)),
        SignIn::App { .. } => None,
    });
    let mut username = before.map(|(_, u, _)| u.clone()).unwrap_or_default();
    input.text("username", TEXT_MAX, &mut username);
    if username.is_empty() {
        username.clone_from(&f.address);
    }
    let password = read_secret(input, "password", given).or_else(|| {
        let (of, _, password) = before?;
        // Whoever changes the server could otherwise have the password sent to their own.
        let moved = of.host != f.host || (of.encryption != f.encryption && f.encryption == "none");
        if moved {
            let text = "Enter the password again, because the server changes.";
            input.error("password", text);
        }
        Some(password.clone())
    });
    if password.is_none() {
        input.error("password", "Enter the password.");
    }
    Some(SignIn::Password {
        username,
        password: password?,
    })
}

fn read_app(
    input: &mut Input,
    f: &mut MailboxFields,
    old: Option<&Mailbox>,
    given: Option<Value>,
) -> Option<SignIn> {
    (f.host, f.port, f.encryption) = (String::new(), 993, "tls".into());
    let before = old.and_then(|o| match &o.sign_in {
        SignIn::App {
            tenant,
            app,
            secret,
        } => Some((tenant, app, secret)),
        SignIn::Password { .. } => None,
    });
    let mut tenant = before.map(|b| b.0.clone()).unwrap_or_default();
    input.text("tenant", TEXT_MAX, &mut tenant);
    // It becomes part of an address.
    let fine = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
    if !tenant.starts_with(|c: char| c.is_ascii_alphanumeric()) || !tenant.chars().all(fine) {
        let text = "Enter the ID of the tenant, or one of its domains.";
        input.error("tenant", text);
    }
    let mut app = before.map(|b| b.1.clone()).unwrap_or_default();
    input.text("app", TEXT_MAX, &mut app);
    if app.parse::<Uuid>().is_err() {
        input.error("app", "Enter the “Application (client) ID”.");
    }
    let stored = before.filter(|b| *b.1 == app).map(|b| b.2.clone());
    let secret = read_secret(input, "secret", given).or(stored);
    match &secret {
        None => input.error("secret", "Enter the secret of the app."),
        Some(s) if s.parse::<Uuid>().is_ok() => {
            let text = "This is the ID of the secret. Enter its “Value”. It is shown only once, \
                        right after the secret was made.";
            input.error("secret", text);
        }
        Some(_) => {}
    }
    Some(SignIn::App {
        tenant,
        app,
        secret: secret?,
    })
}

/// Puts the fields of a request over what is stored and checks the result.
fn read_fields(
    ctx: &AppContext,
    old: Option<&Mailbox>,
    body: Map<String, Value>,
) -> Result<MailboxFields, ApiError> {
    let mut f = old.map_or_else(
        || MailboxFields {
            address: String::new(),
            kind: "imap".into(),
            host: String::new(),
            port: 993,
            encryption: "tls".into(),
            sign_in: Vec::new(),
            authority: None,
            folder: "INBOX".into(),
        },
        |o| o.row.fields.clone(),
    );
    let (password, secret) = (body.get("password").cloned(), body.get("secret").cloned());
    let authority = body.get("authority_file").cloned();
    let mut input = Input::new(body);
    input.text("address", 254, &mut f.address);
    match read_address(&f.address) {
        Ok(address) => f.address = address,
        Err(e) => input.error("address", e),
    }
    input.text("folder", TEXT_MAX, &mut f.folder);
    if f.folder.is_empty() || f.folder.contains(char::is_control) {
        input.error("folder", "Enter the name of the folder, for example INBOX.");
    }
    let before = f.kind.clone();
    input.text("kind", 20, &mut f.kind);
    if f.kind != before {
        // It was for another server.
        f.authority = None;
    }
    let sign_in = match f.kind.as_str() {
        "imap" => read_password(&mut input, &mut f, old, password),
        "microsoft" => read_app(&mut input, &mut f, old, secret),
        _ => {
            input.error("kind", "Choose one of: imap, microsoft.");
            None
        }
    };
    match authority {
        None => {}
        Some(Value::Null) => f.authority = None,
        Some(v) => {
            let file = v.as_str().and_then(|s| STANDARD.decode(s).ok());
            let read = file.ok_or_else(|| "The file cannot be read.".to_string());
            match read.and_then(|file| read_authority(&file)) {
                Ok(pem) => f.authority = Some(pem),
                Err(e) => input.error("authority_file", e),
            }
        }
    }
    input.finish()?;
    let sign_in = sign_in.ok_or_else(|| ApiError::field("kind", "Enter how to sign in."))?;
    if old.is_none_or(|o| o.sign_in != sign_in) {
        f.sign_in = ctx.cipher.enc_json(&sign_in)?;
    }
    Ok(f)
}

/// What the audit log keeps: of password and secret only that they changed.
fn changes(old: Option<&MailboxFields>, new: &MailboxFields) -> Value {
    let shown = |f: &MailboxFields| {
        [
            ("address", f.address.clone()),
            ("kind", f.kind.clone()),
            ("host", f.host.clone()),
            ("port", f.port.to_string()),
            ("encryption", f.encryption.clone()),
            ("folder", f.folder.clone()),
        ]
    };
    let before = old.map(shown).unwrap_or_default();
    let fields = before.into_iter().zip(shown(new));
    let mut changes = audit::changes(fields.map(|((_, old), (name, new))| (name, old, new)));
    if let Some(names) = changes["changed"].as_array_mut() {
        let sign_in = old.is_none_or(|o| o.sign_in != new.sign_in);
        names.extend(sign_in.then(|| json!("sign_in")));
        let authority = old.and_then(|o| o.authority.as_ref()) != new.authority.as_ref();
        names.extend(authority.then(|| json!("authority")));
    }
    changes
}

async fn record(
    ctx: &AppContext,
    event: Event,
    access: &CompanyAccess,
    address: &str,
    mut more: Value,
) {
    let company = &access.company;
    more["company"] = json!(company.name());
    more["company_id"] = json!(company.id);
    let subject = Some(Subject::new("mailbox", company.id, address));
    audit::record(ctx, event, Some(&access.caller.user), subject, more).await;
}

/// Sets up the mailbox of a company or changes it.
pub async fn put(
    ctx: &AppContext,
    access: &CompanyAccess,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    let company = access.company.id;
    let old = stored(ctx, company).await?;
    let new = read_fields(ctx, old.as_ref(), body)?;
    let before = old.as_ref().map(|o| &o.row.fields);
    if before == Some(&new) {
        return get(ctx, access).await;
    }
    let place = |f: &MailboxFields| {
        let f = f.clone();
        (f.address, f.kind, f.host, f.port, f.folder)
    };
    let sign_in: SignIn = ctx.cipher.dec_json(&new.sign_in)?;
    // Its emails have other numbers, although the folder can have the same one.
    let another = old
        .as_ref()
        .is_some_and(|o| place(&o.row.fields) != place(&new) || o.sign_in.who() != sign_in.who());
    let row = db::save(&ctx.db.pool, company, &new, another).await?;
    let more = changes(before, &new);
    record(ctx, Event::MailboxUpdated, access, &new.address, more).await;
    Mailbox::new(ctx, row)?.json(ctx).await
}

/// SIPHON forgets the mailbox. The reports that were found stay.
pub async fn delete(ctx: &AppContext, access: &CompanyAccess) -> Result<(), ApiError> {
    access.require(CompanyRole::Operator)?;
    let company = access.company.id;
    let row = db::get(&ctx.db.pool, company).await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    if db::delete(&ctx.db.pool, company).await? {
        let address = &row.fields.address;
        record(ctx, Event::MailboxDeleted, access, address, json!({})).await;
    }
    Ok(())
}

/// What a check saw.
#[derive(Default)]
struct Seen {
    emails: usize,
    tests: usize,
    people: BTreeSet<Who>,
}

async fn try_out(ctx: &AppContext, mailbox: &Mailbox) -> Result<Result<Seen, Trouble>, ApiError> {
    let company = mailbox.row.company_id;
    // The test emails of drafts, too: it is set up before a campaign starts.
    let all = siphon_db::campaigns::not_over(&ctx.db.pool, company).await?;
    let ids: Vec<Uuid> = all.iter().map(|c| c.engagement_id).collect();
    let engagements = engagements::by_id(ctx, &ids).await?;
    let all: Vec<_> = all
        .into_iter()
        .filter_map(|c| engagements.get(&c.engagement_id).cloned().map(|e| (c, e)))
        .collect();
    let known = Arc::new(Known::of(ctx, &all, Some(mailbox.address())).await?);
    let opening = async {
        let (mut inbox, _) = mailbox.open(ctx).await?;
        let today = Utc::now().date_naive();
        let since = today.checked_sub_days(CHECK_DAYS).unwrap_or(today);
        let last = inbox.after(0, since).await?;
        Ok((inbox, last))
    };
    let slow = |_| Trouble::Away("The mail server takes too long for an answer.".into());
    let opened = timeout(CHECK_TIME, opening).await.map_err(slow);
    let (mut inbox, last) = match opened.and_then(|o| o) {
        Ok(opened) => opened,
        Err(trouble) => return Ok(Err(trouble)),
    };
    let mut seen = Seen::default();
    let until = Instant::now() + CHECK_TIME;
    for number in last.into_iter().rev().take(CHECK_EMAILS) {
        // What was seen until then is an answer, too.
        let Ok(email) = timeout_at(until, inbox.email(number)).await else {
            return Ok(Ok(seen));
        };
        let email = match email {
            Ok(Some(email)) => email,
            Ok(None) => continue,
            Err(trouble) => return Ok(Err(trouble)),
        };
        let found = worker::look(&known, email.data).await;
        seen.emails += 1;
        seen.tests += usize::from(found.tests > 0);
        seen.people.extend(found.people);
    }
    inbox.close().await;
    Ok(Ok(seen))
}

/// Signs in and looks at the last emails, for operators who set it up. Enters nothing.
pub async fn check(ctx: &AppContext, caller: &Caller, company: Uuid) -> Result<Value, ApiError> {
    let access = access::company(ctx, caller, company).await?;
    access.require(CompanyRole::Operator)?;
    let mailbox = stored(ctx, company).await?;
    let mailbox = mailbox.ok_or_else(ApiError::not_found)?;
    Ok(match try_out(ctx, &mailbox).await? {
        Ok(seen) => {
            // What is in there counts without a wait, if it does.
            db::worked(&ctx.db.pool, &mailbox.row).await?;
            let emails = match seen.emails {
                0 => "There are no emails from the last 7 days in it.".into(),
                1 => "SIPHON looked at 1 email from the last 7 days.".into(),
                n => format!("SIPHON looked at {n} emails from the last 7 days."),
            };
            json!({
                "ok": true,
                "message": format!("The mailbox can be read. {emails}"),
                "found": seen.people.len(),
                "tests": seen.tests,
            })
        }
        Err(trouble) => {
            json!({"ok": false, "message": trouble.to_string(), "found": 0, "tests": 0})
        }
    })
}
