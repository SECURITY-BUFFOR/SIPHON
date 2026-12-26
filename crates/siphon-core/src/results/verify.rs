//! Whether what people typed is still as it arrived.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use siphon_db::Cipher;
use siphon_db::agent_events::EventRow;
use siphon_db::results::{self as db, Delivered, Stored, Unreadable};
use siphon_protocol::masked::Masked;
use siphon_protocol::message::Details;
use siphon_protocol::rules::Handling;
use siphon_protocol::seal::PrivateKey;
use uuid::Uuid;

use super::typed::Answer;
use super::{Keys, Read, details_of};
use crate::audit::{self, Entry, Event, Subject};
use crate::scenarios::aside;
use crate::{ApiError, AppContext};

/// Submissions read at a time.
const PAGE: i64 = 500;

// ---- when it arrives ----

/// What the audit log keeps of a submission.
#[derive(Serialize, Deserialize)]
struct Proof {
    id: Uuid,
    fingerprint: String,
    arrived: DateTime<Utc>,
}

/// SHA-256 of everything that the agent said about a submission: who, where, when and what. It is
/// compared for as long as the evidence is kept, so it must not change.
fn fingerprint(e: &EventRow) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"siphon/answers/v1");
    let ids = [
        e.id,
        e.agent_id,
        e.engagement_id,
        e.campaign_id,
        e.person_id,
        e.stage_id,
    ];
    for id in ids {
        h.update(id.as_bytes());
    }
    h.update(e.at.timestamp_micros().to_be_bytes());
    h.update(&e.sealed);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// One entry for the submissions of each campaign that are here for the first time.
pub(super) fn entries(ctx: &AppContext, all: &[Read]) -> Result<Vec<Entry>, ApiError> {
    let mut campaigns: BTreeMap<(Uuid, Uuid), Vec<&Delivered>> = BTreeMap::new();
    let new = all.iter().map(|r| &r.event);
    for e in new.filter(|e| e.first && e.event.kind == "submitted") {
        let of = (e.event.engagement_id, e.event.campaign_id);
        campaigns.entry(of).or_default().push(e);
    }
    let entry = |events: Vec<&Delivered>| {
        let first = events[0];
        let proof = |e: &&Delivered| Proof {
            id: e.event.id,
            fingerprint: fingerprint(&e.event),
            arrived: e.event.received,
        };
        let details = json!({
            "answers": events.iter().map(proof).collect::<Vec<_>>(),
            "engagement": first.engagement,
            "engagement_id": first.event.engagement_id,
        });
        let name = first.campaign.as_ref();
        let subject = name.map(|name| Subject::new("campaign", first.event.campaign_id, name));
        Ok(Entry::new(
            ctx,
            Event::CampaignAnswers,
            None,
            subject,
            &details,
        )?)
    };
    campaigns.into_values().map(entry).collect()
}

/// One entry for each campaign whose closed review is open again because of these events.
pub(super) fn reopened(
    ctx: &AppContext,
    all: &[Read],
    campaigns: &[Uuid],
    reason: &str,
) -> Result<Vec<Entry>, ApiError> {
    let first = |id: &Uuid| {
        let mut of = all.iter().map(|r| &r.event);
        of.find(|e| e.event.campaign_id == *id && e.campaign.is_some())
    };
    let entry = |e: &Delivered| {
        let details = json!({
            "reason": reason,
            "engagement": e.engagement,
            "engagement_id": e.event.engagement_id,
        });
        let name = e.campaign.clone().unwrap_or_default();
        let subject = Subject::new("campaign", e.event.campaign_id, name);
        let event = Event::ReviewReopened;
        Ok(Entry::new(ctx, event, None, Some(subject), &details)?)
    };
    campaigns.iter().filter_map(first).map(entry).collect()
}

// ---- later ----

#[derive(Clone, Debug, Default)]
pub struct Verified {
    pub submissions: usize,
    /// They are not as they arrived, or what was made of them is not what they say.
    pub changed: Vec<Uuid>,
    /// The audit log knows them, but they are gone, unlike their engagement.
    pub lost: Vec<Uuid>,
    /// The key that opens the original cannot be read, so nobody can tell.
    pub unchecked: usize,
    /// Nothing can be made of them.
    pub unreadable: Vec<Unreadable>,
}

#[derive(Deserialize)]
struct Logged {
    engagement_id: Uuid,
    answers: Vec<Proof>,
}

/// Whether the parts say the same as the original. `None` when nobody can tell, because the key
/// cannot be read.
fn agrees(cipher: &Cipher, s: &Stored, key: Option<&PrivateKey>) -> Option<bool> {
    let Some(answers) = &s.answers else {
        // There is nothing to compare as long as it has a problem.
        return Some(s.problem.is_some() || s.opened_at.is_none());
    };
    let e = &s.event;
    if (s.participation, s.stage) != (Some(e.person_id), Some(e.stage_id)) {
        return Some(false);
    }
    let original = details_of(e, Some(key?));
    Some(original.is_ok_and(|original| says(cipher, s, answers, &original)))
}

/// Whether these sealed answers, with their passwords, are what the original says.
fn says(cipher: &Cipher, s: &Stored, answers: &[u8], original: &Details) -> bool {
    let Ok(answers) = cipher.dec_json::<Vec<Answer>>(answers) else {
        return false;
    };
    let mut passwords = HashMap::new();
    for (position, sealed) in s.positions.iter().zip(&s.passwords) {
        let Ok(password) = cipher.dec_str(sealed) else {
            return false;
        };
        passwords.insert(*position, password);
    }
    let same =
        |(number, ((name, typed), answer)): (usize, (&(String, Option<String>), &Answer))| {
            let password = i32::try_from(number).ok().and_then(|n| passwords.get(&n));
            let kept = answer.value.as_ref().or(password);
            let shortened = || {
                let short = typed.as_ref().map(|t| Masked::known(t).to_string());
                answer.handling == Handling::MaskedPassword && password == short.as_ref()
            };
            let as_typed = kept == typed.as_ref() || shortened();
            *name == answer.name && (as_typed || !answer.handling.keeps_value())
        };
    let pairs = original.fields.iter().zip(&answers);
    original.fields.len() == answers.len() && pairs.enumerate().all(same)
}

/// Compares all submissions with the audit log, and what was made of them with the original. Both
/// are as they were at one moment, because agents deliver meanwhile.
pub async fn verify(ctx: &AppContext) -> Result<Verified, ApiError> {
    let mut tx = db::at_once(&ctx.db.pool).await?;
    let mut logged = HashMap::new();
    for entry in audit::details_of(&mut tx, &ctx.cipher, Event::CampaignAnswers).await? {
        let entry: Logged = serde_json::from_value(entry)?;
        for proof in entry.answers {
            logged.insert(proof.id, (entry.engagement_id, proof));
        }
    }
    let mut v = Verified {
        unreadable: db::unreadable(&mut tx).await?,
        ..Verified::default()
    };
    let mut keys = Keys::default();
    let mut last = Uuid::nil();
    loop {
        let page = db::stored(&mut tx, last, PAGE).await?;
        let Some(newest) = page.last() else { break };
        last = newest.event.id;
        v.submissions += page.len();
        for s in &page {
            let of = s.event.engagement_id;
            keys.read(&mut *tx, &ctx.cipher, of).await?;
        }
        let cipher = ctx.cipher.clone();
        let mut proofs = HashMap::new();
        for s in &page {
            if let Some((_, proof)) = logged.remove(&s.event.id) {
                proofs.insert(s.event.id, proof);
            }
        }
        let compared = aside(move || {
            let (mut changed, mut unchecked) = (Vec::new(), 0);
            for s in &page {
                let e = &s.event;
                let proven = match proofs.get(&e.id) {
                    Some(p) => p.fingerprint == fingerprint(e) && p.arrived == e.received,
                    // It has just arrived.
                    None => s.opened_at.is_none(),
                };
                match agrees(&cipher, s, keys.of(e.engagement_id)) {
                    Some(true) if proven => {}
                    None if proven => unchecked += 1,
                    _ => changed.push(e.id),
                }
            }
            (changed, unchecked, keys)
        });
        let (changed, unchecked);
        (changed, unchecked, keys) = compared.await?;
        v.changed.extend(changed);
        v.unchecked += unchecked;
    }
    let engagements: HashSet<Uuid> = logged.values().map(|(e, _)| *e).collect();
    let engagements: Vec<Uuid> = engagements.into_iter().collect();
    let there = siphon_db::engagements::existing(&mut *tx, &engagements).await?;
    let lost = logged.into_iter().filter(|(_, (e, _))| there.contains(e));
    v.lost = lost.map(|(id, _)| id).collect();
    v.lost.sort_unstable();
    Ok(v)
}
