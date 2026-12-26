//! Finds out whose email somebody reported. By the link in it, which is different for everybody,
//! however mail programs and filters wrote it anew. If no link is left, by the header of the
//! engagement and the address to which the email went.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use mail_parser::{Address, Message, PartType};
use siphon_protocol::link;
use uuid::Uuid;

use super::outlook::{self, Part};
use crate::campaigns::Campaign;
use crate::campaigns::participants::{self, test_token};
use crate::engagements::Engagement;
use crate::headers;
use crate::pages::mail;
use crate::{ApiError, AppContext};

/// So many files are opened one in the other. An email that is attached in the usual way is none.
const DEPTH_MAX: usize = 5;
/// So much is read of one email, everything in it unpacked.
const ROOM: usize = 100 * 1024 * 1024;
/// An email with more parts than that is only searched as text.
const PARTS_MAX: usize = 10_000;

/// Somebody in a campaign.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Who {
    pub campaign: Uuid,
    pub participation: Uuid,
}

/// The emails of some campaigns.
#[derive(Default)]
pub struct Known {
    /// By the bytes of their links.
    links: HashMap<[u8; 16], Who>,
    tests: HashSet<[u8; 16]>,
    /// By a header that the engagement has or had, with its value, and then the address.
    addresses: HashMap<(String, String), HashMap<String, Vec<Who>>>,
    /// The addresses from which the emails were sent.
    senders: HashSet<String>,
}

/// What there is in something that was reported.
#[derive(Debug, Default)]
pub struct Found {
    pub people: Vec<Who>,
    /// Links with which operators try out a campaign.
    pub tests: usize,
    /// Nobody can say which of several campaigns this was: the link is gone.
    pub unclear: bool,
    /// Who sent the report, and when it arrived. Missing when the file is the email itself and
    /// not a report about it.
    pub sent_by: Option<String>,
    pub at: Option<DateTime<Utc>>,
}

impl Known {
    /// Emails to `except` do not count: a mailbox that is itself among the people of a campaign
    /// gets them without a report.
    pub async fn of(
        ctx: &AppContext,
        campaigns: &[(Campaign, Engagement)],
        except: Option<&str>,
    ) -> Result<Self, ApiError> {
        let mut known = Self::default();
        for (c, e) in campaigns {
            known.tests.insert(*test_token(ctx, c)?.as_bytes());
            let senders = siphon_db::reports::senders(&ctx.db.pool, c.id).await?;
            known
                .senders
                .extend(senders.iter().map(|s| s.to_lowercase()));
            let marks = e.mark.iter().chain(&e.earlier_marks);
            let marks = marks.map(|m| (m.name.to_ascii_lowercase(), headers::tidy(&m.value)));
            let marks: BTreeSet<(String, String)> = marks.collect();
            for (participation, p) in participants::of(ctx, c.id).await? {
                let address = p.person.email.to_lowercase();
                if except.is_some_and(|e| e.to_lowercase() == address) {
                    continue;
                }
                let who = Who {
                    campaign: c.id,
                    participation,
                };
                known.links.insert(*p.token().as_bytes(), who);
                for mark in &marks {
                    let addresses = known.addresses.entry(mark.clone()).or_default();
                    addresses.entry(address.clone()).or_default().push(who);
                }
            }
        }
        Ok(known)
    }

    pub fn look(&self, raw: &[u8]) -> Found {
        let mut search = Search {
            known: self,
            people: BTreeSet::new(),
            tests: HashSet::new(),
            marked: BTreeSet::new(),
            room: ROOM,
        };
        let outer = search.open(raw, 0);
        let mut unclear = false;
        if search.people.is_empty() && search.tests.is_empty() {
            for who in &search.marked {
                match who.as_slice() {
                    [one] => {
                        search.people.insert(*one);
                    }
                    _ => unclear = true,
                }
            }
        }
        let own = outer.own
            || outer
                .from
                .as_ref()
                .is_some_and(|f| self.senders.contains(f));
        Found {
            unclear: unclear && search.people.is_empty(),
            people: search.people.into_iter().collect(),
            tests: search.tests.len(),
            sent_by: outer.from.filter(|_| !own),
            at: outer.at.filter(|_| !own),
        }
    }
}

/// The email that holds everything else.
#[derive(Default)]
struct Outer {
    /// It has the header of an engagement itself, so it is no report but one of our own.
    own: bool,
    from: Option<String>,
    at: Option<DateTime<Utc>>,
}

struct Search<'a> {
    known: &'a Known,
    people: BTreeSet<Who>,
    tests: HashSet<[u8; 16]>,
    /// Those with the header and address of each email, whose link may be missing.
    marked: BTreeSet<Vec<Who>>,
    room: usize,
}

fn first(address: Option<&Address<'_>>) -> Option<String> {
    let first = address?.iter().find_map(|a| a.address())?;
    Some(first.trim().to_lowercase()).filter(|a| a.contains('@'))
}

fn arrived(m: &Message<'_>) -> Option<DateTime<Utc>> {
    let received = m.received().and_then(|r| r.date());
    let at = received.or_else(|| m.date().copied())?;
    DateTime::from_timestamp(at.to_timestamp(), 0)
}

impl Search<'_> {
    fn scan(&mut self, data: &[u8]) {
        link::each_token(data, |token| {
            let token = token.as_bytes();
            if let Some(who) = self.known.links.get(token) {
                self.people.insert(*who);
            } else if self.known.tests.contains(token) {
                self.tests.insert(*token);
            }
        });
    }

    /// Reads the lines in front of an email. Returns whether it is one of our own.
    fn head(&mut self, m: &Message<'_>) -> bool {
        // Operators can choose a header that others write, too, such as that of a mail program.
        if first(m.from()).is_some_and(|from| !self.known.senders.contains(&from)) {
            return false;
        }
        let mut own = false;
        for ((name, value), people) in &self.known.addresses {
            let there = m.header_raw(name.as_str()).map(headers::tidy);
            if there.as_ref() != Some(value) {
                continue;
            }
            let to = m.to().into_iter().flat_map(Address::iter);
            for address in to.filter_map(|a| a.address()) {
                if let Some(who) = people.get(&address.trim().to_lowercase()) {
                    self.marked.insert(who.clone());
                    own = true;
                }
            }
        }
        own
    }

    /// Opens a file inside another one, if it can hold an email. Otherwise it is only text.
    fn inside(&mut self, data: &[u8], depth: usize) {
        if depth < DEPTH_MAX && (outlook::is_one(data) || mail::is_mail(data)) {
            self.open(data, depth + 1);
        } else {
            self.scan(data);
        }
    }

    fn open(&mut self, data: &[u8], depth: usize) -> Outer {
        self.scan(data);
        let mut outer = Outer::default();
        let Some(room) = self.room.checked_sub(data.len()) else {
            return outer;
        };
        self.room = room;
        if outlook::is_one(data) {
            outlook::each(data, room, |part| match part {
                Part::Time(at) => outer.at = Some(at),
                Part::Sender(from) => {
                    let from = from.trim().trim_matches('\0').to_lowercase();
                    if from.contains('@') {
                        outer.from = Some(from);
                    }
                }
                Part::Headers(lines, is_outer) => {
                    let lines = format!("{}\r\n\r\n", lines.trim_matches('\0').trim());
                    if let Some(head) = mail::parse(lines.as_bytes()) {
                        outer.own |= self.head(&head.0) && is_outer;
                    }
                }
                Part::Data(data) => self.inside(&data, depth),
            });
            return outer;
        }
        // Each part of an email costs memory, however small it is. Links in its text were found.
        if data.windows(3).filter(|w| w == b"\n--").count() > PARTS_MAX {
            return outer;
        }
        let Some(parsed) = mail::parse(data) else {
            return outer;
        };
        outer.own = self.head(&parsed.0);
        outer.from = first(parsed.0.from());
        outer.at = arrived(&parsed.0);
        let mut waiting = vec![&parsed.0];
        while let Some(m) = waiting.pop() {
            self.head(m);
            for part in &m.parts {
                match &part.body {
                    PartType::Text(text) | PartType::Html(text) => {
                        self.inside(text.as_bytes(), depth);
                    }
                    PartType::Binary(data) | PartType::InlineBinary(data) => {
                        self.inside(data, depth);
                    }
                    PartType::Message(inner) => waiting.push(inner),
                    PartType::Multipart(_) => {}
                }
            }
        }
        outer
    }
}
