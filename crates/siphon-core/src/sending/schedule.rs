//! When the emails of a campaign go out.

use chrono::{DateTime, Datelike, Days, NaiveTime, TimeDelta, Utc, Weekday};
use chrono_tz::Tz;

use crate::campaigns::local;

/// The time that was chosen for the emails of a campaign.
#[derive(Clone, Debug)]
pub struct Schedule {
    /// When the campaign begins.
    pub begins: DateTime<Utc>,
    /// Nothing goes out before. Later than `begins` when a campaign goes on after a pause.
    pub from: DateTime<Utc>,
    /// The end of the engagement.
    pub until: DateTime<Utc>,
    /// Over how many days, or working days, all emails are spread. 0 is as fast as possible.
    pub days: u32,
    /// Only from Monday to Friday between these.
    pub hours: Option<(NaiveTime, NaiveTime)>,
    pub tz: Tz,
    /// How many emails the campaign has altogether, with those that are out.
    pub all: usize,
}

type Span = (DateTime<Utc>, DateTime<Utc>);

impl Schedule {
    /// The spans in which emails may go out, from a moment on until another.
    fn spans(&self, from: DateTime<Utc>, until: DateTime<Utc>) -> impl Iterator<Item = Span> {
        let (hours, tz) = (self.hours, self.tz);
        let first = from.with_timezone(&tz).date_naive();
        let days = first.iter_days().map(move |day| match hours {
            Some((a, b)) => (day, local(day, a, tz), local(day, b, tz)),
            None => (day, from, until),
        });
        let days = days.take_while(move |(_, start, _)| *start < until);
        // Without hours there is only one span.
        let days = days.take(if hours.is_some() { usize::MAX } else { 1 });
        days.filter(move |(day, ..)| hours.is_none() || is_workday(day.weekday()))
            .map(move |(_, start, end)| (start.max(from), end.min(until)))
            .filter(|(start, end)| start < end)
    }

    /// How much time the emails of the whole campaign get.
    fn chosen(&self) -> TimeDelta {
        let days = Days::new(self.days.into());
        if self.hours.is_none() {
            let begins = self.begins.with_timezone(&self.tz);
            let last = begins.date_naive() + days;
            let ends = local(last, begins.time(), self.tz);
            // The clocks can be set back, so that a time comes twice.
            return (ends - self.begins).max(TimeDelta::zero());
        }
        // Two days without work follow after at most five with it.
        let far = self.begins + days + days + Days::new(7);
        let days = self.days as usize;
        length(self.spans(self.begins, far).take(days))
    }

    /// How much time is left for emails.
    fn left(&self) -> TimeDelta {
        length(self.spans(self.from, self.until))
    }

    /// Whether any email can go out at all.
    pub fn has_time(&self) -> bool {
        self.spans(self.from, self.until).next().is_some()
    }

    /// Whether the engagement ends before the time that was chosen is over.
    pub fn is_cut(&self) -> bool {
        self.left() < self.chosen()
    }
}

fn length(spans: impl Iterator<Item = Span>) -> TimeDelta {
    spans.map(|(start, end)| end - start).sum()
}

fn is_workday(day: Weekday) -> bool {
    !matches!(day, Weekday::Sat | Weekday::Sun)
}

/// When each of `count` emails is due, the first one first. The pace is the same after a pause as
/// before, and faster only if the engagement ends too early for it. Empty when there is no time left.
pub fn plan(count: usize, s: &Schedule) -> Vec<DateTime<Utc>> {
    let share = |time: TimeDelta, part: usize, all: usize| {
        let ms = i128::from(time.num_milliseconds()) * part as i128 / all.max(1) as i128;
        TimeDelta::milliseconds(i64::try_from(ms).unwrap_or(i64::MAX / 2))
    };
    let needed = share(s.chosen(), count, s.all);
    let time = needed.min(s.left());
    let mut spans = s.spans(s.from, s.until);
    let Some(mut span) = spans.next() else {
        return Vec::new();
    };
    // Where this span begins, counted in time for emails.
    let mut before = TimeDelta::zero();
    let mut due = Vec::with_capacity(count);
    for i in 0..count {
        let place = share(time, i, count);
        while place - before >= span.1 - span.0 {
            let Some(next) = spans.next() else { break };
            before += span.1 - span.0;
            span = next;
        }
        due.push(span.0 + (place - before));
    }
    due
}

/// Whether emails may go out at this moment.
pub(crate) fn is_open(hours: Option<(NaiveTime, NaiveTime)>, tz: Tz, now: DateTime<Utc>) -> bool {
    let now = now.with_timezone(&tz);
    hours.is_none_or(|(from, to)| is_workday(now.weekday()) && (from..to).contains(&now.time()))
}

#[cfg(test)]
mod tests {
    use chrono::Timelike;

    use super::*;

    const WARSAW: Tz = chrono_tz::Europe::Warsaw;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn hour(h: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, 0, 0).unwrap()
    }

    /// From this moment on, with a lot of time.
    fn from(begins: &str, days: u32) -> Schedule {
        let begins = at(begins);
        Schedule {
            begins,
            from: begins,
            until: begins + TimeDelta::days(100),
            days,
            hours: None,
            tz: WARSAW,
            all: 0,
        }
    }

    fn planned(count: usize, mut s: Schedule) -> Vec<DateTime<Utc>> {
        s.all = s.all.max(count);
        plan(count, &s)
    }

    fn shown(times: &[DateTime<Utc>]) -> Vec<String> {
        let local = |t: &DateTime<Utc>| t.with_timezone(&WARSAW).format("%a %H:%M").to_string();
        times.iter().map(local).collect()
    }

    #[test]
    fn as_fast_as_possible_is_at_once() {
        let begins = "2026-11-02T08:00:00Z";
        assert_eq!(planned(3, from(begins, 0)), [at(begins); 3]);
        assert!(planned(0, from(begins, 0)).is_empty());
    }

    #[test]
    fn they_are_spread_evenly_over_the_days() {
        let times = planned(4, from("2026-11-02T08:00:00Z", 2));
        let expected = ["Mon 09:00", "Mon 21:00", "Tue 09:00", "Tue 21:00"];
        assert_eq!(shown(&times), expected);
    }

    #[test]
    fn working_hours_are_from_monday_to_friday() {
        // A Thursday, in the middle of the day.
        let s = Schedule {
            hours: Some((hour(9), hour(17))),
            ..from("2026-11-05T12:00:00Z", 3)
        };
        let times = planned(200, s);
        assert_eq!(times.len(), 200);
        assert!(times.is_sorted());
        for t in &times {
            let t = t.with_timezone(&WARSAW);
            assert!((9..17).contains(&t.hour()), "{t}");
            assert!(!matches!(t.weekday(), Weekday::Sat | Weekday::Sun), "{t}");
        }
        let days: std::collections::BTreeSet<_> = times.iter().map(|t| t.date_naive()).collect();
        let days: Vec<String> = days.iter().map(ToString::to_string).collect();
        assert_eq!(days, ["2026-11-05", "2026-11-06", "2026-11-09"]);
        // 4 hours are left on the first day, then 8 on each.
        let first = times.iter().filter(|t| t.date_naive().day() == 5).count();
        assert_eq!(first, 40);
    }

    #[test]
    fn outside_of_working_hours_the_first_one_waits() {
        for (begins, first) in [
            ("2026-11-06T17:00:00Z", "Mon 09:00"),
            ("2026-11-07T10:00:00Z", "Mon 09:00"),
            ("2026-11-05T05:00:00Z", "Thu 09:00"),
            ("2026-11-05T16:00:00Z", "Fri 09:00"),
        ] {
            for days in [0, 1] {
                let s = Schedule {
                    hours: Some((hour(9), hour(17))),
                    ..from(begins, days)
                };
                assert_eq!(shown(&planned(1, s)), [first], "{begins}");
            }
        }
    }

    /// 2027-03-28 has 23 hours in Warsaw, 2026-10-25 has 25.
    #[test]
    fn a_day_ends_at_the_same_time_when_the_clocks_change() {
        for (begins, hours) in [
            ("2027-03-27T11:00:00Z", 23),
            ("2026-10-24T10:00:00Z", 25),
            ("2026-10-26T11:00:00Z", 24),
        ] {
            let count = hours as usize * 2;
            let times = planned(count, from(begins, 1));
            let half = TimeDelta::minutes(30);
            assert_eq!(times[1] - times[0], half, "{begins}");
            assert_eq!(times[count - 1] + half - times[0], TimeDelta::hours(hours));
        }
        // Working hours are those of the wall clock on both sides.
        for (begins, before, after) in [
            ("2027-03-26T08:00:00Z", 8, 7),
            ("2026-10-23T07:00:00Z", 7, 8),
        ] {
            let s = Schedule {
                hours: Some((hour(9), hour(17))),
                ..from(begins, 2)
            };
            let times = planned(2, s);
            assert_eq!(
                times.iter().map(Timelike::hour).collect::<Vec<_>>(),
                [before, after]
            );
            assert_eq!(shown(&times), ["Fri 09:00", "Mon 09:00"]);
        }
    }

    #[test]
    fn after_a_pause_the_rest_goes_out_at_the_same_pace() {
        let mut s = from("2026-11-02T08:00:00Z", 4);
        s.all = 8;
        s.from = at("2026-11-20T10:00:00Z");
        let times = plan(3, &s);
        assert_eq!(times[0], s.from);
        assert_eq!(times[2] - times[0], TimeDelta::hours(24));
    }

    #[test]
    fn everybody_gets_it_before_the_engagement_ends() {
        let mut s = from("2026-11-02T08:00:00Z", 10);
        s.until = s.begins + TimeDelta::hours(10);
        let times = planned(10, s.clone());
        assert_eq!(times[9], s.begins + TimeDelta::hours(9));
        // Saturday and Sunday are no time at all.
        s.hours = Some((hour(9), hour(17)));
        s.from = at("2026-11-07T08:00:00Z");
        s.until = at("2026-11-08T23:00:00Z");
        assert!(planned(10, s.clone()).is_empty());
        s.hours = None;
        s.from = s.until;
        assert!(planned(10, s).is_empty());
    }

    #[test]
    fn working_hours_count_at_every_moment() {
        let hours = Some((hour(9), hour(17)));
        for (now, open) in [
            ("2026-11-06T07:59:59Z", false),
            ("2026-11-06T08:00:00Z", true),
            ("2026-11-06T15:59:59Z", true),
            ("2026-11-06T16:00:00Z", false),
            ("2026-11-07T10:00:00Z", false),
        ] {
            assert_eq!(is_open(hours, WARSAW, at(now)), open, "{now}");
            assert!(is_open(None, WARSAW, at(now)));
        }
    }
}
