//! Reads the fields of a request over the values an object already has, and collects what is
//! wrong with them, one message per field.

use std::ops::RangeInclusive;

use chrono::{Datelike, NaiveDate};
use chrono_tz::Tz;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::ApiError;

/// Longest name of a company, service or engagement.
pub const NAME_MAX: usize = 200;

/// The stored form of a host name as people type it; the error says what is wrong. Names without
/// a dot are fine: they exist in local networks.
pub fn normalize_host(input: &str) -> Result<String, String> {
    let typed = input.trim();
    let typed = typed.strip_suffix('.').unwrap_or(typed);
    if typed.is_empty() {
        return Err("Enter a host name such as portal.example.com.".into());
    }
    if typed.contains('*') {
        return Err("Enter one name; * is not possible.".into());
    }
    if typed.contains(['/', ':', '@']) {
        return Err("Enter only the name, without https://, port and path.".into());
    }
    let host = idna::domain_to_ascii_strict(typed)
        .map_err(|_| "This is not a valid host name.".to_string())?;
    // The last part of an IP address is a number, that of a name never is.
    let last = host.rsplit('.').next().unwrap_or_default();
    if last.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Enter a name; an IP address is not possible.".into());
    }
    Ok(host)
}

pub struct Input {
    body: Map<String, Value>,
    errors: Vec<(String, String)>,
}

impl Input {
    pub fn new(body: Map<String, Value>) -> Self {
        Self {
            body,
            errors: Vec::new(),
        }
    }

    /// One line of text. A missing field leaves `target` as it is, `null` empties it.
    pub fn text(&mut self, field: &str, max: usize, target: &mut String) {
        let text = match self.body.get(field) {
            None => return,
            Some(Value::Null) => "",
            Some(Value::String(s)) => s.trim(),
            Some(_) => return self.error(field, "This must be text."),
        };
        if text.chars().count() > max {
            self.error(field, format!("Use at most {max} characters."));
        } else if text.chars().any(char::is_control) {
            self.error(field, "Use one line without control characters.");
        } else {
            *target = text.to_string();
        }
    }

    /// Anything that can be read from JSON; `None` when the field is missing or wrong.
    pub fn json<T: DeserializeOwned>(&mut self, field: &str, message: &str) -> Option<T> {
        let value = self.body.get(field)?.clone();
        let read = serde_json::from_value(value).ok();
        if read.is_none() {
            self.error(field, message);
        }
        read
    }

    /// Yes or no. A missing field leaves `target` as it is.
    pub fn flag(&mut self, field: &str, target: &mut bool) {
        match self.body.get(field) {
            None => {}
            Some(Value::Bool(b)) => *target = *b,
            Some(_) => self.error(field, "This must be true or false."),
        }
    }

    /// A whole number. A missing field leaves `target` as it is, `null` empties it.
    pub fn number(&mut self, field: &str, range: RangeInclusive<i32>, target: &mut Option<i32>) {
        let value = match self.body.get(field) {
            None => return,
            Some(Value::Null) => {
                *target = None;
                return;
            }
            Some(v) => v.as_i64().and_then(|n| i32::try_from(n).ok()),
        };
        match value.filter(|n| range.contains(n)) {
            Some(n) => *target = Some(n),
            None => {
                let (from, to) = (range.start(), range.end());
                self.error(field, format!("Enter a whole number from {from} to {to}."));
            }
        }
    }

    /// A day as `YYYY-MM-DD`. A missing field leaves `target` as it is, `null` empties it.
    pub fn date(&mut self, field: &str, target: &mut Option<NaiveDate>) {
        let text = match self.body.get(field) {
            None => return,
            Some(Value::Null) => {
                *target = None;
                return;
            }
            Some(v) => v.as_str().unwrap_or_default(),
        };
        match NaiveDate::parse_from_str(text, "%Y-%m-%d") {
            Ok(d) if (2000..2100).contains(&d.year()) => *target = Some(d),
            _ => self.error(field, "Enter a date as YYYY-MM-DD."),
        }
    }

    /// A time zone such as `Europe/Warsaw`. A missing field leaves `target` as it is.
    pub fn time_zone(&mut self, field: &str, target: &mut Tz) {
        let Some(value) = self.body.get(field) else {
            return;
        };
        match value.as_str().map(|s| s.trim().parse()) {
            Some(Ok(zone)) => *target = zone,
            _ => self.error(
                field,
                "Not a known time zone. Use a name like Europe/Warsaw.",
            ),
        }
    }

    /// A list of texts; `None` when the field is missing or wrong.
    pub fn list(&mut self, field: &str, max: usize) -> Option<Vec<String>> {
        let value = self.body.get(field)?;
        let texts = value.as_array().filter(|a| a.len() <= max).and_then(|a| {
            a.iter()
                .map(|v| v.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
        });
        if texts.is_none() {
            self.error(field, format!("Use a list with at most {max} entries."));
        }
        texts
    }

    /// An object inside the request, read by `read`; its messages are named `field.inner`.
    pub fn object(&mut self, field: &str, read: impl FnOnce(&mut Input)) {
        match self.body.get(field) {
            None => {}
            Some(Value::Object(inner)) => {
                let mut inner = Input::new(inner.clone());
                read(&mut inner);
                for (name, message) in inner.errors {
                    self.error(&format!("{field}.{name}"), message);
                }
            }
            Some(_) => self.error(field, "This must be an object."),
        }
    }

    /// Notes what is wrong with a field. Only the first message per field is kept.
    pub fn error(&mut self, field: &str, message: impl Into<String>) {
        if !self.errors.iter().any(|(f, _)| f == field) {
            self.errors.push((field.to_string(), message.into()));
        }
    }

    /// Fails when anything was wrong.
    pub fn finish(self) -> Result<(), ApiError> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(ApiError::field_errors(self.errors))
        }
    }
}
