//! The numbers of campaigns, and how their scenarios go, for the fields of a report in AXIOM. A
//! design that has such a field can show them as it likes. As in the findings, there is nothing in
//! them about a single person.

use chrono::NaiveDate;
use serde::Serialize;

/// All of them. A design has those that it needs.
#[derive(Default, Serialize)]
pub struct Numbers {
    pub siphon_people: People,
    pub siphon_campaigns: Vec<Campaign>,
    pub siphon_services: Vec<Service>,
    pub siphon_departments: Vec<Department>,
    pub siphon_scenarios: Vec<Scenario>,
}

/// People in all of the campaigns together, each of them once.
#[derive(Default, Serialize)]
pub struct People {
    pub sent: usize,
    pub clicked: usize,
    pub scanned: Option<usize>,
    pub attachment: Option<usize>,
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
    pub scanned: Option<usize>,
    pub attachment: Option<usize>,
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

/// What people got to see, and which way their answers led them.
#[derive(Clone, PartialEq, Serialize)]
pub struct Scenario {
    pub name: String,
    pub sender: String,
    pub subject: String,
    pub attachments: String,
    pub address: String,
    pub pages: Vec<Page>,
    pub end: String,
}

#[derive(Clone, PartialEq, Serialize)]
pub struct Page {
    pub name: String,
    pub asks: String,
    pub fields: Vec<Asked>,
    pub ways: Vec<Way>,
    /// Without a rule that fits, the next page follows, and after the last one the end.
    pub goes_on: bool,
}

#[derive(Clone, PartialEq, Serialize)]
pub struct Asked {
    pub label: String,
    pub kept: String,
}

#[derive(Clone, PartialEq, Serialize)]
pub struct Way {
    pub rule: String,
    /// The number of a page. 0 is the same page again, and one more than there are is the end.
    pub to: usize,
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
    /// The fields in it, when it is a list.
    pub parts: &'static [Part],
    /// SIPHON has nothing for it: people fill it in themselves, and an import leaves it alone.
    pub is_own: bool,
}

const fn part(id: &'static str, kind: &'static str, means: &'static str) -> Part {
    Part {
        id,
        kind,
        means,
        parts: &[],
        is_own: false,
    }
}

const fn number(id: &'static str, means: &'static str) -> Part {
    part(id, "number", means)
}

const fn text(id: &'static str, means: &'static str) -> Part {
    part(id, "string", means)
}

const fn date(id: &'static str, means: &'static str) -> Part {
    part(id, "date", means)
}

const fn list(id: &'static str, parts: &'static [Part], means: &'static str) -> Part {
    Part {
        parts,
        ..part(id, "list", means)
    }
}

/// A place for something that people put in themselves.
const fn place(id: &'static str, means: &'static str) -> Part {
    Part {
        is_own: true,
        ..part(id, "markdown", means)
    }
}

const SENT: Part = number("sent", "People who were sent an email");
const CLICKED: Part = number("clicked", "People who opened the link");
const SCANNED: Part = number(
    "scanned",
    "People who scanned a QR code. Empty if there was none",
);
const ATTACHMENT: Part = number(
    "attachment",
    "People who opened an attachment. Empty if there was none",
);
const ANSWERED: Part = number("answered", "People who sent a form without a password");
const CODES: Part = number("codes", "People who gave a one-time code");
const GAVE: Part = number("gave", "People who gave a password");
const REAL: Part = number("real", "People whose password was real");
const REPORTED: Part = number(
    "reported",
    "People who reported an email. Empty if nobody knows",
);

pub const FIELDS: [Field; 5] = [
    Field {
        id: "siphon_people",
        parts: &[
            SENT,
            CLICKED,
            SCANNED,
            ATTACHMENT,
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
            SCANNED,
            ATTACHMENT,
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
    Field {
        id: "siphon_scenarios",
        parts: &[
            text("name", "Names of the campaigns that went like this"),
            text("sender", "Name and address from which the email came"),
            text(
                "subject",
                "Subject of the email. What was different for each person stands in brackets",
            ),
            text("attachments", "Names of the files that came with the email"),
            text("address", "Web address of the pages"),
            place(
                "email_screenshot",
                "Place for a picture of the email. An import leaves it as it is",
            ),
            list(
                "pages",
                &[
                    text("name", "Name of the page"),
                    text("asks", "What it asks for, in a few words"),
                    list(
                        "fields",
                        &[
                            text("label", "Name of the field"),
                            text("kept", "What SIPHON stored of it"),
                        ],
                        "Its fields",
                    ),
                    list(
                        "ways",
                        &[
                            text("rule", "When the rule fits"),
                            number(
                                "to",
                                "Number of the page that follows then. 0: the same page asks again. One more than there are pages: the end",
                            ),
                        ],
                        "Its rules, in their order",
                    ),
                    part(
                        "goes_on",
                        "boolean",
                        "Whether the next page, or the end, follows when no rule fits",
                    ),
                    place(
                        "screenshot",
                        "Place for a picture of the page. An import leaves it as it is",
                    ),
                ],
                "The pages that people could get to, in their order",
            ),
            text("end", "Where people were at the end"),
        ],
    },
];
