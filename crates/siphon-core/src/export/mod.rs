//! What is known of campaigns, as files. Everybody with a role in the company may save it, and
//! the audit log keeps who did. Passwords are only hinted at. Whole ones leave this server in one
//! way besides [`crate::results::review::password`]: in an Excel file for a reviewer who asked for
//! them and confirmed the second factor a short time ago. No file has the hints or notes of
//! reviewers, and none is ever written to a disk here.

mod comparison;
pub mod csv;
pub mod excel;
mod given;
mod tables;

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value, json};
use siphon_protocol::masked::Masked;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::access::{self, Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Event};
use crate::results::compare;
use crate::results::progress::Passwords;
use crate::results::review::{SecondFactor, details};
use crate::scenarios::aside;
use crate::{ApiError, AppContext, campaigns};

/// A large campaign needs a lot of memory for a moment.
static TURNS: Semaphore = Semaphore::const_new(2);

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Empty,
    Text(String),
    Number(i64),
    /// From 0 to 1.
    Share(f64),
    /// With the clocks where the client is.
    Time(DateTime<Tz>),
    Day(NaiveDate),
}

impl Cell {
    pub(crate) fn text(text: impl Into<String>) -> Self {
        match text.into() {
            text if text.is_empty() => Self::Empty,
            text => Self::Text(text),
        }
    }

    fn count(count: usize) -> Self {
        Self::Number(i64::try_from(count).unwrap_or(i64::MAX))
    }

    /// Nobody knows how much something is of nothing.
    fn share(part: usize, whole: usize) -> Self {
        match whole {
            0 => Self::Empty,
            whole => Self::Share(part as f64 / whole as f64),
        }
    }

    fn yes(yes: bool) -> Self {
        if yes { Self::text("yes") } else { Self::Empty }
    }
}

/// What a table is about, in the order of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Summary,
    Campaigns,
    Departments,
    Services,
    Pages,
    Choices,
    /// What programs did, which does not count.
    Automatic,
    People,
    /// Who gave a password more than once.
    Again,
    /// Each with all that was typed into it.
    Forms,
    Answers,
    Passwords,
    Events,
}

impl Kind {
    /// Those of one campaign.
    const OF_CAMPAIGN: [Self; 11] = [
        Self::Summary,
        Self::Departments,
        Self::Services,
        Self::Pages,
        Self::Choices,
        Self::Automatic,
        Self::People,
        Self::Forms,
        Self::Answers,
        Self::Passwords,
        Self::Events,
    ];
    const OF_COMPARISON: [Self; 13] = [
        Self::Summary,
        Self::Campaigns,
        Self::Departments,
        Self::Services,
        Self::Pages,
        Self::Choices,
        Self::Automatic,
        Self::People,
        Self::Again,
        Self::Forms,
        Self::Answers,
        Self::Passwords,
        Self::Events,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Summary => "Summary",
            Self::Campaigns => "Campaigns",
            Self::Departments => "Departments",
            Self::Services => "Services",
            Self::Pages => "Pages",
            Self::Choices => "Choices",
            Self::Automatic => "Automatic visits",
            Self::People => "People",
            Self::Again => "Gave a password again",
            Self::Forms => "Forms",
            Self::Answers => "Answers",
            Self::Passwords => "Passwords",
            Self::Events => "Events",
        }
    }

    /// In a request.
    fn key(self) -> String {
        match self {
            Self::Again => "again".into(),
            Self::Automatic => "automatic".into(),
            kind => kind.name().to_lowercase(),
        }
    }

    /// Whether each row is about one person.
    fn has_names(self) -> bool {
        self >= Self::People
    }
}

#[derive(Clone, Debug)]
pub struct Table {
    pub kind: Kind,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

/// The first and the last character, with a dot for each one between them. Of three or fewer they
/// would be nearly everything, so there are only dots.
pub fn masked(password: Masked) -> String {
    /// More tell nobody anything. Files say how long a password is.
    const DOTS_MAX: usize = 62;
    let dots = |count: usize| "•".repeat(count.min(DOTS_MAX));
    match password.ends {
        Some((first, last)) => format!("{first}{}{last}", dots(password.length - 2)),
        None => dots(password.length),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Excel,
    Csv(Kind),
}

/// What somebody wants to have in their file.
#[derive(Clone, Copy, Debug)]
struct Wishes {
    format: Format,
    names: bool,
    /// Passwords as they were typed.
    whole: bool,
}

impl Wishes {
    fn read(body: &Map<String, Value>, kinds: &[Kind]) -> Result<Self, ApiError> {
        let text = |field| body.get(field).and_then(Value::as_str);
        let format = match text("format") {
            Some("xlsx") => Format::Excel,
            Some("csv") => {
                let key = text("table").unwrap_or_default();
                let kind = kinds
                    .iter()
                    .find(|k| k.key() == key)
                    .ok_or_else(|| ApiError::field("table", "Choose one of the tables."))?;
                Format::Csv(*kind)
            }
            _ => return Err(ApiError::field("format", "Choose Excel or CSV.")),
        };
        let names = match body.get("names") {
            None | Some(Value::Bool(true)) => true,
            Some(Value::Bool(false)) => false,
            Some(_) => return Err(ApiError::field("names", "This must be true or false.")),
        };
        let whole = match body.get("passwords").map(Value::as_str) {
            None | Some(Some("masked")) => false,
            Some(Some("whole")) => true,
            Some(_) => return Err(ApiError::field("passwords", "Choose masked or whole.")),
        };
        if let Format::Csv(kind) = format
            && !names
            && kind.has_names()
        {
            let why = "Every row of this table is about one person. Choose another one.";
            return Err(ApiError::field("table", why));
        }
        if whole && (format != Format::Excel || !names) {
            let why = "Whole passwords are only in an Excel file with names.";
            return Err(ApiError::field("passwords", why));
        }
        Ok(Self {
            format,
            names,
            whole,
        })
    }

    /// Whole passwords are for reviewers who confirmed their second factor.
    fn allowed(&self, access: &CompanyAccess, second_factor: SecondFactor) -> Result<(), ApiError> {
        if self.whole {
            access.require(CompanyRole::Reviewer)?;
            if second_factor.is_none() {
                return Err(ApiError::second_factor_required());
            }
        }
        Ok(())
    }

    fn about_passwords(&self, passwords: Passwords) -> &'static str {
        match (self.names, self.whole) {
            (false, _) => "Left out",
            (true, _) if passwords.masked && !passwords.whole => {
                "First and last character, and how long it is. Whole ones were not collected"
            }
            (true, false) => "First and last character, and how long it is",
            (true, true) if passwords.masked => {
                "Whole, except where whole ones were not collected. Nothing protects this file"
            }
            (true, true) => "Whole. Nothing protects this file",
        }
    }

    /// For the audit log.
    fn json(&self) -> Value {
        let (format, table) = match self.format {
            Format::Excel => ("xlsx", None),
            Format::Csv(kind) => ("csv", Some(kind.key())),
        };
        json!({"format": format, "table": table, "names": self.names})
    }

    fn wants(&self, kind: Kind) -> bool {
        match self.format {
            Format::Excel => self.names || !kind.has_names(),
            Format::Csv(only) => only == kind,
        }
    }
}

pub struct Saved {
    pub name: String,
    pub content_type: &'static str,
    pub data: Vec<u8>,
}

impl Saved {
    fn new(about: &str, wishes: &Wishes, zone: Tz, data: Vec<u8>) -> Self {
        let content_type = match wishes.format {
            Format::Excel => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Format::Csv(_) => "text/csv; charset=utf-8",
        };
        let today = Utc::now().with_timezone(&zone).date_naive();
        Self {
            name: file_name(about, wishes, today),
            content_type,
            data,
        }
    }
}

async fn written(tables: Vec<Table>, format: Format) -> Result<Vec<u8>, ApiError> {
    aside(move || match format {
        Format::Excel => excel::write(tables),
        Format::Csv(_) => tables.first().map_or(Ok(Vec::new()), csv::write),
    })
    .await?
}

/// What every system takes as the name of a file.
pub(crate) fn plain_name(about: &str, otherwise: &str) -> String {
    let plain = |c: char| {
        if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
            '-'
        } else {
            c
        }
    };
    let about: String = about.chars().map(plain).take(100).collect();
    let about = about.trim_matches([' ', '.']);
    match about {
        "" => otherwise.into(),
        about => about.into(),
    }
}

fn file_name(about: &str, wishes: &Wishes, today: NaiveDate) -> String {
    let mut name = plain_name(about, "Campaign");
    let extension = match wishes.format {
        Format::Excel => "xlsx",
        Format::Csv(kind) => {
            name += &format!(" {}", kind.key());
            "csv"
        }
    };
    name += &format!(" {today}");
    if wishes.whole {
        name += " with passwords";
    } else if !wishes.names {
        name += " without names";
    }
    format!("{name}.{extension}")
}

fn passwords(tables: &[Table]) -> usize {
    let table = tables.iter().find(|t| t.kind == Kind::Passwords);
    table.map_or(0, |t| t.rows.len())
}

/// A file with what is known of a campaign. It leaves this function only when the audit log says
/// who has it.
pub async fn save(
    ctx: &AppContext,
    caller: &Caller,
    second_factor: SecondFactor,
    campaign: Uuid,
    body: &Map<String, Value>,
) -> Result<Saved, ApiError> {
    let (c, e, access) = campaigns::get(ctx, caller, campaign).await?;
    let wishes = Wishes::read(body, &Kind::OF_CAMPAIGN)?;
    wishes.allowed(&access, second_factor)?;
    let _turn = TURNS.acquire().await.map_err(ApiError::internal)?;
    let by = &caller.user.username;
    let tables = tables::of(ctx, &access, &c, &e, by, &wishes).await?;
    let passwords = passwords(&tables);
    let data = written(tables, wishes.format).await?;
    // It may have waited for its turn, and roles change.
    let (.., access) = campaigns::get(ctx, caller, campaign).await?;
    let mut more = wishes.json();
    wishes.allowed(&access, second_factor)?;
    let event = if wishes.whole {
        more["passwords"] = json!(passwords);
        Event::CampaignPasswordsExported
    } else {
        Event::CampaignExported
    };
    let subject = Some(campaigns::subject(&c));
    let more = details(&e, &access, more);
    audit::record_required(ctx, event, Some(&caller.user), subject, more).await?;
    Ok(Saved::new(
        &c.settings.name,
        &wishes,
        e.scope.time_zone,
        data,
    ))
}

/// A file that compares campaigns of a company, those in `campaigns` or the last ones, and has
/// everything that is known of each.
pub async fn save_comparison(
    ctx: &AppContext,
    caller: &Caller,
    second_factor: SecondFactor,
    company: Uuid,
    body: &Map<String, Value>,
) -> Result<Saved, ApiError> {
    let access = access::company(ctx, caller, company).await?;
    let wishes = Wishes::read(body, &Kind::OF_COMPARISON)?;
    wishes.allowed(&access, second_factor)?;
    let campaigns = match body.get("campaigns") {
        None | Some(Value::Null) => None,
        Some(ids) => {
            let ids = serde_json::from_value(ids.clone());
            let why = "Choose campaigns from the list.";
            Some(ids.map_err(|_| ApiError::field("campaigns", why))?)
        }
    };
    let _turn = TURNS.acquire().await.map_err(ApiError::internal)?;
    let found = compare::compare(ctx, &access, campaigns).await?;
    let names = found.campaigns.iter().map(|x| x.c.settings.name.clone());
    let names: Vec<String> = names.collect();
    let tables = comparison::of(ctx, found, &access, &caller.user.username, &wishes).await?;
    let passwords = passwords(&tables);
    let data = written(tables, wishes.format).await?;
    // It may have waited for its turn, and roles change.
    let access = access::company(ctx, caller, company).await?;
    wishes.allowed(&access, second_factor)?;
    let mut details = wishes.json();
    details["campaigns"] = json!(names);
    let company = &access.company;
    let subject = Some(company.subject());
    let event = if wishes.whole {
        details["passwords"] = json!(passwords);
        Event::CompanyPasswordsExported
    } else {
        Event::CompanyResultsExported
    };
    audit::record_required(ctx, event, Some(&caller.user), subject, details).await?;
    let about = format!("{} results", company.name());
    Ok(Saved::new(&about, &wishes, company.time_zone, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_masked_password_has_two_characters_at_most() {
        let masked = |password: &str| masked(Masked::of(password));
        assert_eq!(masked("Summer2024!"), "S•••••••••!");
        assert_eq!(masked("Zażółć"), "Z••••ć");
        assert_eq!(masked("🔑34567🔒"), "🔑•••••🔒");
        assert_eq!(masked("1234"), "1••4");
        assert_eq!(masked("123"), "•••");
        assert_eq!(masked("ż"), "•");
        assert_eq!(masked(""), "");
        assert_eq!(masked(&"x".repeat(1000)).chars().count(), 64);
    }

    #[test]
    fn a_file_says_which_passwords_it_has() {
        let says = |passwords: &str, whole, masked| {
            let body = json!({"format": "xlsx", "passwords": passwords});
            let wishes = Wishes::read(body.as_object().unwrap(), &Kind::OF_CAMPAIGN).unwrap();
            wishes.about_passwords(Passwords { whole, masked })
        };
        let ends = "First and last character, and how long it is";
        assert_eq!(says("masked", true, false), ends);
        assert_eq!(says("masked", true, true), ends);
        assert!(says("whole", true, false).starts_with("Whole. "));
        assert!(says("whole", true, true).starts_with("Whole, except where"));
        for passwords in ["masked", "whole"] {
            let said = says(passwords, false, true);
            assert!(said.starts_with(ends) && said.ends_with("Whole ones were not collected"));
        }
    }

    #[test]
    fn every_system_takes_the_names_of_files() {
        let today = "2026-12-24".parse().unwrap();
        let name = |campaign, wishes: Value| {
            let wishes = Wishes::read(wishes.as_object().unwrap(), &Kind::OF_CAMPAIGN).unwrap();
            file_name(campaign, &wishes, today)
        };
        let excel = json!({"format": "xlsx"});
        assert_eq!(
            name("Q4: IT/HR?", excel.clone()),
            "Q4- IT-HR- 2026-12-24.xlsx"
        );
        assert_eq!(name(" ../", excel), "- 2026-12-24.xlsx");
        let people = json!({"format": "csv", "table": "people"});
        assert_eq!(name("Leave", people), "Leave people 2026-12-24.csv");
        let without = json!({"format": "xlsx", "names": false});
        assert_eq!(
            name("...", without),
            "Campaign 2026-12-24 without names.xlsx"
        );
    }
}
