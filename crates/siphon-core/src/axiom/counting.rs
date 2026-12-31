//! What people did in several campaigns of an engagement together. Each person counts once, however
//! many campaigns they were in.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use siphon_db::Cipher;
use siphon_db::progress as db;
use siphon_db::review::AttemptRow;
use siphon_protocol::rules::Handling;
use uuid::Uuid;

use crate::campaigns::Campaign;
use crate::results::Answer;
use crate::results::hints::Looks;
use crate::results::pace::{Moments, Pace};
use crate::results::progress::{self, Pages, Step, Verdict, Went};
use crate::scenarios::aside;
use crate::{ApiError, AppContext};

/// Passwords of one person for one service in one campaign, at least one of which was real.
struct Real {
    service: Option<Uuid>,
    /// `None` when they differ, because then nobody knows which one was real.
    same: Option<Uuid>,
    longest: usize,
}

/// What one person did in all of the campaigns together.
#[derive(Default)]
pub struct Someone {
    /// As the last campaign knows it.
    pub department: String,
    /// The places of the campaigns in which they got an email.
    pub sent_in: Vec<usize>,
    pub clicked: bool,
    pub scanned: bool,
    /// They got an email that brought a file.
    pub got_file: bool,
    /// They opened one.
    pub attachment: bool,
    pub answered: bool,
    pub code: bool,
    /// They got an email in a campaign whose reports are known.
    pub heard: bool,
    pub reported: bool,
    pub gave: BTreeMap<Option<Uuid>, Verdict>,
    real: Vec<Real>,
}

impl Someone {
    pub fn was_sent(&self) -> bool {
        !self.sent_in.is_empty()
    }

    pub fn verdict(&self, service: Option<Uuid>) -> Option<Verdict> {
        self.gave.get(&service).copied()
    }

    /// What counts of all their passwords together.
    pub fn best(&self) -> Option<Verdict> {
        self.gave.values().min().copied()
    }

    pub fn was_real(&self) -> bool {
        self.best() == Some(Verdict::Real)
    }

    pub fn shorter_than(&self, length: usize) -> bool {
        self.real.iter().any(|r| r.longest < length)
    }

    /// The services for which they gave the same real password.
    pub fn reused(&self) -> HashSet<Uuid> {
        let known = || self.real.iter().filter_map(|r| r.service.zip(r.same));
        let again =
            |(service, same): &(Uuid, Uuid)| known().any(|(o, s)| s == *same && o != *service);
        known().filter(again).map(|(service, _)| service).collect()
    }
}

/// How many people gave a password, and what reviewers found out.
#[derive(Clone, Copy, Default)]
pub struct Given {
    pub gave: usize,
    pub real: usize,
    /// They could not find it out.
    pub unsure: usize,
    pub to_decide: usize,
}

/// One of the campaigns.
pub struct One {
    pub name: String,
    pub started: Option<NaiveDate>,
    pub ended: Option<NaiveDate>,
    pub sent: usize,
    pub clicked: usize,
    /// `None` when there was no QR code.
    pub scanned: Option<usize>,
    /// `None` when there was no attachment.
    pub attachment: Option<usize>,
    pub answered: usize,
    pub codes: usize,
    pub services: HashMap<Option<Uuid>, Given>,
    pub gave: usize,
    /// Those whose password was real.
    pub real: usize,
    /// `None` when nobody knows whether people reported the email.
    pub reported: Option<usize>,
    pub pace: Pace,
}

impl One {
    /// Those who gave a password before the first report.
    pub fn too_early(&self) -> usize {
        match &self.pace.before_first_report {
            Some(before) => before.password,
            None => self.gave,
        }
    }

    pub fn is_late(&self) -> bool {
        self.reported.is_some() && self.pace.first_password.is_some() && self.too_early() > 0
    }
}

/// Everything that is read of one campaign.
struct Read {
    c: Campaign,
    went: Vec<Went>,
    moments: Vec<Moments>,
    /// Participations that gave a one-time code.
    codes: HashSet<Uuid>,
    /// Pages with questions, and these.
    asking: Vec<(Uuid, Vec<String>)>,
    scanned: Option<usize>,
    attachment: Option<usize>,
    /// The names of the attachments.
    files: Vec<String>,
    attempts: Vec<AttemptRow>,
}

#[derive(Default)]
pub struct Collected {
    /// By their address.
    pub people: HashMap<String, Someone>,
    pub campaigns: Vec<One>,
    /// What the forms asked for that somebody sent.
    pub questions: Vec<String>,
    /// The names of all attachments, as somebody typed them.
    pub files: Vec<String>,
}

impl Collected {
    fn add(&mut self, cipher: &Cipher, zone: Tz, read: Read) {
        let Read {
            c,
            went,
            moments,
            codes,
            asking,
            scanned,
            attachment,
            files,
            attempts,
        } = read;
        let last_password = moments.iter().filter_map(Moments::password).max();
        let read_since = c
            .reports_read
            .zip(last_password)
            .is_some_and(|(read, last)| read > last);
        let place = self.campaigns.len();
        for (page, questions) in &asking {
            if !went.iter().any(|w| w.did(Step::Answered(*page))) {
                continue;
            }
            for question in questions {
                if !self.questions.contains(question) {
                    self.questions.push(question.clone());
                }
            }
        }
        for file in files {
            if !self.files.contains(&file) {
                self.files.push(file);
            }
        }
        let day = |at: DateTime<Utc>| at.with_timezone(&zone).date_naive();
        let known = read_since || went.iter().any(|w| w.row.reported.is_some());
        let mut one = One {
            name: c.settings.name,
            started: c.started_at.map(day),
            ended: c.ended_at.map(day),
            sent: 0,
            clicked: 0,
            scanned,
            attachment,
            answered: 0,
            codes: 0,
            services: HashMap::new(),
            gave: 0,
            real: 0,
            reported: known.then_some(0),
            pace: Pace::of(&moments, zone),
        };
        let mut real = real_ones(cipher, &went, attempts);
        for w in went {
            // Whose data is damaged has no address, and still counts.
            let who = match w.person.email.to_lowercase() {
                email if email.is_empty() => w.row.id.to_string(),
                email => email,
            };
            let someone = self.people.entry(who).or_default();
            someone.department = w.department();
            let did = |step| w.did(step);
            let answered = asking.iter().any(|(page, _)| did(Step::Answered(*page)));
            let code = codes.contains(&w.row.id);
            let reported = known && w.row.reported.is_some();
            if did(Step::Sent) {
                someone.sent_in.push(place);
                one.sent += 1;
            }
            for (did, all, here) in [
                (did(Step::Clicked), &mut someone.clicked, &mut one.clicked),
                (answered, &mut someone.answered, &mut one.answered),
                (code, &mut someone.code, &mut one.codes),
                (did(Step::Password), &mut false, &mut one.gave),
                (did(Step::Real), &mut false, &mut one.real),
            ] {
                *all |= did;
                *here += usize::from(did);
            }
            someone.scanned |= w.row.scanned;
            someone.got_file |= attachment.is_some() && did(Step::Sent);
            someone.attachment |= w.opened_a_file();
            someone.heard |= known && did(Step::Sent);
            someone.reported |= reported;
            if let Some(count) = &mut one.reported {
                *count += usize::from(reported);
            }
            for g in &w.gave {
                let verdict = Verdict::of(g);
                let best = someone.gave.entry(g.service).or_insert(verdict);
                *best = verdict.min(*best);
                let here = one.services.entry(g.service).or_default();
                here.gave += 1;
                here.real += usize::from(verdict == Verdict::Real);
            }
            someone
                .real
                .extend(real.remove(&w.row.id).unwrap_or_default());
        }
        self.campaigns.push(one);
    }

    pub fn count(&self, of: impl Fn(&Someone) -> bool) -> usize {
        self.people.values().filter(|p| of(p)).count()
    }
}

/// By their participation, what is known of the real ones among these passwords.
fn real_ones(
    cipher: &Cipher,
    went: &[Went],
    attempts: Vec<AttemptRow>,
) -> HashMap<Uuid, Vec<Real>> {
    let decided = went.iter().flat_map(|w| &w.gave);
    let decided = decided.filter(|g| Verdict::of(g) == Verdict::Real);
    let decided: HashSet<_> = decided.map(|g| (g.participation, g.service)).collect();
    let mut found: HashMap<Uuid, Vec<Real>> = HashMap::new();
    for a in attempts {
        if !decided.contains(&(a.participation, a.service)) {
            continue;
        }
        let (length, same) = match cipher.dec_json::<Looks>(&a.looks) {
            // Without the whole ones nobody can tell whether two are the same.
            Ok(looks) => (looks.length, looks.masked.is_none().then_some(a.same)),
            Err(e) => {
                tracing::error!("what is known of a password is damaged: {e}");
                // Not a short one, as far as anybody knows.
                (usize::MAX, Some(a.same))
            }
        };
        let all = found.entry(a.participation).or_default();
        match all.iter_mut().find(|r| r.service == a.service) {
            Some(known) => {
                known.same = known.same.filter(|known| Some(*known) == same);
                known.longest = known.longest.max(length);
            }
            None => all.push(Real {
                service: a.service,
                same,
                longest: length,
            }),
        }
    }
    found
}

/// The participations that typed a one-time code on one of these pages.
async fn codes(
    ctx: &AppContext,
    campaign: Uuid,
    pages: &[Uuid],
) -> Result<HashSet<Uuid>, ApiError> {
    let mut found = HashSet::new();
    let mut last = Uuid::nil();
    while !pages.is_empty() {
        let rows = db::forms_on(&ctx.db.pool, campaign, pages, last).await?;
        let Some((newest, _, _)) = rows.last() else {
            break;
        };
        last = *newest;
        let cipher = ctx.cipher.clone();
        let read = aside(move || {
            let has_code = |sealed: &[u8]| match cipher.dec_json::<Vec<Answer>>(sealed) {
                // Agents say only that there was one, and nothing when there was none.
                Ok(answers) => answers.iter().any(|a| a.handling == Handling::OneTimeCode),
                Err(e) => {
                    tracing::error!("a form of campaign {campaign} is damaged: {e}");
                    false
                }
            };
            let with = rows.into_iter().filter(|(_, _, sealed)| has_code(sealed));
            with.map(|(_, who, _)| who).collect::<Vec<Uuid>>()
        });
        found.extend(read.await?);
    }
    Ok(found)
}

/// Reads these campaigns, the first one first.
pub async fn collect(
    ctx: &AppContext,
    zone: Tz,
    campaigns: Vec<Campaign>,
) -> Result<Collected, ApiError> {
    let pool = &ctx.db.pool;
    let mut all = Collected::default();
    // One after the other, because each can be large.
    for c in campaigns {
        let (went, moments, pages) = tokio::try_join!(
            progress::went(ctx, &c),
            async { Ok(siphon_db::progress::moments(pool, c.id).await?) },
            Pages::of(ctx, &c),
        )?;
        let is_real = went.iter().any(|w| w.verdict() == Some(Verdict::Real));
        let attempts = match is_real {
            true => siphon_db::review::attempts(pool, c.id, None).await?,
            false => Vec::new(),
        };
        let asking = pages.questionnaires().map(|(page, questions)| {
            let questions = questions.into_iter().map(String::from);
            (page, questions.collect())
        });
        let read = Read {
            codes: codes(ctx, c.id, &pages.with_codes()).await?,
            scanned: progress::scanned(&went, &pages),
            attachment: progress::opened_a_file(&went, &pages),
            files: pages.files().map(String::from).collect(),
            c,
            went,
            moments: moments.into_iter().map(Moments::from).collect(),
            asking: asking.collect(),
            attempts,
        };
        let cipher = ctx.cipher.clone();
        all = aside(move || {
            all.add(&cipher, zone, read);
            all
        })
        .await?;
    }
    Ok(all)
}
