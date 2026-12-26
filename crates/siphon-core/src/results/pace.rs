//! How fast people were: from the first email of a campaign, after their own email, and over the
//! days.

use chrono::{DateTime, Days, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use serde_json::{Value, json};
use siphon_db::progress::{self as db, MomentRow};

use super::marks::Sent;
use crate::campaigns::Campaign;
use crate::engagements::Engagement;
use crate::{ApiError, AppContext};

/// Two clocks can differ by so much, and people who enter a time leave the seconds out.
const APART: TimeDelta = TimeDelta::minutes(1);
/// A line has no more points.
const POINTS_MAX: i64 = 120;
const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// "45 seconds", "1 min 30 s", "3 h 10 min": what matters, and not more.
pub(crate) fn span(seconds: i64) -> String {
    let some = |n: i64, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let parts = |big: i64, one: &str, short: &str, small: i64, rest: &str| {
        let (whole, more) = (seconds / big, seconds % big / small);
        match more {
            0 => some(whole, one),
            more => format!("{whole} {short} {more} {rest}"),
        }
    };
    match seconds {
        ..60 => some(seconds, "second"),
        60..600 => parts(60, "minute", "min", 1, "s"),
        600..3600 => some(seconds / 60, "minute"),
        3600..86_400 => parts(3600, "hour", "h", 60, "min"),
        86_400..172_800 => parts(86_400, "day", "day", 3600, "h"),
        _ => parts(86_400, "day", "days", 3600, "h"),
    }
}

/// When one person did something for the first time, by the clock of this server.
pub(crate) struct Moments {
    sent: Sent,
    clicked: Option<DateTime<Utc>>,
    password: Option<DateTime<Utc>>,
    reported: Option<DateTime<Utc>>,
}

impl From<MomentRow> for Moments {
    fn from(row: MomentRow) -> Self {
        Self {
            sent: Sent::new(&row.times),
            clicked: row.clicked,
            password: row.password,
            reported: row.reported,
        }
    }
}

impl Moments {
    pub fn password(&self) -> Option<DateTime<Utc>> {
        self.password
    }

    /// Seconds after their own email. `None` when it is not known when that left.
    fn after(&self, at: DateTime<Utc>) -> Option<i64> {
        let after = self.sent.until(at);
        let after = after.or_else(|| self.sent.until(at + APART).map(|_| TimeDelta::zero()));
        after.map(|after| after.num_seconds())
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Before {
    pub clicked: usize,
    pub password: usize,
}

/// How many people had done it by then.
#[derive(Debug, Serialize)]
struct AfterEmail {
    seconds: Vec<i64>,
    clicked: Vec<usize>,
    password: Vec<usize>,
    reported: Vec<usize>,
}

/// The first point is at `from`, each other one `step` seconds later.
#[derive(Debug, Serialize)]
struct ByDays {
    from: DateTime<Utc>,
    step: i64,
    clicked: Vec<usize>,
    password: Vec<usize>,
    reported: Vec<usize>,
}

/// Times are in seconds.
#[derive(Debug, Serialize)]
pub(crate) struct Pace {
    /// These three count from the first email of the campaign.
    pub first_click: Option<i64>,
    pub first_password: Option<i64>,
    pub first_report: Option<i64>,
    pub before_first_report: Option<Before>,
    /// Within this time after their own email half of the clicks came.
    pub half_of_clicks: Option<i64>,
    after_email: Option<AfterEmail>,
    /// People who did something, but nobody knows how long after their email.
    without_time: usize,
    days: Option<ByDays>,
}

impl Pace {
    pub fn of(all: &[Moments], zone: Tz) -> Self {
        let times = |of: fn(&Moments) -> Option<DateTime<Utc>>| -> Vec<DateTime<Utc>> {
            let mut times: Vec<_> = all.iter().filter_map(of).collect();
            times.sort_unstable();
            times
        };
        let lines = [
            times(|m| m.clicked),
            times(|m| m.password),
            times(|m| m.reported),
        ];
        let [clicked, password, reported] = &lines;
        let start = all.iter().filter_map(|m| m.sent.first()).min();
        let first = |times: &[DateTime<Utc>]| {
            let after = *times.first()? - start?;
            Some(after.num_seconds().max(0))
        };
        let before = |times: &[DateTime<Utc>], at| times.partition_point(|t| *t < at);

        let after = |of: fn(&Moments) -> Option<DateTime<Utc>>| -> Vec<i64> {
            let after = all.iter().filter_map(|m| m.after(of(m)?));
            let mut after: Vec<i64> = after.collect();
            after.sort_unstable();
            after
        };
        let own = [
            after(|m| m.clicked),
            after(|m| m.password),
            after(|m| m.reported),
        ];
        let without_time = all.iter().filter(|m| {
            let mut did = [m.clicked, m.password, m.reported].into_iter().flatten();
            did.any(|at| m.after(at).is_none())
        });
        Self {
            first_click: first(clicked),
            first_password: first(password),
            first_report: first(reported),
            before_first_report: reported.first().map(|at| Before {
                clicked: before(clicked, *at),
                password: before(password, *at),
            }),
            half_of_clicks: own[0].get(own[0].len().saturating_sub(1) / 2).copied(),
            without_time: without_time.count(),
            days: days(&lines, start, zone),
            after_email: after_email(own),
        }
    }
}

/// How many of these, which are in their order, are not later than each point.
fn line<T: Ord>(all: &[T], points: &[T]) -> Vec<usize> {
    let until = |point| all.partition_point(|t| t <= point);
    points.iter().map(until).collect()
}

/// Points that lie close to each other in the first minutes and far apart later.
fn ladder(last: i64) -> Vec<i64> {
    let minutes = [2, 3, 4, 5, 6, 8, 10, 12, 14, 16, 18, 20, 25, 30, 35, 40, 50];
    let minutes = minutes.into_iter().map(|half| half * MINUTE / 2);
    let more = [30, 35, 40, 45, 50, 55].map(|m| m * MINUTE);
    let quarters = (4..16).map(|quarter| quarter * 15 * MINUTE);
    let hours = (4..24).map(|hours| hours * HOUR);
    let days = (2..14).map(|half| half * DAY / 2);
    let weeks = (7..).map(|days| if days <= 14 { days } else { 7 * (days - 12) });
    let all = minutes.chain(more).chain(quarters).chain(hours).chain(days);
    let mut points: Vec<i64> = Vec::new();
    for point in all.chain(weeks.map(|days| days * DAY)) {
        // A line needs an hour, or there is nothing to see.
        let is_last = point >= last.max(HOUR) || points.len() + 2 == POINTS_MAX as usize;
        points.push(point);
        if is_last {
            break;
        }
    }
    points.extend(points.last().is_some_and(|p| *p < last).then_some(last));
    points
}

fn after_email(own: [Vec<i64>; 3]) -> Option<AfterEmail> {
    let last = own.iter().filter_map(|line| line.last()).max()?;
    let seconds = ladder(*last);
    let [clicked, password, reported] = own.map(|all| line(&all, &seconds));
    Some(AfterEmail {
        clicked,
        password,
        reported,
        seconds,
    })
}

/// The start of a day where the client is.
fn midnight(at: DateTime<Utc>, zone: Tz) -> DateTime<Utc> {
    let day = at.with_timezone(&zone).date_naive();
    let start = |day: chrono::NaiveDate| {
        let start = zone.from_local_datetime(&day.and_time(NaiveTime::MIN));
        start.earliest().map(|start| start.with_timezone(&Utc))
    };
    // In some places the clock goes from midnight to one.
    let late = || Some(start(day.checked_sub_days(Days::new(1))?)? + TimeDelta::days(1));
    start(day).or_else(late).unwrap_or(at)
}

fn days(lines: &[Vec<DateTime<Utc>>; 3], start: Option<DateTime<Utc>>, zone: Tz) -> Option<ByDays> {
    let first = lines.iter().filter_map(|line| line.first()).min()?;
    let last = lines.iter().filter_map(|line| line.last()).max()?;
    let first = start.map_or(*first, |start| start.min(*first));
    let midnight = midnight(first, zone);
    let begin = |step: i64| {
        let into = (first - midnight).num_seconds().max(0) / step * step;
        midnight + TimeDelta::seconds(into)
    };
    let points = |step: i64| {
        let long = (*last - begin(step)).num_seconds() + 1;
        // Whatever happened within a second is behind its beginning.
        (long.max(1) + step - 1) / step + 1
    };
    let long = (1..).map(|days| days * DAY);
    let mut steps = [15 * MINUTE, HOUR, 3 * HOUR].into_iter().chain(long);
    let step = steps.find(|step| points(*step) <= POINTS_MAX)?;
    let from = begin(step);
    let points: Vec<_> = (0..points(step))
        .map(|n| from + TimeDelta::seconds(n * step))
        .collect();
    let [clicked, password, reported] = lines.each_ref().map(|all| line(all, &points));
    Some(ByDays {
        from,
        step,
        clicked,
        password,
        reported,
    })
}

pub async fn pace(ctx: &AppContext, c: &Campaign, g: &Engagement) -> Result<Value, ApiError> {
    let rows = db::moments(&ctx.db.pool, c.id).await?;
    let all: Vec<Moments> = rows.into_iter().map(Moments::from).collect();
    Ok(json!(Pace::of(&all, g.scope.time_zone)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "2026-11-03T08:00:00Z";

    fn at(seconds: i64) -> DateTime<Utc> {
        START.parse::<DateTime<Utc>>().unwrap() + TimeDelta::seconds(seconds)
    }

    /// Somebody whose email left at `sent`, and what they did then.
    fn person(
        sent: &[i64],
        clicked: Option<i64>,
        password: Option<i64>,
        reported: Option<i64>,
    ) -> Moments {
        let sent: Vec<_> = sent.iter().map(|s| at(*s)).collect();
        Moments {
            sent: Sent::new(&sent),
            clicked: clicked.map(at),
            password: password.map(at),
            reported: reported.map(at),
        }
    }

    fn pace(all: &[Moments]) -> Pace {
        Pace::of(all, chrono_tz::Europe::Warsaw)
    }

    /// The people at the end of a line.
    fn end(line: &[usize]) -> usize {
        *line.last().unwrap()
    }

    #[test]
    fn times_are_as_exact_as_they_matter() {
        let all = [
            (0, "0 seconds"),
            (1, "1 second"),
            (60, "1 minute"),
            (95, "1 min 35 s"),
            (640, "10 minutes"),
            (3600, "1 hour"),
            (11_400, "3 h 10 min"),
            (90_000, "1 day 1 h"),
            (187_200, "2 days 4 h"),
        ];
        for (seconds, text) in all {
            assert_eq!(span(seconds), text);
        }
    }

    #[test]
    fn the_first_ones_count_from_the_first_email_and_the_rest_from_their_own() {
        let all = [
            person(&[0], None, None, None),
            person(&[600], Some(660), None, None),
            person(&[3600], Some(3900), Some(3960), Some(7200)),
            person(&[3600], Some(5400), None, Some(9000)),
            person(&[3600], Some(90_000), Some(90_060), None),
        ];
        let p = pace(&all);
        assert_eq!(p.first_click, Some(660));
        assert_eq!(p.first_password, Some(3960));
        assert_eq!(p.first_report, Some(7200));
        let before = p.before_first_report.unwrap();
        assert_eq!((before.clicked, before.password), (3, 1));
        // 1, 5 and 30 minutes, and a day: two of four within 5 minutes.
        assert_eq!(p.half_of_clicks, Some(300));

        let after = p.after_email.unwrap();
        assert!(after.seconds.is_sorted() && after.seconds.len() <= 120);
        let within = |line: &[usize], seconds| {
            line[after.seconds.iter().position(|s| *s == seconds).unwrap()]
        };
        assert_eq!(within(&after.clicked, 60), 1);
        assert_eq!(within(&after.clicked, 300), 2);
        assert_eq!(within(&after.clicked, 3600), 3);
        assert_eq!(within(&after.reported, 3600), 1);
        assert_eq!(
            [
                end(&after.clicked),
                end(&after.password),
                end(&after.reported)
            ],
            [4, 2, 2]
        );
        assert_eq!(p.without_time, 0);
    }

    #[test]
    fn the_time_after_the_email_counts_from_the_last_one_before_the_click() {
        // Sent again two hours later.
        let p = pace(&[person(&[0, 7200], Some(7320), None, None)]);
        assert_eq!(p.half_of_clicks, Some(120));
        assert_eq!(p.first_click, Some(7320));
        // They used the first one, before it was sent again.
        let p = pace(&[person(&[0, 7200], Some(180), None, None)]);
        assert_eq!(p.half_of_clicks, Some(180));
    }

    #[test]
    fn nobody_is_faster_than_their_email() {
        // Two clocks differ a little.
        let p = pace(&[person(&[10], Some(5), None, None)]);
        assert_eq!((p.first_click, p.half_of_clicks), (Some(0), Some(0)));
        // It is not known when these emails left. The clicks are in the days only.
        let all = [
            person(&[0], None, None, None),
            person(&[], Some(500), Some(600), None),
            person(&[5000], Some(900), None, None),
        ];
        let p = pace(&all);
        assert_eq!(p.first_click, Some(500));
        assert_eq!((p.half_of_clicks, p.without_time), (None, 2));
        assert!(p.after_email.is_none());
        assert_eq!(end(&p.days.unwrap().clicked), 2);
        // Nor is it known when anything left.
        let p = pace(&[person(&[], Some(500), None, None)]);
        assert_eq!(p.first_click, None);
        assert_eq!(end(&p.days.unwrap().clicked), 1);
    }

    #[test]
    fn without_a_click_there_is_nothing_to_say() {
        for all in [vec![], vec![person(&[0], None, None, None)]] {
            let p = pace(&all);
            assert_eq!(
                serde_json::to_value(p).unwrap(),
                serde_json::json!({
                    "first_click": null, "half_of_clicks": null, "first_password": null,
                    "first_report": null, "before_first_report": null, "after_email": null,
                    "without_time": 0, "days": null,
                })
            );
        }
        // Somebody can report the email without a click.
        let p = pace(&[person(&[0], None, None, Some(90))]);
        assert_eq!((p.first_click, p.first_report), (None, Some(90)));
        let before = p.before_first_report.unwrap();
        assert_eq!((before.clicked, before.password), (0, 0));
        assert_eq!(end(&p.after_email.unwrap().reported), 1);
    }

    #[test]
    fn the_steps_of_the_days_fit_the_campaign() {
        let days = |last| {
            let p = pace(&[
                person(&[0], Some(700), None, None),
                person(&[0], Some(last), None, None),
            ]);
            let d = p.days.unwrap();
            assert!(d.clicked.len() <= 120, "{last}: {}", d.clicked.len());
            assert_eq!((d.clicked[0], end(&d.clicked)), (0, 2), "{last}");
            (d.from, d.step)
        };
        const DAY: i64 = 86_400;
        // Nine o'clock in Warsaw.
        assert_eq!(days(3600), (at(0), 900));
        assert_eq!(days(3 * DAY), (at(0), 3600));
        assert_eq!(days(10 * DAY), (at(0), 3 * 3600));
        // The days begin at midnight there, not here.
        assert_eq!(
            days(60 * DAY),
            ("2026-11-02T23:00:00Z".parse().unwrap(), DAY)
        );
        assert_eq!(days(300 * DAY).1, 3 * DAY);
    }
}
