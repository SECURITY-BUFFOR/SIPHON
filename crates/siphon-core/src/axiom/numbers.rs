//! The numbers of campaigns for the fields of a report in AXIOM. A design that has such a field can
//! show them as it likes. As in the findings, there is nothing in them about a single person.

use chrono::NaiveDate;
use serde::Serialize;

/// All of them. A design has those that it needs.
#[derive(Default, Serialize)]
pub struct Numbers {
    pub siphon_people: People,
    pub siphon_campaigns: Vec<Campaign>,
    pub siphon_services: Vec<Service>,
    pub siphon_departments: Vec<Department>,
}

/// People in all of the campaigns together, each of them once.
#[derive(Default, Serialize)]
pub struct People {
    pub sent: usize,
    pub clicked: usize,
    pub answered: usize,
    pub codes: usize,
    pub gave: usize,
    pub real: usize,
    pub unsure: usize,
    pub to_decide: usize,
    pub reported: Option<usize>,
}

#[derive(Serialize)]
pub struct Campaign {
    pub name: String,
    pub started: Option<NaiveDate>,
    pub ended: Option<NaiveDate>,
    pub sent: usize,
    pub clicked: usize,
    pub answered: usize,
    pub codes: usize,
    pub gave: usize,
    pub real: usize,
    pub reported: Option<usize>,
    pub first_password: Option<String>,
    pub first_report: Option<String>,
    pub before_report: Option<usize>,
}

#[derive(Serialize)]
pub struct Service {
    pub name: String,
    pub gave: usize,
    pub real: usize,
}

#[derive(Serialize)]
pub struct Department {
    pub name: String,
    pub sent: usize,
    pub clicked: usize,
    pub gave: usize,
}

/// A field that a design can have.
pub struct Field {
    pub id: &'static str,
    /// The fields in it.
    pub parts: &'static [Part],
}

pub struct Part {
    pub id: &'static str,
    /// The type that it has in AXIOM.
    pub kind: &'static str,
    pub means: &'static str,
}

const fn number(id: &'static str, means: &'static str) -> Part {
    Part {
        id,
        kind: "number",
        means,
    }
}

const fn text(id: &'static str, means: &'static str) -> Part {
    Part {
        id,
        kind: "string",
        means,
    }
}

const fn date(id: &'static str, means: &'static str) -> Part {
    Part {
        id,
        kind: "date",
        means,
    }
}

const SENT: Part = number("sent", "People who were sent an email");
const CLICKED: Part = number("clicked", "People who opened the link");
const ANSWERED: Part = number("answered", "People who sent a form without a password");
const CODES: Part = number("codes", "People who gave a one-time code");
const GAVE: Part = number("gave", "People who gave a password");
const REAL: Part = number("real", "People whose password was real");
const REPORTED: Part = number(
    "reported",
    "People who reported an email. Empty if nobody knows",
);

pub const FIELDS: [Field; 4] = [
    Field {
        id: "siphon_people",
        parts: &[
            SENT,
            CLICKED,
            ANSWERED,
            CODES,
            GAVE,
            REAL,
            number(
                "unsure",
                "People of whom reviewers could not find out whether their password was real",
            ),
            number("to_decide", "Passwords that no reviewer has decided on yet"),
            REPORTED,
        ],
    },
    Field {
        id: "siphon_campaigns",
        parts: &[
            text("name", "Name of the campaign"),
            date("started", "Its first day"),
            date("ended", "Its last day. Empty while it is running"),
            SENT,
            CLICKED,
            ANSWERED,
            CODES,
            GAVE,
            REAL,
            REPORTED,
            text(
                "first_password",
                "Time from the first email to the first password",
            ),
            text(
                "first_report",
                "Time from the first email to the first report",
            ),
            number(
                "before_report",
                "People who gave a password before the first report",
            ),
        ],
    },
    Field {
        id: "siphon_services",
        parts: &[text("name", "Name of the service"), GAVE, REAL],
    },
    Field {
        id: "siphon_departments",
        parts: &[text("name", "Name of the department"), SENT, CLICKED, GAVE],
    },
];
