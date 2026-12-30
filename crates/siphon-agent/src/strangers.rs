//! Requests without a valid link: how many somebody sends, and whether they are trying links out.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use siphon_protocol::link::TokenHash;
use uuid::Uuid;

const MINUTE: Duration = Duration::from_secs(60);
const REQUESTS_PER_MINUTE: u32 = 60;
/// More different wrong links than this in a minute are no typing mistakes.
const WRONG_PER_MINUTE: usize = 10;
/// Nobody can fill the memory by coming from everywhere at once.
const SOURCES_MAX: usize = 10_000;

/// What came from one address, or from one IPv6 network, in a minute.
struct Source {
    start: Instant,
    requests: u32,
    /// Requests of people with a link.
    guests: u32,
    /// Different ones, as far as they are needed.
    wrong: Vec<TokenHash>,
}

#[derive(Default)]
struct Counts {
    sources: HashMap<IpAddr, Source>,
    /// By site: all wrong links, and when it last looked as if somebody was trying them out.
    wrong: HashMap<Uuid, (u64, Option<DateTime<Utc>>)>,
}

#[derive(Default)]
pub struct Strangers(Mutex<Counts>);

/// Whoever has one IPv6 address usually has a whole /64 of them.
pub(crate) fn source(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) => Ipv6Addr::from_bits(ip.to_bits() & u128::MAX << 64).into(),
        short => short,
    }
}

impl Counts {
    /// What came from there in this minute.
    fn source(&mut self, from: IpAddr, now: Instant) -> &mut Source {
        let from = source(from);
        if self.sources.len() >= SOURCES_MAX && !self.sources.contains_key(&from) {
            self.sources.retain(|_, s| now - s.start < MINUTE);
            if self.sources.len() >= SOURCES_MAX {
                self.sources.clear();
            }
        }
        let new = || Source {
            start: now,
            requests: 0,
            guests: 0,
            wrong: Vec::new(),
        };
        let found = self.sources.entry(from).or_insert_with(new);
        if now - found.start >= MINUTE {
            *found = new();
        }
        found
    }
}

impl Strangers {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts a request with a valid link. Its browser may ask for something without one as well,
    /// such as an icon.
    pub fn guest(&self, from: IpAddr, now: Instant) {
        let mut counts = self.counts();
        let source = counts.source(from, now);
        source.guests = source.guests.saturating_add(1);
    }

    /// Counts a request without a valid link. Returns whether it gets an answer.
    pub fn allow(&self, from: IpAddr, now: Instant) -> bool {
        let mut counts = self.counts();
        let source = counts.source(from, now);
        source.requests = source.requests.saturating_add(1);
        source.requests <= REQUESTS_PER_MINUTE.saturating_add(source.guests)
    }

    /// Counts a link that nobody was given. Returns whether somebody has just been noticed who is
    /// trying links out.
    pub fn wrong_link(&self, site: Uuid, from: IpAddr, link: TokenHash, now: Instant) -> bool {
        let mut counts = self.counts();
        let wrong = &mut counts.source(from, now).wrong;
        let mut noticed = false;
        if wrong.len() <= WRONG_PER_MINUTE && !wrong.contains(&link) {
            wrong.push(link);
            noticed = wrong.len() > WRONG_PER_MINUTE;
        }
        let (count, probed) = counts.wrong.entry(site).or_default();
        *count += 1;
        if noticed {
            *probed = Some(Utc::now());
        }
        noticed
    }

    /// The wrong links at a site since the program was started, and when somebody was last noticed
    /// who was trying them out.
    pub fn at(&self, site: Uuid) -> (u64, Option<DateTime<Utc>>) {
        self.counts().wrong.get(&site).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use siphon_protocol::link::Token;

    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn a_source_gets_sixty_answers_a_minute() {
        let strangers = Strangers::default();
        let start = Instant::now();
        let allow = |from: &str, at: Instant| strangers.allow(ip(from), at);
        for n in 0..60 {
            // Whoever has one IPv6 address has a whole network of them.
            assert!(allow(&format!("2001:db8:0:1::{n}"), start), "{n}");
            assert!(allow("192.0.2.1", start), "{n}");
        }
        assert!(!allow("2001:db8:0:1:ffff::", start));
        assert!(!allow("192.0.2.1", start));
        assert!(allow("2001:db8:0:2::1", start));
        assert!(allow("192.0.2.2", start));
        assert!(allow("192.0.2.1", start + MINUTE));
    }

    /// Browsers ask for an icon without the link, and an office has one address for everybody.
    #[test]
    fn who_has_a_link_makes_room_for_their_browser() {
        let strangers = Strangers::default();
        let (office, start) = (ip("192.0.2.1"), Instant::now());
        for n in 0..500 {
            strangers.guest(office, start);
            assert!(strangers.allow(office, start), "{n}");
        }
        for _ in 0..REQUESTS_PER_MINUTE {
            assert!(strangers.allow(office, start));
        }
        assert!(!strangers.allow(office, start));
        assert!(strangers.allow(office, start + MINUTE));
    }

    #[test]
    fn many_different_wrong_links_are_no_accident() {
        let strangers = Strangers::default();
        let (site, other, start) = (Uuid::new_v4(), Uuid::new_v4(), Instant::now());
        let wrong = |from: &str, link: &Token, at: Instant| {
            strangers.wrong_link(site, ip(from), link.hash(), at)
        };
        // One link with a typing mistake, opened again and again.
        let same = Token::random();
        for _ in 0..20 {
            assert!(!wrong("192.0.2.1", &same, start));
        }
        assert_eq!(strangers.at(site), (20, None));
        // Every minute, and everybody, for themselves.
        for n in 0..30 {
            let later = start + MINUTE * (n / 10);
            let from = format!("198.51.100.{}", n % 3);
            assert!(!wrong(&from, &Token::random(), later));
        }
        assert_eq!(strangers.at(site), (50, None));

        for _ in 0..10 {
            assert!(!wrong("192.0.2.9", &Token::random(), start));
        }
        assert!(wrong("192.0.2.9", &Token::random(), start));
        let (count, probed) = strangers.at(site);
        assert_eq!(count, 61);
        assert!(probed.is_some());
        // Said once.
        assert!(!wrong("192.0.2.9", &Token::random(), start));
        assert_eq!(strangers.at(site), (62, probed));
        assert_eq!(strangers.at(other), (0, None));
    }

    #[test]
    fn many_sources_do_not_fill_the_memory() {
        let strangers = Strangers::default();
        let start = Instant::now();
        for n in 0..50_000u32 {
            let from = std::net::Ipv4Addr::from_bits(n).into();
            assert!(strangers.allow(from, start));
            assert!(strangers.counts().sources.len() <= SOURCES_MAX);
        }
        assert!(!strangers.counts().sources.is_empty());
    }
}
