//! Audit log: security-relevant actions, who took them and what they concerned.
//!
//! Every entry has an event code of the form `<area>.<object>[.<action>]` (see [`Event`]), the
//! acting user (none for anonymous or automatic actions), an optional subject (such as the
//! account concerned) and a JSON object with details. The actor's
//! and subject's names and the details are stored sealed, so the log stays readable after the
//! user or object is gone.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use siphon_db::Cipher;
use siphon_db::audit::{EventFilter, NewEntry};
use siphon_db::sqlx::PgConnection;

use crate::pagination::{Page, PageRequest};
use crate::users::{User, UserService};
use crate::{ApiError, AppContext};

/// Details of a change of some fields: `{"changed": [names], "old": {…}, "new": {…}}`, with only
/// those that differ.
pub fn changes<'a>(fields: impl IntoIterator<Item = (&'a str, String, String)>) -> Value {
    let (mut names, mut old, mut new) = (Vec::new(), Map::new(), Map::new());
    for (name, before, after) in fields {
        if before != after {
            names.push(name);
            old.insert(name.into(), before.into());
            new.insert(name.into(), after.into());
        }
    }
    json!({"changed": names, "old": old, "new": new})
}

macro_rules! events {
    ($($variant:ident => $code:literal, $label:literal;)*) => {
        /// Everything the audit log records.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Event {
            $($variant,)*
        }

        impl Event {
            /// All events, grouped by area.
            pub const ALL: &'static [Event] = &[$(Event::$variant,)*];

            /// The stored and published code.
            pub fn code(self) -> &'static str {
                match self {
                    $(Event::$variant => $code,)*
                }
            }

            /// A short English description (used in server logs).
            pub fn label(self) -> &'static str {
                match self {
                    $(Event::$variant => $label,)*
                }
            }
        }
    };
}

events! {
    // Signing in and sessions.
    SignInSucceeded => "auth.sign_in.succeeded", "Signed in";
    SignInFailed => "auth.sign_in.failed", "Sign-in failed";
    SignedOut => "auth.sign_out", "Signed out";
    AdminModeOn => "auth.admin_mode.on", "Administrator mode switched on";
    AdminModeOff => "auth.admin_mode.off", "Administrator mode switched off";
    // Credentials of one account.
    PasswordChanged => "account.password.changed", "Password changed";
    PasswordResetRequested => "account.password.reset_requested", "Password reset requested";
    MfaMethodAdded => "account.mfa.added", "Second factor added";
    MfaMethodRemoved => "account.mfa.removed", "Second factor removed";
    ApiTokenCreated => "account.api_token.created", "API token created";
    ApiTokenRevoked => "account.api_token.revoked", "API token revoked";
    IdentityLinked => "account.identity.linked", "Sign-in identity linked";
    IdentityUnlinked => "account.identity.unlinked", "Sign-in identity unlinked";
    // User administration.
    UserCreated => "user.created", "User created";
    UserUpdated => "user.updated", "User updated";
    UserRolesChanged => "user.roles.changed", "User roles changed";
    UserDeleted => "user.deleted", "User deleted";
    AxiomConnected => "user.axiom_connected", "Account connected with AXIOM";
    AxiomDisconnected => "user.axiom_disconnected", "Account disconnected from AXIOM";
    // Companies.
    CompanyCreated => "company.created", "Company created";
    CompanyUpdated => "company.updated", "Company updated";
    CompanyDeleted => "company.deleted", "Company deleted";
    CompanyMemberChanged => "company.member.changed", "Company roles changed";
    CompanyResultsExported => "company.results_exported", "Results of several campaigns saved as a file";
    CompanyPasswordsExported => "company.passwords_exported", "Results of several campaigns with whole passwords saved as a file";
    ServiceCreated => "service.created", "Service created";
    ServiceUpdated => "service.updated", "Service updated";
    ServiceDeleted => "service.deleted", "Service deleted";
    // Scenarios and their pages.
    ScenarioCreated => "scenario.created", "Scenario created";
    ScenarioUpdated => "scenario.updated", "Scenario updated";
    ScenarioCopied => "scenario.copied", "Scenario copied";
    ScenarioExported => "scenario.exported", "Scenario saved as a file";
    ScenarioImported => "scenario.imported", "Scenario made from a file";
    ScenarioDeleted => "scenario.deleted", "Scenario deleted";
    EmailCreated => "scenario.email.created", "Email of a scenario created";
    EmailImported => "scenario.email.imported", "Email of a scenario imported";
    EmailUpdated => "scenario.email.updated", "Email of a scenario updated";
    PageCreated => "page.created", "Page created";
    PageImported => "page.imported", "Page imported";
    PageUpdated => "page.updated", "Page updated";
    PageDeleted => "page.deleted", "Page deleted";
    // Parts of pages and emails that somebody keeps.
    BlockCreated => "block.created", "Block kept";
    BlockUpdated => "block.updated", "Block renamed";
    BlockDeleted => "block.deleted", "Block removed";
    // Lists of people who get emails.
    ListCreated => "list.created", "List of people created";
    ListUpdated => "list.updated", "List of people renamed";
    ListDeleted => "list.deleted", "List of people deleted";
    PeopleImported => "list.imported", "People imported";
    ListExported => "list.exported", "List of people saved as a file";
    PersonAdded => "list.person.added", "Person added to a list";
    PersonUpdated => "list.person.updated", "Person changed";
    PersonRemoved => "list.person.removed", "Person taken off a list";
    // Mail servers from which campaigns are sent.
    SenderCreated => "sender.created", "Sender created";
    SenderUpdated => "sender.updated", "Sender updated";
    SenderDeleted => "sender.deleted", "Sender deleted";
    MailboxUpdated => "mailbox.updated", "Mailbox for reported emails set up or changed";
    MailboxDeleted => "mailbox.deleted", "Mailbox for reported emails removed";
    // Campaigns.
    CampaignCreated => "campaign.created", "Campaign created";
    CampaignUpdated => "campaign.updated", "Campaign updated";
    CampaignDeleted => "campaign.deleted", "Campaign deleted";
    CampaignStarted => "campaign.started", "Campaign started";
    CampaignPaused => "campaign.paused", "Campaign paused";
    CampaignContinued => "campaign.continued", "Campaign continued";
    CampaignEnded => "campaign.ended", "Campaign ended";
    CampaignAnswers => "campaign.answers", "Answers arrived";
    CampaignSendAgain => "campaign.send_again", "Email of a campaign sent again";
    CampaignAddressRefused => "campaign.address_refused", "Address outside of the engagement refused";
    CampaignTestEmail => "campaign.test_email", "Test email of a campaign sent";
    CampaignReported => "campaign.reported", "Report of an email entered";
    CampaignReportsEntered => "campaign.reports_entered", "Reports of emails entered from files";
    CampaignReportsFound => "campaign.reports_found", "Reports of emails found in the mailbox";
    CampaignNotReported => "campaign.not_reported", "Report of an email taken back";
    CampaignExported => "campaign.exported", "Results saved as a file";
    CampaignPasswordsExported => "campaign.passwords_exported", "Results with whole passwords saved as a file";
    // Which passwords were real.
    ReviewPasswordShown => "review.password_shown", "Password shown";
    ReviewVerdict => "review.verdict", "Verdict about a password";
    ReviewNote => "review.note", "Note about a password";
    ReviewClosed => "review.closed", "Review closed";
    ReviewReopened => "review.reopened", "Review opened again";
    // Engagements.
    EngagementCreated => "engagement.created", "Engagement created";
    EngagementUpdated => "engagement.updated", "Engagement updated";
    ScopeChanged => "engagement.scope.changed", "Scope changed";
    VisitorsChanged => "engagement.visitors.changed", "Allowed visitors changed";
    MarkChanged => "engagement.mark.changed", "Engagement header changed";
    AuthorizationAdded => "engagement.authorization.added", "Authorization added";
    AuthorizationRemoved => "engagement.authorization.removed", "Authorization removed";
    EngagementStopped => "engagement.stopped", "Engagement stopped";
    EngagementResumed => "engagement.resumed", "Engagement resumed";
    EngagementDeleted => "engagement.deleted", "Engagement deleted";
    FindingCreated => "engagement.finding_created", "Finding created in AXIOM";
    // Agents.
    AgentCreated => "agent.created", "Agent created";
    AgentEnrolled => "agent.enrolled", "Agent set up";
    AgentUpdated => "agent.updated", "Agent updated";
    AgentRemoved => "agent.removed", "Agent removed";
    // Web addresses.
    AddressCreated => "address.created", "Web address added";
    AddressUpdated => "address.updated", "Web address changed";
    AddressDeleted => "address.deleted", "Web address removed";
    AddressTestEmail => "address.test_email", "Test email sent";
    AddressCertificateChanged => "address.certificate.changed", "Certificate changed";
    // Backups.
    BackupCreated => "backup.created", "Backup created";
    BackupRestored => "backup.restored", "Backup restored";
    // Country data.
    CountriesUploaded => "countries.uploaded", "Country data uploaded";
    CountriesReset => "countries.reset", "Back to the built-in country data";
    // Settings of the installation.
    SettingsChanged => "settings.changed", "Settings changed";
}

impl Event {
    pub fn from_code(code: &str) -> Option<Event> {
        Event::ALL.iter().copied().find(|e| e.code() == code)
    }

    /// The first part of the code (`auth`, `account`, `user`, ...).
    pub fn area(self) -> &'static str {
        self.code().split('.').next().unwrap_or_default()
    }

    /// True when `area` is the area of at least one event.
    pub fn is_area(area: &str) -> bool {
        Event::ALL.iter().any(|e| e.area() == area)
    }
}

/// What an entry is about.
#[derive(Clone, Debug)]
pub struct Subject {
    pub kind: &'static str,
    pub id: Uuid,
    pub name: String,
}

impl Subject {
    pub fn new(kind: &'static str, id: Uuid, name: impl Into<String>) -> Self {
        Subject {
            kind,
            id,
            name: name.into(),
        }
    }

    pub fn user(user: &User) -> Self {
        Self::new("user", user.id, user.username.clone())
    }
}

/// Writes one entry. Failures are logged and otherwise ignored: the action itself has
/// already happened and must not be reported as failed because of its log entry.
pub async fn record(
    ctx: &AppContext,
    event: Event,
    actor: Option<&User>,
    subject: Option<Subject>,
    details: Value,
) {
    if let Err(e) = write(ctx, event, actor, subject, details).await {
        tracing::error!("audit entry {} not written: {e}", event.code());
    }
}

/// Writes one entry, and fails when it cannot be written. For actions that must not happen
/// unrecorded: call it first, and act only when it succeeded.
pub async fn record_required(
    ctx: &AppContext,
    event: Event,
    actor: Option<&User>,
    subject: Option<Subject>,
    details: Value,
) -> Result<(), ApiError> {
    Ok(write(ctx, event, actor, subject, details).await?)
}

async fn write(
    ctx: &AppContext,
    event: Event,
    actor: Option<&User>,
    subject: Option<Subject>,
    details: Value,
) -> siphon_db::DbResult<()> {
    let entry = Entry::new(ctx, event, actor, subject, &details)?;
    siphon_db::audit::append(&ctx.db.pool, entry.row()).await?;
    Ok(())
}

/// An entry that is ready to be written, for changes that write it in their own transaction.
pub(crate) struct Entry {
    event: Event,
    actor: Option<Uuid>,
    subject: Option<Subject>,
    sealed: Vec<u8>,
}

impl Entry {
    pub fn new(
        ctx: &AppContext,
        event: Event,
        actor: Option<&User>,
        subject: Option<Subject>,
        details: &Value,
    ) -> siphon_db::DbResult<Self> {
        tracing::info!(
            target: "siphon::audit",
            event = event.code(),
            actor = actor.map(|u| u.username.as_str()).unwrap_or("-"),
            subject = subject.as_ref().map(|s| s.name.as_str()).unwrap_or("-"),
            "{}",
            event.label()
        );
        let envelope = json!({
            "actor_name": actor.map(|u| u.username.clone()),
            "subject_name": subject.as_ref().map(|s| s.name.clone()),
            "details": details,
        });
        Ok(Self {
            event,
            actor: actor.map(|u| u.id),
            subject,
            sealed: ctx.cipher.enc_json(&envelope)?,
        })
    }

    pub fn row(&self) -> NewEntry<'_> {
        NewEntry {
            event: self.event.code(),
            actor_id: self.actor,
            subject_type: self.subject.as_ref().map(|s| s.kind),
            subject_id: self.subject.as_ref().map(|s| s.id),
            details: &self.sealed,
        }
    }
}

/// The details of all entries of one event, the oldest first.
pub(crate) async fn details_of(
    db: &mut PgConnection,
    cipher: &Cipher,
    event: Event,
) -> Result<Vec<Value>, ApiError> {
    const PAGE: i64 = 1000;
    let (mut all, mut last) = (Vec::new(), 0);
    loop {
        let rows = siphon_db::audit::of_event(&mut *db, event.code(), last, PAGE).await?;
        let Some(newest) = rows.last() else {
            return Ok(all);
        };
        last = newest.seq;
        for row in &rows {
            let mut envelope: Value = cipher.dec_json(&row.details)?;
            all.push(envelope["details"].take());
        }
    }
}

/// Like [`record`], for callers that only know the acting user's id.
pub async fn record_by_id(
    ctx: &AppContext,
    event: Event,
    actor: Option<Uuid>,
    subject: Option<Subject>,
    details: Value,
) {
    let user = match actor {
        Some(id) => UserService::get(ctx, id).await.ok().flatten(),
        None => None,
    };
    record(ctx, event, user.as_ref(), subject, details).await;
}

/// Entries, newest first. `filter` is an event code or an area (`user`, `auth`, ...).
pub async fn list(
    ctx: &AppContext,
    filter: Option<&str>,
    page: PageRequest,
) -> Result<Page<Value>, ApiError> {
    let filter = match filter.map(str::trim).filter(|f| !f.is_empty()) {
        None => EventFilter::All,
        Some(f) if Event::from_code(f).is_some() => EventFilter::Code(f),
        Some(f) if Event::is_area(f) => EventFilter::Area(f),
        Some(_) => {
            return Err(ApiError::field("type", "Not a known audit event or area."));
        }
    };
    let rows = siphon_db::audit::list(&ctx.db.pool, filter, page.offset, page.limit).await?;
    let rows = page.finish(rows);
    let mut actor_ids: Vec<Uuid> = rows.items.iter().filter_map(|r| r.actor_id).collect();
    actor_ids.sort();
    actor_ids.dedup();
    let actors = UserService::get_many(ctx, &actor_ids).await?;
    Ok(rows.map(|row| {
        let envelope: Value = ctx.cipher.dec_json(&row.details).unwrap_or_else(|e| {
            tracing::warn!("audit entry {} unreadable: {e}", row.seq);
            Value::Null
        });
        let actor = row
            .actor_id
            .and_then(|id| actors.iter().find(|u| u.id == id))
            .map(User::short_json);
        let subject = match (&row.subject_type, row.subject_id) {
            (Some(kind), Some(id)) => json!({
                "type": kind,
                "id": id,
                "name": envelope["subject_name"],
            }),
            _ => Value::Null,
        };
        json!({
            "id": row.seq,
            "created": row.created,
            "type": row.event,
            "actor": actor,
            "actor_name": envelope["actor_name"],
            "subject": subject,
            "data": envelope.get("details").cloned().unwrap_or(Value::Null),
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_dotted_and_grouped() {
        let mut seen = std::collections::HashSet::new();
        let mut areas: Vec<&str> = Vec::new();
        for e in Event::ALL {
            let code = e.code();
            assert!(seen.insert(code), "duplicate code {code}");
            assert!(code.contains('.'), "{code} has no area");
            assert!(
                code.chars()
                    .all(|c| c.is_ascii_lowercase() || c == '.' || c == '_'),
                "{code}"
            );
            assert_eq!(Event::from_code(code), Some(*e));
            // Events of one area are listed together.
            if areas.last() != Some(&e.area()) {
                assert!(!areas.contains(&e.area()), "area {} is split", e.area());
                areas.push(e.area());
            }
        }
        assert!(Event::is_area("account"));
        assert!(!Event::is_area("account.mfa"));
        assert_eq!(Event::from_code("nothing"), None);
    }
}
