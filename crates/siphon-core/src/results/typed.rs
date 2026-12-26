//! What somebody typed into a form, and what becomes of each answer.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use siphon_db::results as db;
use siphon_protocol::masked::Masked;
use siphon_protocol::rules::Handling;
use uuid::Uuid;

use super::hints::Looks;
use crate::pages::StageField;
use crate::{ApiError, AppContext};

/// An answer as it is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// As in the form.
    pub name: String,
    /// For people.
    pub label: String,
    pub handling: Handling,
    /// `None` when only that there was one is known here.
    pub value: Option<String>,
}

/// A page as it was for some time.
#[derive(Clone, Debug)]
struct Page {
    id: Uuid,
    /// `None` when it still is like this.
    until: Option<DateTime<Utc>>,
    service: Option<Uuid>,
    fields: Vec<StageField>,
}

impl Page {
    fn leaves_passwords_out(&self) -> bool {
        let mut fields = self.fields.iter();
        fields.any(|f| f.handling == Handling::MaskedPassword)
    }
}

/// Everything that a campaign asked people for so far, the oldest first.
pub(super) struct Pages(Vec<Page>);

/// What somebody typed into a form.
pub(super) struct Typed {
    pub service: Option<Uuid>,
    pub answers: Vec<Answer>,
    /// By the number of the answer.
    pub passwords: Vec<(usize, String, Looks)>,
}

impl Pages {
    pub async fn of(ctx: &AppContext, campaign: Uuid) -> Result<Self, ApiError> {
        let rows = db::pages(&ctx.db.pool, campaign).await?.into_iter();
        let page = |r: db::PageRow| Page {
            id: r.id,
            until: r.until,
            service: r.service,
            // Without them everything that was typed there is a secret.
            fields: serde_json::from_value(r.fields).unwrap_or_default(),
        };
        Ok(Self(rows.map(page).collect()))
    }

    /// Whether something in this form, as it was read before, is a password by now.
    pub fn locks_more(&self, id: Uuid, at: DateTime<Utc>, answers: &[Answer]) -> bool {
        let open = answers
            .iter()
            .filter(|a| a.value.is_some() && !a.handling.is_password());
        let open = open.map(|a| (a.name.clone(), a.value.clone())).collect();
        let now = self.read(id, at, open);
        now.is_some_and(|now| now.answers.iter().any(|a| a.handling.is_password()))
    }

    /// Reads a form by what its page was at that time. `None` when there never was such a page.
    pub fn read(
        &self,
        id: Uuid,
        at: DateTime<Utc>,
        typed: Vec<(String, Option<String>)>,
    ) -> Option<Typed> {
        let versions: Vec<&Page> = self.0.iter().filter(|p| p.id == id).collect();
        let then = versions.iter().position(|p| p.until.is_none_or(|u| at < u));
        let then = then.unwrap_or(versions.len().checked_sub(1)?);
        let (before, after) = versions.split_at(then);
        let near: Vec<&Page> = after.iter().chain(before.iter().rev()).copied().collect();
        let field = |name: &str| {
            let mut same = near
                .iter()
                .flat_map(|p| p.fields.iter().find(|f| f.name == name));
            // What nobody knows is treated as if it were a secret.
            let Some(field) = same.next() else {
                let handling = match near.first() {
                    Some(page) if page.leaves_passwords_out() => Handling::MaskedPassword,
                    _ => Handling::Password,
                };
                return (name.to_string(), handling);
            };
            // An agent can be behind, so what was a password at any time is one.
            let mut locked = same.map(|f| f.handling).filter(|h| h.is_password());
            let handling = match field.handling {
                Handling::Keep | Handling::Username => locked.next().unwrap_or(field.handling),
                handling => handling,
            };
            (field.label.clone(), handling)
        };
        let mut passwords = Vec::new();
        let answers = typed
            .into_iter()
            .enumerate()
            .map(|(number, (name, value))| {
                let (label, handling) = field(&name);
                let mut value = value.filter(|_| handling.keeps_value());
                if handling.is_password() {
                    let password = value.take_if(|v| !v.is_empty());
                    passwords.extend(password.map(|typed| match handling {
                        // The agent did this already, unless it did not know yet.
                        Handling::MaskedPassword => {
                            let masked = Masked::known(&typed);
                            (number, masked.to_string(), Looks::of_masked(masked))
                        }
                        _ => {
                            let looks = Looks::of(&typed);
                            (number, typed, looks)
                        }
                    }));
                }
                Answer {
                    name,
                    label,
                    handling,
                    value,
                }
            });
        Some(Typed {
            answers: answers.collect(),
            service: near.iter().find_map(|p| p.service),
            passwords,
        })
    }
}
