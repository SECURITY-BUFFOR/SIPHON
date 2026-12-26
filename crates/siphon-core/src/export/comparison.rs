//! The tables of a file that compares campaigns, and after them those of each campaign, put
//! together. There each row begins with the campaign that it is about.

use std::collections::HashMap;

use chrono::Utc;

use super::excel::ROWS_MAX;
use super::tables::{self, CELLS_MAX, Room, WHO, table};
use super::{Cell, Kind, Table, Wishes};
use crate::access::CompanyAccess;
use crate::results::compare::{Again, Compared, Comparison, Numbers, Row};
use crate::results::departments;
use crate::results::pace::span;
use crate::results::progress::Passwords;
use crate::scenarios::aside;
use crate::{ApiError, AppContext};

const NOTE: &str = "Campaigns with different emails are not equally hard to see through. A lower \
     number alone does not prove that people learned something.";
const NUMBERS: [&str; 9] = [
    "Sent",
    "Clicked",
    "Gave a password",
    "Real",
    "Reported",
    "Share that clicked",
    "Share that gave a password",
    "Share whose password was real",
    "Share that reported",
];

fn cells(n: &Numbers) -> [Cell; 9] {
    let share = |part| Cell::share(part, n.sent);
    [
        Cell::count(n.sent),
        Cell::count(n.clicked),
        Cell::count(n.password),
        Cell::count(n.real),
        Cell::count(n.reported),
        share(n.clicked),
        share(n.password),
        share(n.real),
        share(n.reported),
    ]
}

fn summary(
    access: &CompanyAccess,
    by: &str,
    w: &Wishes,
    passwords: Passwords,
    left_out: &[(&str, usize)],
) -> Table {
    let company = &access.company;
    let names = if w.names { "Included" } else { "Left out" };
    let mut rows = vec![
        ("Company", Cell::text(company.name())),
        (
            "Saved",
            Cell::Time(Utc::now().with_timezone(&company.time_zone)),
        ),
        ("Saved by", Cell::text(by)),
        ("Names", Cell::text(names)),
        ("Passwords", Cell::text(w.about_passwords(passwords))),
        ("Please note", Cell::text(NOTE)),
    ];
    let left_out = left_out.iter();
    rows.extend(left_out.map(|(name, count)| (*name, Cell::count(*count))));
    let rows = rows
        .into_iter()
        .map(|(name, value)| vec![Cell::text(name), value]);
    table(Kind::Summary, &["About", "Value"], rows.collect())
}

fn campaigns(found: &Comparison) -> Table {
    let row = |x: &Compared| {
        let started =
            x.c.started_at
                .map(|at| at.with_timezone(&x.e.scope.time_zone));
        let mut row = vec![
            Cell::text(&x.c.settings.name),
            Cell::text(&x.e.name),
            started.map_or(Cell::Empty, Cell::Time),
        ];
        row.extend(cells(&x.numbers));
        row.push(
            x.first_report
                .map_or(Cell::text("Nobody did"), |s| Cell::text(span(s))),
        );
        row.push(Cell::count(x.to_decide));
        row
    };
    let mut columns = vec!["Campaign", "Engagement", "Started"];
    columns.extend(NUMBERS);
    columns.extend(["First report after", "People left to decide"]);
    table(
        Kind::Campaigns,
        &columns,
        found.campaigns.iter().map(row).collect(),
    )
}

/// Puts those together that are too small in one of the campaigns.
fn together(rows: Vec<Row>) -> Vec<Row> {
    let sizes = |r: &Row| -> Vec<usize> {
        let sent = r.campaigns.iter().map(|n| n.map_or(0, |n| n.sent));
        sent.collect()
    };
    let sizes: Vec<Vec<usize>> = rows.iter().map(sizes).collect();
    let small = departments::too_small(&sizes);
    if small.is_empty() {
        return rows;
    }
    let mut others = Row {
        name: Some(departments::put_together(small.len(), rows.len())),
        campaigns: vec![None; sizes[0].len()],
    };
    let mut kept = Vec::new();
    for (n, row) in rows.into_iter().enumerate() {
        if !small.contains(&n) {
            kept.push(row);
            continue;
        }
        for (sum, more) in others.campaigns.iter_mut().zip(row.campaigns) {
            if let Some(more) = more {
                sum.get_or_insert_default().add(more);
            }
        }
    }
    kept.push(others);
    kept
}

/// A line for each department in each campaign that had it.
fn by_department(found: &mut Comparison, names: bool) -> Table {
    let mut rows = std::mem::take(&mut found.departments);
    if !names {
        rows = together(rows);
    }
    let mut lines = Vec::new();
    for row in rows {
        let name = row.name.as_deref().unwrap_or("No department");
        for (numbers, x) in row.campaigns.iter().zip(&found.campaigns) {
            if let Some(numbers) = numbers {
                let mut line = vec![Cell::text(name), Cell::text(&x.label)];
                line.extend(cells(numbers));
                lines.push(line);
            }
        }
    }
    let mut columns = vec!["Department", "Campaign"];
    columns.extend(NUMBERS);
    table(Kind::Departments, &columns, lines)
}

fn again(found: &Comparison) -> Table {
    let row = |a: &Again| {
        let p = &a.person;
        let gave = a
            .gave
            .iter()
            .map(|(place, _)| &*found.campaigns[*place].label);
        let mut row = [&p.last_name, &p.first_name, &p.email, &p.department]
            .map(Cell::text)
            .to_vec();
        row.extend([
            Cell::count(a.gave.len()),
            Cell::count(a.of),
            Cell::text(gave.collect::<Vec<_>>().join(", ")),
        ]);
        row
    };
    let mut columns = WHO.to_vec();
    columns.extend(["Gave a password in", "Got an email in", "Which"]);
    table(Kind::Again, &columns, found.again.iter().map(row).collect())
}

/// Puts the rows of another campaign below those of the ones before. Each cell goes into the
/// column with its name. A column that only this campaign has comes before the one that follows it
/// here. No more than `cells` are kept; returns how many rows had no room.
fn append(all: &mut Table, more: Table, cells: usize) -> usize {
    let is_new = |name: &&String| !all.columns.contains(name);
    let width = all.columns.len() + more.columns.iter().filter(is_new).count();
    let room = (cells / width.max(1)).min(ROWS_MAX);
    let left_out = (all.rows.len() + more.rows.len()).saturating_sub(room);
    // Before they get wider.
    all.rows.truncate(room);
    let mut before = all.columns.len();
    for name in more.columns.iter().rev() {
        match all.columns.iter().position(|c| c == name) {
            Some(place) => before = place,
            None => {
                all.columns.insert(before, name.clone());
                for row in &mut all.rows {
                    row.insert(before, Cell::Empty);
                }
            }
        }
    }
    let places: HashMap<&str, usize> = all.columns.iter().map(|c| &**c).zip(0..).collect();
    let places: Vec<usize> = more.columns.iter().map(|c| places[&**c]).collect();
    let rows = more.rows.into_iter().take(room - all.rows.len());
    all.rows.extend(rows.map(|row| {
        let mut wide = vec![Cell::Empty; width];
        for (place, cell) in places.iter().zip(row) {
            wide[*place] = cell;
        }
        wide
    }));
    left_out
}

/// Says in each row which campaign it is about.
fn marked(mut t: Table, campaign: &str, engagement: &str) -> Table {
    let names = ["Campaign", "Engagement"].map(String::from);
    t.columns.splice(0..0, names);
    for row in &mut t.rows {
        row.splice(0..0, [Cell::text(campaign), Cell::text(engagement)]);
    }
    t
}

/// The tables that somebody wants, in their order.
pub(super) async fn of(
    ctx: &AppContext,
    mut found: Comparison,
    access: &CompanyAccess,
    by: &str,
    w: &Wishes,
) -> Result<Vec<Table>, ApiError> {
    const OWN: [Kind; 4] = [
        Kind::Summary,
        Kind::Campaigns,
        Kind::Departments,
        Kind::Again,
    ];
    let mut room = Room::new();
    let mut passwords = Passwords::default();
    let mut all: Vec<Table> = Vec::new();
    let mut others = Kind::OF_COMPARISON
        .into_iter()
        .filter(|kind| !OWN.contains(kind));
    if others.any(|kind| w.wants(kind)) {
        for x in &found.campaigns {
            let (known, tables) = tables::details(ctx, access, &x.c, &x.e, w, &mut room).await?;
            passwords = passwords.and(known.all.pages.passwords());
            let (label, engagement) = (x.label.clone(), x.e.name.clone());
            (all, room) = aside(move || {
                for table in tables {
                    let kind = table.kind;
                    let table = marked(table, &label, &engagement);
                    match all.iter_mut().find(|t| t.kind == kind) {
                        Some(known) => {
                            // Only forms can have hundreds of columns.
                            let cells = match kind {
                                Kind::Forms => CELLS_MAX,
                                _ => usize::MAX,
                            };
                            room.leave_out(kind, append(known, table, cells));
                        }
                        None => all.push(table),
                    }
                }
                (all, room)
            })
            .await?;
        }
    }
    for kind in OWN.into_iter().filter(|kind| w.wants(*kind)) {
        all.push(match kind {
            Kind::Campaigns => campaigns(&found),
            Kind::Departments => by_department(&mut found, w.names),
            Kind::Again => again(&found),
            _ => summary(access, by, w, passwords, &room.left_out),
        });
    }
    all.sort_by_key(|t| t.kind);
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forms(columns: &[&str], row: &[&str]) -> Table {
        let row = row.iter().map(|cell| Cell::text(*cell)).collect();
        table(Kind::Forms, columns, vec![row])
    }

    #[test]
    fn campaigns_with_other_questions_share_a_table() {
        let mut all = forms(&["Time", "Days", "IP"], &["1", "3", "::1"]);
        append(
            &mut all,
            forms(&["Time", "Phone", "Laptop", "IP"], &["2", "a", "b", "::2"]),
            100,
        );
        append(
            &mut all,
            forms(&["Time", "Days", "IP"], &["3", "5", "::3"]),
            100,
        );
        assert_eq!(all.columns, ["Time", "Days", "Phone", "Laptop", "IP"]);
        let expected = [
            ["1", "3", "", "", "::1"],
            ["2", "", "a", "b", "::2"],
            ["3", "5", "", "", "::3"],
        ];
        assert_eq!(all.rows, expected.map(|row| row.map(Cell::text).to_vec()));
    }

    #[test]
    fn a_table_that_gets_wider_never_gets_too_large() {
        let mut all = forms(&["Time"], &["1"]);
        all.rows = vec![vec![Cell::text("1")]; 5];
        let more = forms(&["Time", "A", "B", "C"], &["2", "a", "b", "c"]);
        assert_eq!(append(&mut all, more.clone(), 12), 3);
        assert_eq!(all.rows.len(), 3);
        assert!(all.rows.iter().all(|row| row.len() == 4));
        assert_eq!(append(&mut all, more, 100), 0);
        assert_eq!(all.rows.len(), 4);
    }
}
