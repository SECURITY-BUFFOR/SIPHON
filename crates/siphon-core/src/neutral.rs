//! What everybody gets at a web address who has no valid link.

use reqwest::header::HeaderName;
use siphon_db::emails::Header;
use siphon_db::web_addresses::Neutral as Stored;
use siphon_protocol::state::Digest;
use uuid::Uuid;

use crate::input::Input;
use crate::{ApiError, AppContext, pages, scenarios};

pub(crate) const NO_SCENARIO: &str = "This company has no such scenario. Choose another.";
const CONTENT_MAX: usize = 256 * 1024;
const HEADERS_MAX: usize = 50;
const NAME_MAX: usize = 100;
const VALUE_MAX: usize = 4000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Neutral {
    /// The usual page, or the one that an operator wrote.
    NotFound(Option<String>),
    /// The first page of a scenario; `None` when that is gone.
    Page(Option<Uuid>),
    Redirect(String),
    /// Exactly this, and nothing else.
    Answer(Answer),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    /// A name can be there several times.
    pub headers: Vec<Header>,
    pub content: String,
}

impl Neutral {
    pub(crate) fn stored(&self) -> Stored<'_> {
        let empty = Stored::default();
        match self {
            Self::NotFound(content) => Stored {
                kind: "not_found",
                content: content.as_deref(),
                ..empty
            },
            Self::Page(scenario_id) => Stored {
                kind: "page",
                scenario_id: *scenario_id,
                ..empty
            },
            Self::Redirect(url) => Stored {
                kind: "redirect",
                url: Some(url),
                ..empty
            },
            Self::Answer(answer) => Stored {
                kind: "answer",
                status: Some(answer.status.into()),
                headers: &answer.headers,
                content: Some(&answer.content),
                ..empty
            },
        }
    }

    pub(crate) fn from_stored(s: &Stored<'_>) -> Option<Self> {
        let content = s.content.map(String::from);
        Some(match s.kind {
            "not_found" => Self::NotFound(content),
            "page" => Self::Page(s.scenario_id),
            "redirect" => Self::Redirect(s.url?.into()),
            "answer" => Self::Answer(Answer {
                status: s.status?.try_into().ok()?,
                headers: s.headers.to_vec(),
                content: content?,
            }),
            _ => return None,
        })
    }

    pub(crate) fn scenario(&self) -> Option<Uuid> {
        self.stored().scenario_id
    }

    /// On one line, for the audit log: a text of its own only by its hash.
    pub(crate) fn text(&self) -> String {
        match self {
            Self::NotFound(None) => "not_found".into(),
            Self::NotFound(Some(content)) => format!("not_found {}", short(content)),
            Self::Page(scenario) => scenario.map_or("page".into(), |id| format!("page {id}")),
            Self::Redirect(url) => format!("redirect {url}"),
            Self::Answer(a) => {
                let mut whole = String::new();
                for h in &a.headers {
                    whole.push_str(&format!("{}: {}\n", h.name, h.value));
                }
                whole.push('\n');
                whole.push_str(&a.content);
                format!("answer {} {}", a.status, short(&whole))
            }
        }
    }
}

fn short(text: &str) -> String {
    let hash = Digest::of(text.as_bytes());
    let start = hash.as_bytes().iter().take(6);
    start.map(|b| format!("{b:02x}")).collect()
}

/// Whether an answer with this status cannot have anything in it.
fn is_bare(status: i32) -> bool {
    matches!(status, 204 | 205 | 304)
}

/// Reads what strangers shall get at `host`. The parts that are not given stay, unless it is
/// something else now.
pub(crate) fn read(input: &mut Input, host: &str, target: &mut Neutral) {
    let mut kind = target.stored().kind.to_string();
    input.text("neutral", 16, &mut kind);
    let before = match target.stored() {
        same if same.kind == kind => same,
        _ => Stored::default(),
    };
    let mut scenario = before.scenario_id;
    let mut url = before.url.unwrap_or_default().to_string();
    let mut status = before.status;
    let mut headers = before.headers.to_vec();
    let mut content = before.content.unwrap_or_default().to_string();
    if let Some(given) = input.json("neutral_scenario", NO_SCENARIO) {
        scenario = given;
    }
    input.text("neutral_url", scenarios::URL_MAX, &mut url);
    let read = match kind.as_str() {
        "not_found" => {
            read_content(input, &mut content);
            Neutral::NotFound(Some(content).filter(|c| !c.trim().is_empty()))
        }
        "page" => {
            // One that is gone may stay: the address says so.
            if scenario.is_none() && *target != Neutral::Page(None) {
                input.error("neutral_scenario", "Choose a scenario.");
            }
            Neutral::Page(scenario)
        }
        "redirect" => match scenarios::read_url(&url) {
            Ok(Some(url)) => {
                let leads_to = reqwest::Url::parse(&url).ok();
                if leads_to.is_some_and(|u| u.host_str() == Some(host)) {
                    input.error("neutral_url", "This leads back to the address itself.");
                }
                Neutral::Redirect(url)
            }
            Ok(None) => return input.error("neutral_url", "Enter the address of the website."),
            Err(message) => return input.error("neutral_url", message),
        },
        "answer" => {
            input.number("neutral_status", 200..=599, &mut status);
            const FORM: &str = "This must be a list of headers, each with name and value.";
            if let Some(typed) = input.json("neutral_headers", FORM) {
                match read_headers(typed) {
                    Ok(all) => headers = all,
                    Err(why) => input.error("neutral_headers", why),
                }
            }
            read_content(input, &mut content);
            let Some(status) = status else {
                return input.error("neutral_status", "Enter a status, such as 404.");
            };
            if is_bare(status) && !content.is_empty() {
                let why = format!("An answer with the status {status} has no content.");
                input.error("neutral_content", why);
            }
            Neutral::Answer(Answer {
                status: status.unsigned_abs().try_into().unwrap_or_default(),
                headers,
                content,
            })
        }
        _ => {
            let why = "Use not_found, page, redirect or answer.";
            return input.error("neutral", why);
        }
    };
    *target = read;
}

fn read_content(input: &mut Input, target: &mut String) {
    let Some(given) = input.json::<Option<String>>("neutral_content", "This must be text.") else {
        return;
    };
    let given = given.unwrap_or_default();
    if given.len() > CONTENT_MAX {
        let why = format!("Use at most {} KB.", CONTENT_MAX / 1024);
        return input.error("neutral_content", why);
    }
    if given.contains('\0') {
        return input.error("neutral_content", "There is a character that is no text.");
    }
    let fields = pages::inspect(&given).inputs;
    if let Some(field) = fields.first() {
        let why = format!(
            "There is a field in line {}. Nobody should be able to type anything here, so leave \
             it out.",
            field.line
        );
        return input.error("neutral_content", why);
    }
    *target = given;
}

fn read_headers(typed: Vec<Header>) -> Result<Vec<Header>, String> {
    if typed.len() > HEADERS_MAX {
        return Err(format!("An answer can have up to {HEADERS_MAX} headers."));
    }
    typed.iter().map(read_header).collect()
}

fn read_header(typed: &Header) -> Result<Header, String> {
    let name = typed.name.trim().trim_end_matches(':').trim_end();
    let value = typed.value.trim();
    if name.is_empty() {
        return Err("Enter a name for each header, such as Content-Type.".into());
    }
    let why = if HeaderName::from_bytes(name.as_bytes()).is_err() {
        "Use only letters, digits and - in the name.".into()
    } else if name.len() > NAME_MAX {
        format!("Use at most {NAME_MAX} characters in the name.")
    } else if is_of_connection(name) {
        "The agent writes this itself.".into()
    } else if value.chars().any(char::is_control) {
        "Use one line without control characters.".into()
    } else if !value.is_ascii() {
        "Use only ASCII characters in the value.".into()
    } else if value.len() > VALUE_MAX {
        format!("Use at most {VALUE_MAX} characters in the value.")
    } else {
        return Ok(Header {
            name: name.into(),
            value: value.into(),
        });
    };
    Err(format!("“{name}”: {why}"))
}

/// Whether a header is about how and when an answer is sent. A wrong one would break the connection.
fn is_of_connection(name: &str) -> bool {
    const ALL: [&str; 9] = [
        "connection",
        "content-length",
        "date",
        "keep-alive",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ];
    ALL.iter().any(|one| name.eq_ignore_ascii_case(one))
}

/// Why the first page of a scenario cannot be a neutral page: `fields` it has, if there is one.
pub(crate) fn does_not_fit(name: &str, fields: Option<i32>) -> Option<String> {
    match fields {
        None => Some(format!("“{name}” has no page. Choose another scenario.")),
        Some(0) => None,
        Some(_) => Some(format!(
            "The first page of “{name}” has fields. Choose a scenario whose first page is without \
             fields: nobody should be able to type anything there."
        )),
    }
}

/// Checks that a page chosen for strangers is of this company and asks for nothing.
pub(crate) async fn check(
    ctx: &AppContext,
    company: Uuid,
    neutral: &Neutral,
) -> Result<(), ApiError> {
    let Neutral::Page(Some(id)) = neutral else {
        return Ok(());
    };
    let pool = &ctx.db.pool;
    let scenario = siphon_db::scenarios::get(pool, *id).await?;
    let Some(scenario) =
        scenario.filter(|s| s.company_id == Some(company) && s.campaign_id.is_none())
    else {
        return Err(ApiError::field("neutral_scenario", NO_SCENARIO));
    };
    let fields = siphon_db::scenarios::fields_of_first(pool, &[*id]).await?;
    match does_not_fit(
        &scenario.about.name,
        fields.first().map(|(_, count)| *count),
    ) {
        Some(reason) => Err(ApiError::field("neutral_scenario", reason)),
        None => Ok(()),
    }
}
