//! Which visits were not made by the person who got the link.
//!
//! Mail programs and security gateways open links by themselves, often seconds after an email
//! arrived. Everybody gets the same page. Afterwards such visits are marked with the reason and
//! counted apart. Whoever types or moves on a page is a person, whatever their program says.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use super::programs;

/// A page that was opened so soon after the email without a sign of a person.
const SOON: TimeDelta = TimeDelta::seconds(30);
/// The picture. People can see an email as soon as it is there, so the time is shorter.
const PICTURE_SOON: TimeDelta = TimeDelta::seconds(5);
/// Nobody reads one page and opens another in this time.
const AT_ONCE: TimeDelta = TimeDelta::seconds(1);
/// A visit is compared with so many before and after it.
const BESIDE: usize = 20;

/// Why a visit looks as if a program made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// It says so itself.
    Program,
    /// It asked only whether the page is there.
    Head,
    /// It came right after the email.
    Soon,
    /// It opened several pages in one moment.
    Pages,
}

impl Reason {
    /// For people, without what differs from visit to visit.
    pub fn text(self) -> &'static str {
        match self {
            Self::Program => "It says that it is a program",
            Self::Head => "It asked only whether the page is there",
            Self::Soon => "It came right after the email",
            Self::Pages => "It opened several pages in one moment",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Automatic(Reason),
    /// Another browser in another network than the first one. It can be the phone of the same
    /// person.
    PassedOn,
}

impl Mark {
    /// As it is stored.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Automatic(Reason::Program) => "program",
            Self::Automatic(Reason::Head) => "head",
            Self::Automatic(Reason::Soon) => "soon",
            Self::Automatic(Reason::Pages) => "pages",
            Self::PassedOn => "passed_on",
        }
    }

    pub fn read(stored: &str) -> Option<Self> {
        Some(match stored {
            "program" => Self::Automatic(Reason::Program),
            "head" => Self::Automatic(Reason::Head),
            "soon" => Self::Automatic(Reason::Soon),
            "pages" => Self::Automatic(Reason::Pages),
            "passed_on" => Self::PassedOn,
            _ => return None,
        })
    }

    /// For people. `after` is the time since the email.
    pub fn text(self, user_agent: &str, after: Option<TimeDelta>) -> String {
        match self {
            Self::PassedOn => "maybe passed on: another browser in another network".into(),
            Self::Automatic(Reason::Program) => match programs::automatic(user_agent) {
                Some(name) => format!("automatic: {name}"),
                None => "automatic: its program says so".into(),
            },
            Self::Automatic(Reason::Head) => {
                "automatic: asked only whether the page is there".into()
            }
            Self::Automatic(Reason::Pages) => "automatic: several pages in one moment".into(),
            Self::Automatic(Reason::Soon) => match after.map(|a| a.num_seconds()) {
                Some(1) => "automatic: 1 second after the email".into(),
                Some(seconds) if seconds > 1 => {
                    format!("automatic: {seconds} seconds after the email")
                }
                _ => "automatic: at the moment the email was sent".into(),
            },
        }
    }
}

/// Something that happened with one link.
#[derive(Clone, Debug)]
pub struct Event<'a> {
    /// As in the database.
    pub kind: &'a str,
    pub stage: Uuid,
    /// By the same clock as the times of the email.
    pub at: DateTime<Utc>,
    pub ip: &'a str,
    pub user_agent: &'a str,
    /// It asked only for the head of the page.
    pub head: bool,
}

/// When the email of a link left: when it began to, and when the mail server had taken it, each
/// time that it was sent.
#[derive(Clone, Debug, Default)]
pub struct Sent(Vec<DateTime<Utc>>);

impl Sent {
    pub fn new(times: &[DateTime<Utc>]) -> Self {
        let mut times = times.to_vec();
        times.sort_unstable();
        Self(times)
    }

    pub fn first(&self) -> Option<DateTime<Utc>> {
        self.0.first().copied()
    }

    /// How long after the email something happened. `None` when it was before.
    pub fn until(&self, at: DateTime<Utc>) -> Option<TimeDelta> {
        let last = self.0.iter().rev().find(|t| **t <= at)?;
        Some(at - last)
    }

    /// Whether something happened right after the email. Nobody has a link before it is sent the
    /// first time: if it was a little earlier, two clocks differ.
    fn is_soon(&self, at: DateTime<Utc>, soon: TimeDelta) -> bool {
        match self.until(at) {
            Some(after) => after <= soon,
            None => self.first().is_some_and(|first| first - at <= soon),
        }
    }
}

impl Event<'_> {
    /// Only these can be made by a program.
    fn is_visit(&self) -> bool {
        matches!(
            self.kind,
            "visited"
                | "refused"
                | "opened"
                | "scanned"
                | "attachment_opened"
                | "attachment_followed"
        )
    }

    /// Mail programs and those that show files load pictures from anywhere, so it says nothing about
    /// who has the link.
    fn is_picture(&self) -> bool {
        matches!(self.kind, "opened" | "attachment_opened")
    }

    fn is_from_person(&self) -> bool {
        matches!(self.kind, "active" | "submitted")
    }

    /// Whether another page was opened in the same moment. `all` are in the order of their time.
    fn has_company(&self, all: &[&Event<'_>], place: usize) -> bool {
        let close = |o: &&&Event<'_>| (o.at - self.at).abs() <= AT_ONCE;
        let other = |o: &&Event<'_>| o.kind == "visited" && o.stage != self.stage;
        let before = all[..place].iter().rev().take(BESIDE).take_while(close);
        let after = all[place + 1..].iter().take(BESIDE).take_while(close);
        self.kind == "visited" && before.chain(after).any(other)
    }
}

/// Whether two addresses probably belong to the same connection. Many providers change the last
/// part from time to time.
fn near(a: &str, b: &str) -> bool {
    let network = |ip: &str| match ip.parse::<IpAddr>().ok()?.to_canonical() {
        IpAddr::V4(ip) => Some(ip.octets()[..3].to_vec()),
        IpAddr::V6(ip) => Some(ip.octets()[..6].to_vec()),
    };
    a == b || network(a).is_some_and(|n| network(b) == Some(n))
}

/// Everything that happened with one link, in any order. Returns the mark of each event.
pub fn of(sent: &Sent, events: &[Event<'_>]) -> Vec<Option<Mark>> {
    // There can be thousands, so each is compared only with those beside it.
    let mut visitors: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
    for (number, e) in events.iter().enumerate() {
        let visitor = visitors.entry((e.ip, e.user_agent)).or_default();
        visitor.push(number);
    }
    let mut marks = vec![None; events.len()];
    for ((_, user_agent), mut own) in visitors {
        if own.iter().any(|n| events[*n].is_from_person()) {
            continue;
        }
        let says_so = programs::automatic(user_agent).is_some();
        own.retain(|n| events[*n].is_visit());
        own.sort_by_key(|n| events[*n].at);
        let visits: Vec<&Event<'_>> = own.iter().map(|n| &events[*n]).collect();
        for (place, number) in own.iter().enumerate() {
            let e = visits[place];
            let soon = if e.kind == "opened" {
                PICTURE_SOON
            } else {
                SOON
            };
            let reason = if says_so {
                Some(Reason::Program)
            } else if e.head {
                Some(Reason::Head)
            } else if sent.is_soon(e.at, soon) {
                Some(Reason::Soon)
            } else {
                e.has_company(&visits, place).then_some(Reason::Pages)
            };
            marks[*number] = reason.map(Mark::Automatic);
        }
    }

    // People scan a QR code with their phone while they sit at their computer.
    let phones = events.iter().filter(|e| e.kind == "scanned");
    let phones: HashSet<(&str, &str)> = phones.map(|e| (e.ip, e.user_agent)).collect();
    let says_who = |e: &Event<'_>| !e.is_picture() && !phones.contains(&(e.ip, e.user_agent));
    let people = events.iter().zip(&marks);
    let people = people.filter(|(e, mark)| mark.is_none() && says_who(e));
    let Some((first, _)) = people.min_by_key(|(e, _)| e.at) else {
        return marks;
    };
    let browser = programs::name(first.user_agent);
    for (e, mark) in events.iter().zip(&mut marks) {
        let other = !near(e.ip, first.ip) && programs::name(e.user_agent) != browser;
        if mark.is_none() && says_who(e) && other {
            *mark = Some(Mark::PassedOn);
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    const FIREFOX: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";
    const PHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) \
        AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1";

    fn began() -> DateTime<Utc> {
        "2026-11-03T09:14:00Z".parse().unwrap()
    }

    fn sent() -> Sent {
        Sent::new(&[began()])
    }

    fn event(kind: &'static str, page: u128, after_ms: i64) -> Event<'static> {
        Event {
            kind,
            stage: Uuid::from_u128(page),
            at: began() + TimeDelta::milliseconds(after_ms),
            ip: "198.51.100.7",
            user_agent: FIREFOX,
            head: false,
        }
    }

    fn reasons(events: &[Event<'_>]) -> Vec<&'static str> {
        let marks = of(&sent(), events).into_iter();
        marks.map(|m| m.map_or("", Mark::as_str)).collect()
    }

    #[test]
    fn a_person_is_not_marked() {
        let events = [
            event("opened", 0, 60_000),
            event("visited", 1, 90_000),
            event("active", 1, 92_000),
            event("submitted", 1, 120_000),
            event("visited", 2, 120_100),
            event("submitted", 2, 140_000),
            event("finished", 3, 140_000),
            event("visited", 3, 140_100),
        ];
        assert_eq!(reasons(&events), [""; 8]);
        // Somebody who looks and goes away again.
        assert_eq!(reasons(&[event("visited", 1, 45_000)]), [""]);
    }

    #[test]
    fn seconds_after_the_email_it_is_a_program() {
        for (after, mark) in [(0, "soon"), (2_000, "soon"), (30_000, "soon"), (31_000, "")] {
            assert_eq!(reasons(&[event("visited", 1, after)]), [mark], "{after}");
        }
        assert_eq!(reasons(&[event("refused", 1, 2_000)]), ["soon"]);
        for (after, mark) in [(2_000, "soon"), (8_000, "")] {
            assert_eq!(reasons(&[event("opened", 0, after)]), [mark], "{after}");
        }
        // Somebody who was quick.
        let quick = [event("visited", 1, 9_000), event("active", 1, 10_000)];
        assert_eq!(reasons(&quick), ["", ""]);
        let form = [event("visited", 1, 9_000), event("submitted", 1, 25_000)];
        assert_eq!(reasons(&form), ["", ""]);
    }

    #[test]
    fn files_and_qr_codes_can_be_opened_by_programs_too() {
        for kind in ["scanned", "attachment_opened", "attachment_followed"] {
            // Nobody opens a file in the same seconds in which they see the email.
            for (after, mark) in [(8_000, "soon"), (30_000, "soon"), (31_000, "")] {
                assert_eq!(reasons(&[event(kind, 7, after)]), [mark], "{kind} {after}");
            }
            let head = Event {
                head: true,
                ..event(kind, 7, 90_000)
            };
            assert_eq!(reasons(&[head]), ["head"], "{kind}");
        }
    }

    #[test]
    fn a_phone_that_scanned_the_code_is_the_same_person() {
        let phone = |kind, page, after| Event {
            ip: "203.0.113.77",
            user_agent: PHONE,
            ..event(kind, page, after)
        };
        let desk = event("visited", 1, 60_000);
        let scanned = [phone("scanned", 0, 90_000), phone("visited", 1, 90_100)];
        let events = [desk.clone(), scanned[0].clone(), scanned[1].clone()];
        assert_eq!(reasons(&events), ["", "", ""]);
        // The other way round, too.
        let desk = event("visited", 1, 120_000);
        let events = [scanned[0].clone(), scanned[1].clone(), desk];
        assert_eq!(reasons(&events), ["", "", ""]);
        // Without the code nobody knows whose phone it is.
        let events = [event("visited", 1, 60_000), phone("visited", 1, 90_000)];
        assert_eq!(reasons(&events), ["", "passed_on"]);
        // A file is loaded by a program of its own, and that says nothing about who has the link.
        let events = [
            event("visited", 1, 60_000),
            phone("attachment_opened", 7, 90_000),
            phone("attachment_followed", 7, 95_000),
        ];
        assert_eq!(reasons(&events), ["", "", "passed_on"]);
    }

    #[test]
    fn a_gateway_can_be_faster_than_the_answer_of_the_mail_server() {
        let visit = [event("visited", 1, 4_000)];
        let later = |after| began() + after;
        let soon = Some(Mark::Automatic(Reason::Soon));
        let taken_later = Sent::new(&[later(TimeDelta::seconds(10)), began()]);
        assert_eq!(of(&taken_later, &visit), [soon]);
        // It left a second time long after, and that visit was still made by a program.
        let again = Sent::new(&[began(), later(TimeDelta::days(1))]);
        assert_eq!(of(&again, &visit), [soon]);
        assert_eq!(of(&Sent::default(), &visit), [None]);
    }

    #[test]
    fn clocks_can_differ_a_little() {
        for (after, mark) in [(-3_000, "soon"), (-30_000, "soon"), (-31_000, "")] {
            assert_eq!(reasons(&[event("visited", 1, after)]), [mark], "{after}");
        }
        assert_eq!(reasons(&[event("opened", 0, -8_000)]), [""]);
        // Right before it is sent again somebody can have the link already.
        let again = Sent::new(&[began() - TimeDelta::days(1), began()]);
        assert_eq!(of(&again, &[event("visited", 1, -3_000)]), [None]);
    }

    #[test]
    fn a_program_beside_a_person_is_marked_alone() {
        let gateway = Event {
            ip: "203.0.113.9",
            ..event("visited", 1, 2_000)
        };
        let events = [
            gateway,
            event("visited", 1, 900_000),
            event("active", 1, 901_000),
        ];
        assert_eq!(reasons(&events), ["soon", "", ""]);
    }

    #[test]
    fn several_pages_in_one_moment() {
        let events = [
            event("visited", 1, 3_600_000),
            event("visited", 2, 3_600_200),
            event("visited", 3, 3_600_300),
        ];
        assert_eq!(reasons(&events), ["pages"; 3]);
        // The same page twice, or one after the other.
        let twice = [
            event("visited", 1, 3_600_000),
            event("visited", 1, 3_600_100),
        ];
        assert_eq!(reasons(&twice), ["", ""]);
        let slow = [
            event("visited", 1, 3_600_000),
            event("visited", 2, 3_604_000),
        ];
        assert_eq!(reasons(&slow), ["", ""]);
    }

    #[test]
    fn another_browser_in_another_network() {
        let colleague = |kind, after| Event {
            ip: "203.0.113.9",
            user_agent: PHONE,
            ..event(kind, 1, after)
        };
        let first = event("visited", 1, 600_000);
        let events = [
            colleague("submitted", 990_000),
            colleague("visited", 900_000),
            first.clone(),
            colleague("opened", 700_000),
        ];
        assert_eq!(reasons(&events), ["passed_on", "passed_on", "", ""]);
        // Only one of both is not enough: a laptop that is carried home, or two browsers.
        let home = Event {
            user_agent: FIREFOX,
            ..colleague("visited", 900_000)
        };
        let phone = Event {
            ip: "198.51.100.200",
            ..colleague("visited", 900_000)
        };
        for other in [home, phone] {
            assert_eq!(reasons(&[first.clone(), other]), ["", ""]);
        }
        // A new version of the same browser, and a gateway that came first.
        let newer = Event {
            user_agent: "Mozilla/5.0 (X11; Linux x86_64; rv:141.0) Gecko/20100101 Firefox/141.0",
            ..colleague("visited", 900_000)
        };
        assert_eq!(reasons(&[first.clone(), newer]), ["", ""]);
        let gateway = Event {
            user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/140.0.0.0 Safari/537.36",
            ..colleague("visited", 1_000)
        };
        assert_eq!(reasons(&[gateway, first]), ["soon", ""]);
    }

    #[test]
    fn networks_are_compared_without_their_last_part() {
        for (a, b, same) in [
            ("198.51.100.7", "198.51.100.200", true),
            ("198.51.100.7", "::ffff:198.51.100.9", true),
            ("198.51.100.7", "198.51.101.7", false),
            ("2001:db8:1:2::5", "2001:db8:1:9::7", true),
            ("2001:db8:1:2::5", "2001:db8:2:2::5", false),
            ("198.51.100.7", "2001:db8::1", false),
            ("", "", true),
            ("", "198.51.100.7", false),
        ] {
            assert_eq!(near(a, b), same, "{a} {b}");
        }
    }

    /// Visits as programs really made them, an hour after an email.
    #[test]
    fn recorded_visits() {
        #[derive(Deserialize)]
        struct Recorded {
            program: String,
            visits: Vec<Visit>,
            marks: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Visit {
            after_ms: i64,
            method: String,
            page: u128,
            user_agent: String,
        }
        let all: Vec<Recorded> = serde_json::from_str(include_str!("recorded.json")).unwrap();
        assert!(all.len() > 5);
        for r in &all {
            let event = |v: &Visit| Event {
                head: v.method == "HEAD",
                user_agent: Box::leak(v.user_agent.clone().into_boxed_str()),
                ..event("visited", v.page, 3_600_000 + v.after_ms)
            };
            let events: Vec<Event<'_>> = r.visits.iter().map(event).collect();
            assert_eq!(reasons(&events), r.marks, "{}", r.program);
        }
    }

    #[test]
    fn marks_are_stored_and_explained() {
        use Reason::*;
        for reason in [Program, Head, Soon, Pages] {
            let mark = Mark::Automatic(reason);
            assert_eq!(Mark::read(mark.as_str()), Some(mark));
            assert!(mark.text("", None).starts_with("automatic: "));
        }
        assert_eq!(Mark::read("passed_on"), Some(Mark::PassedOn));
        assert_eq!(Mark::read("other"), None);
        let soon = |seconds| {
            let after = Some(TimeDelta::seconds(seconds));
            Mark::Automatic(Soon).text(FIREFOX, after)
        };
        assert_eq!(soon(2), "automatic: 2 seconds after the email");
        assert_eq!(soon(1), "automatic: 1 second after the email");
        assert_eq!(soon(0), "automatic: at the moment the email was sent");
        let curl = Mark::Automatic(Program).text("curl/8.23.0", None);
        assert_eq!(curl, "automatic: curl");
    }
}
