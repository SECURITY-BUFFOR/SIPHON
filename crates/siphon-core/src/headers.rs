//! Headers of emails that operators choose: the mark of an engagement, by which the client
//! recognises its emails, and those of a sender.

use lettre::message::header::{self, HeaderName, HeaderValue};
use lettre::message::{Mailbox, Mailboxes, MessageBuilder};
use serde_json::{Map, Value};
use siphon_crypto::hash::random_hex;
use siphon_protocol::text;

pub use siphon_db::emails::Header;

use crate::ApiError;
use crate::input::Input;

/// What a new engagement calls its mark.
const MARK: &str = "X-Engagement";
const NAME_MAX: usize = 70;
const VALUE_MAX: usize = 500;
/// Of one sender.
const MANY: usize = 30;

/// A mark that nobody can guess.
pub fn new_mark() -> Header {
    Header {
        name: MARK.into(),
        value: random_hex(16),
    }
}

/// The text without line breaks and spaces that mail servers can change on the way.
pub fn tidy(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn text(h: &Header) -> String {
    format!("{}: {}", h.name, h.value)
}

/// Who writes a header that is not for operators to choose.
fn taken(name: &str) -> Option<&'static str> {
    const HERE: &str = "SIPHON writes this, because it is different for each email.";
    const SERVERS: &str = "Mail servers write this on the way.";
    Some(match name.to_ascii_lowercase().as_str() {
        "from" => "This is the name and the address of the sender.",
        "to" | "cc" | "bcc" => "Everybody gets an email of their own, so SIPHON writes this.",
        "subject" => "The subject belongs to the email of the scenario.",
        "date" | "message-id" | "mime-version" => HERE,
        n if n.starts_with("content-") => HERE,
        "return-path" | "received" | "received-spf" | "delivered-to" => SERVERS,
        "authentication-results" | "dkim-signature" => SERVERS,
        n if n.starts_with("arc-") => SERVERS,
        _ => return None,
    })
}

fn read_name(typed: &str) -> Result<String, String> {
    let name = typed.trim().trim_end_matches(':').trim_end();
    let known = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() {
        Err("Enter a name, such as X-Mailer.".into())
    } else if !name.chars().all(known) {
        Err("Use only letters, digits and - in the name, as in X-Mailer.".into())
    } else if name.len() > NAME_MAX {
        Err(format!("Use at most {NAME_MAX} characters."))
    } else if let Some(why) = taken(name) {
        Err(why.into())
    } else {
        Ok(name.into())
    }
}

fn read_value(name: &str, typed: &str) -> Result<String, String> {
    if typed.trim().chars().any(char::is_control) {
        return Err("Use one line without control characters.".into());
    }
    let value = tidy(typed);
    if value.is_empty() {
        return Err("Enter a value.".into());
    }
    if value.chars().count() > VALUE_MAX {
        return Err(format!("Use at most {VALUE_MAX} characters."));
    }
    if !text::placeholders(&value).is_empty() {
        return Err("The value is the same for everybody, so nothing is filled in here.".into());
    }
    match name.to_ascii_lowercase().as_str() {
        "reply-to" if value.parse::<Mailboxes>().is_err() => {
            Err("Enter addresses, as in Service desk <desk@example.com>.".into())
        }
        "sender" if value.parse::<Mailbox>().is_err() => {
            Err("Enter one address, as in Service desk <desk@example.com>.".into())
        }
        _ => Ok(value),
    }
}

/// `{mark: {name, value}}`, or null for emails without one. An empty value is made up.
pub fn read_mark(body: Map<String, Value>) -> Result<Option<Header>, ApiError> {
    if body.get("mark") == Some(&Value::Null) {
        return Ok(None);
    }
    let mut mark = None;
    let mut input = Input::new(body);
    input.object("mark", |i| {
        let mut typed = |field| i.json::<String>(field, "This must be text.");
        let name = typed("name").unwrap_or_default();
        let value = typed("value").unwrap_or_default();
        let name = read_name(&name).map_err(|e| i.error("name", e));
        let value = match value.trim() {
            "" => Ok(random_hex(16)),
            _ if !value.is_ascii() => {
                Err("Use only ASCII characters, so that mail filters can compare it.".into())
            }
            _ => read_value(name.as_deref().unwrap_or_default(), &value),
        };
        let value = value.map_err(|e| i.error("value", e));
        mark = Some(name.and_then(|name| {
            Ok(Header {
                name,
                value: value?,
            })
        }));
    });
    if mark.is_none() {
        input.error("mark", "Enter a header as an object, or null for none.");
    }
    input.finish()?;
    Ok(mark.and_then(Result::ok))
}

fn read_all(typed: Vec<Header>) -> Result<Vec<Header>, String> {
    if typed.len() > MANY {
        return Err(format!("A sender can have up to {MANY} headers."));
    }
    let mut all: Vec<Header> = Vec::with_capacity(typed.len());
    for h in typed {
        let about = |why| match h.name.trim() {
            "" => why,
            name => format!("“{name}”: {why}"),
        };
        let name = read_name(&h.name).map_err(about)?;
        let value = read_value(&name, &h.value).map_err(about)?;
        if all.iter().any(|a| a.name.eq_ignore_ascii_case(&name)) {
            return Err(format!("“{name}” is there twice."));
        }
        all.push(Header { name, value });
    }
    Ok(all)
}

/// The field `headers` of a request. When it is missing, `target` stays.
pub fn read(input: &mut Input, target: &mut Vec<Header>) {
    const FORM: &str = "This must be a list of headers, each with name and value.";
    if let Some(typed) = input.json("headers", FORM) {
        match read_all(typed) {
            Ok(all) => *target = all,
            Err(why) => input.error("headers", why),
        }
    }
}

/// Puts them into an email. Of two with the same name the later one counts, so that is the mark.
pub fn write(
    mut to: MessageBuilder,
    mark: Option<&Header>,
    others: &[Header],
) -> Result<MessageBuilder, ApiError> {
    for h in others.iter().chain(mark) {
        // Names in addresses are written in another way than other text.
        to = match h.name.to_ascii_lowercase().as_str() {
            "reply-to" => {
                let all: Mailboxes = h.value.parse().map_err(ApiError::internal)?;
                to.header(header::ReplyTo::from(all))
            }
            "sender" => to.sender(h.value.parse().map_err(ApiError::internal)?),
            _ => {
                let name = HeaderName::new_from_ascii(h.name.clone());
                let name = name.map_err(ApiError::internal)?;
                to.raw_header(HeaderValue::new(name, h.value.clone()))
            }
        };
    }
    Ok(to)
}
