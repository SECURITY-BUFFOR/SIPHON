//! The words of the findings. They are written like the templates that people make in AXIOM: with
//! `%name%` for everything that differs from one test to the next.

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;
use uuid::Uuid;

use super::counting::Given;
use super::language::Language;
use super::{markdown, polish};

/// What a finding is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    Clicked,
    Attachment,
    /// Passwords for one service. `None` when the page did not say for which.
    Service(Option<Uuid>),
    Codes,
    Reuse,
    Short,
    Data,
    Reporting,
}

impl About {
    /// Templates in AXIOM have the tag `siphon:` and this.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Clicked => "clicked",
            Self::Attachment => "attachment",
            Self::Service(_) => "service",
            Self::Codes => "codes",
            Self::Reuse => "reuse",
            Self::Short => "short",
            Self::Data => "data",
            Self::Reporting => "reporting",
        }
    }

    /// Reads what its `Display` wrote.
    pub fn parse(key: &str) -> Option<Self> {
        if let Some(service) = key.strip_prefix("service:") {
            return match service {
                "none" => Some(Self::Service(None)),
                id => Some(Self::Service(Some(id.parse().ok()?))),
            };
        }
        let all = [
            Self::Clicked,
            Self::Attachment,
            Self::Codes,
            Self::Reuse,
            Self::Short,
            Self::Data,
            Self::Reporting,
        ];
        all.into_iter().find(|a| a.tag() == key)
    }
}

impl fmt::Display for About {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Service(None) => f.write_str("service:none"),
            Self::Service(Some(id)) => write!(f, "service:{id}"),
            other => f.write_str(other.tag()),
        }
    }
}

// ---- what stands in for a name ----

/// Something that differs from one test to the next.
#[derive(Clone, Debug, Serialize)]
pub struct Filled {
    /// In a field of one line. `None` when it does not fit there.
    pub text: Option<String>,
    pub markdown: String,
}

impl Filled {
    /// Something that people named.
    pub fn name(name: &str) -> Self {
        Self {
            text: Some(markdown::plain(name)),
            markdown: markdown::name(name),
        }
    }

    pub fn names<'a>(names: impl Iterator<Item = &'a str> + Clone) -> Self {
        let plain: Vec<String> = names.clone().map(markdown::plain).collect();
        Self {
            text: Some(plain.join(", ")),
            markdown: markdown::list(names.map(markdown::name)),
        }
    }

    /// Words of our own, or a number.
    pub fn words(words: impl ToString) -> Self {
        let words = words.to_string();
        Self {
            text: Some(words.clone()),
            markdown: words,
        }
    }

    pub fn block(markdown: String) -> Self {
        Self {
            text: None,
            markdown,
        }
    }
}

pub type Values = BTreeMap<&'static str, Filled>;

/// Something that templates can say as `%name%`.
pub struct Placeholder {
    pub name: &'static str,
    /// Only findings with this tag have it.
    pub only: Option<&'static str>,
    pub means: &'static str,
}

const fn in_all(name: &'static str, means: &'static str) -> Placeholder {
    Placeholder {
        name,
        only: None,
        means,
    }
}

const fn only(tag: &'static str, name: &'static str, means: &'static str) -> Placeholder {
    Placeholder {
        name,
        only: Some(tag),
        means,
    }
}

pub const PLACEHOLDERS: [Placeholder; 22] = [
    in_all("company", "Name of the company"),
    in_all("engagement", "Name of the engagement"),
    in_all(
        "campaigns",
        "Names of the campaigns, each with its first day",
    ),
    in_all("people", "How many people the finding is about"),
    in_all("of", "Of how many people that is"),
    in_all("share", "The same in percent"),
    in_all("sent", "People who were sent an email"),
    in_all("clicked", "People who opened the link"),
    in_all(
        "gave",
        "People who gave a password. In a finding about a service, for that service",
    ),
    in_all(
        "real",
        "People whose password was real. In a finding about a service, for that service",
    ),
    in_all(
        "unsure",
        "People of whom reviewers could not find out whether their password was real",
    ),
    in_all("to_decide", "Passwords that no reviewer has decided on yet"),
    in_all("reported", "People who reported an email, if that is known"),
    in_all("table", "The numbers of the finding as a table"),
    in_all(
        "departments",
        "The numbers by department as a table. Small departments are put together",
    ),
    only(
        "attachment",
        "attachments",
        "Names of the files that came with the emails",
    ),
    only("service", "service", "Name of the service"),
    only(
        "reuse",
        "services",
        "Names of the services with the same password",
    ),
    only("data", "questions", "What the forms asked"),
    only(
        "reporting",
        "first_password",
        "Time from the first email to the first password",
    ),
    only(
        "reporting",
        "first_report",
        "Time from the first email to the first report",
    ),
    only(
        "reporting",
        "before_report",
        "People who gave a password before the first report",
    ),
];

/// Puts the values in. Each is put in once: what looks like a placeholder in a name stays.
pub fn fill(template: &str, values: &Values, as_markdown: bool) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let value = after
            .split_once('%')
            .and_then(|(name, more)| Some((values.get(name)?, more)));
        match value {
            Some((value, more)) => {
                match (as_markdown, &value.text) {
                    (false, Some(text)) => out.push_str(text),
                    _ => out.push_str(&value.markdown),
                }
                rest = more;
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

// ---- our own texts ----

pub struct Texts {
    pub title: &'static str,
    pub short_recommendation: &'static str,
    pub summary: &'static str,
    pub description: &'static str,
    pub impact: &'static str,
    pub recommendation: &'static str,
    pub references: &'static [&'static str],
}

pub(super) const PHISHING: &str = "https://attack.mitre.org/techniques/T1566/002/";
pub(super) const ATTACHMENTS: &str = "https://attack.mitre.org/techniques/T1566/001/";
pub(super) const HARMFUL_FILE: &str = "https://attack.mitre.org/techniques/T1204/002/";
pub(super) const PHISHING_FOR_INFORMATION: &str = "https://attack.mitre.org/techniques/T1598/003/";
pub(super) const VALID_ACCOUNTS: &str = "https://attack.mitre.org/techniques/T1078/";
pub(super) const INTERCEPTION: &str = "https://attack.mitre.org/techniques/T1111/";
pub(super) const BRUTE_FORCE: &str = "https://attack.mitre.org/techniques/T1110/";
pub(super) const STUFFING: &str = "https://attack.mitre.org/techniques/T1110/004/";
pub(super) const DEFENCE: &str = "https://www.ncsc.gov.uk/guidance/phishing";
pub(super) const RESISTANT_MFA: &str = "https://www.cisa.gov/sites/default/files/publications/fact-sheet-implementing-phishing-resistant-mfa-508c.pdf";
pub(super) const PASSWORDS: &str = "https://pages.nist.gov/800-63-4/sp800-63b.html";

/// The title when a page asked for a password, but does not say for which service.
const UNNAMED_SERVICE: &str = "Employees gave their password to a forged page";

const CLICKED: Texts = Texts {
    title: "Employees opened the link in a forged email",
    short_recommendation: "Show employees what forged emails look like, and give them an easy way to report one.",
    summary: "%people% of %of% people (%share%) opened the link in an email that only seemed to come from a trusted sender.",
    description: "As agreed with %company%, forged emails with a link were sent to %sent% people. The link was opened by %people% of them. Programs that check links automatically are not counted.\n\n%table%",
    impact: "Opening a link is often the first step of an attack. The page behind it can ask for passwords, offer a harmful file or use a weakness of the browser. It also tells the attacker who reads such emails and reacts to them.",
    recommendation: "- Show employees regularly what forged emails look like, with examples from this test. Do not single anybody out.\n- Refuse emails that use your own domains without permission (SPF, DKIM and DMARC), and mark emails that come from outside.\n- Check links at the moment when they are opened, and block domains that were registered only recently.\n- Give employees one easy way to report an email, such as a button in the mail program.",
    references: &[PHISHING, DEFENCE],
};

const ATTACHMENT: Texts = Texts {
    title: "Employees opened the attachment of a forged email",
    short_recommendation: "Check attachments before they are delivered, and show employees what the warnings of Office mean.",
    summary: "%people% of %of% people (%share%) opened a file from an email that only seemed to come from a trusted sender.",
    description: "As agreed with %company%, forged emails brought files. They were harmless, and only told that somebody had opened them:\n\n%attachments%\n\nA file was opened by %people% of %of% people. There can be more: Office shows files from emails in a protected view first, and as long as somebody stays in there, the file cannot tell anything. Programs that check attachments automatically are not counted.\n\n%table%",
    impact: "An attacker can hide a harmful program in such a file, or a form that asks for a password. Whoever opens it and clicks the warnings away lets the attacker into their computer, and often from there into the network.",
    recommendation: "- Hold back attachments that can run programs, and try out all others in a closed environment (sandbox) before they are delivered.\n- Keep macros in files from the internet blocked, and leave the protected view of Office switched on.\n- Show employees what the warnings of Office mean, and that no honest sender asks them to click these away.\n- Give employees one easy way to report an email, such as a button in the mail program.",
    references: &[ATTACHMENTS, HARMFUL_FILE, DEFENCE],
};

const SERVICE: Texts = Texts {
    title: "Employees gave their password for \"%service%\"",
    short_recommendation: "Change the passwords that were given, and protect the sign-in with passkeys or security keys.",
    summary: "%people% of %of% people (%share%) typed a password for %service% into a forged page.",
    description: "The link in the email led to a page that asked for the password for %service%. Passwords were typed there by %people% of %of% people. They were stored encrypted, and a reviewer checks whether each one is real.\n\n%table%",
    impact: "With a real password an attacker signs in to %service% as that employee, and can see and do everything that they can. The next attacks are easier from there: an email from the real account of a colleague is trusted, and the same password may open other systems. A second factor makes this harder, but many kinds of it can be asked for in the same way.",
    recommendation: "- Change the passwords that were given, for %service% and wherever else they are used, and end the open sessions of these accounts.\n- Protect %service% with a second factor that a forged page cannot pass on: passkeys or security keys (FIDO2).\n- Introduce a password manager. It does not fill in a password on the wrong website.\n- Tell employees whom to call when they typed their password in the wrong place, and thank them for calling.",
    references: &[PHISHING, VALID_ACCOUNTS, RESISTANT_MFA],
};

const CODES: Texts = Texts {
    title: "One-time codes were given to a forged page",
    short_recommendation: "Replace one-time codes with passkeys or security keys.",
    summary: "%people% of %of% people (%share%) typed a one-time code into a forged page.",
    description: "The link in the email led to a page that asked for a one-time code, like those from an app or a text message. Codes were typed there by %people% of %of% people. The codes themselves were not recorded.\n\n%table%",
    impact: "An attacker who gets a code together with the password can use both at once and sign in, although a second factor is required. Programs that do this automatically are easy to get.",
    recommendation: "- Replace codes with a second factor that works only on the real website: passkeys or security keys (FIDO2).\n- Until then, allow sign-ins only from devices that the company manages.\n- Tell employees that a code is as secret as a password, and belongs only on the page where they began to sign in.",
    references: &[INTERCEPTION, RESISTANT_MFA],
};

const REUSE: Texts = Texts {
    title: "The same password is used for several services",
    short_recommendation: "Connect services to one central sign-in, and introduce a password manager.",
    summary: "%people% of %of% people whose password was real use the same one for more than one service.",
    description: "Passwords that turned out to be real were compared automatically, separately for each person. The same one was given for these services:\n\n%services%\n\n%table%",
    impact: "Whoever learns such a password gets into every service that has the same one. A leak from a service that matters little can open an important one.",
    recommendation: "- Connect the services to one central sign-in (single sign-on) with a second factor, so that employees need fewer passwords.\n- Introduce a password manager, so that every password can be a different one.\n- Compare new passwords with lists of leaked ones, and refuse those that are in there.",
    references: &[STUFFING, PASSWORDS],
};

const SHORT: Texts = Texts {
    title: "Passwords are short",
    short_recommendation: "Require long passwords, and let employees use several words in a row.",
    summary: "%people% of %of% people whose password was real have one with fewer than 12 characters.",
    description: "The length of the passwords that turned out to be real was measured automatically. None of them is part of this report.\n\n%table%",
    impact: "Short passwords are easier to guess. When the stored passwords of a service are stolen, short ones are also the first that an attacker works out, even if they were stored as hashes.",
    recommendation: "- Require at least 15 characters where a password is the only protection, as NIST SP 800-63B does, and allow at least 64.\n- Let employees use several words in a row. Rules about special characters and regular changes lead to patterns that are easy to guess.\n- Refuse passwords that are in lists of leaked ones.\n- Add a second factor to every sign-in that can be reached from the internet.",
    references: &[PASSWORDS, BRUTE_FORCE],
};

const DATA: Texts = Texts {
    title: "Employees gave internal information in a form",
    short_recommendation: "Agree what employees may tell strangers, and how they check who is asking.",
    summary: "%people% of %of% people (%share%) filled in a form on a forged page.",
    description: "The link in the email led to a page with questions. Answers were sent by %people% of %of% people. This is what the page asked for:\n\n%questions%\n\n%table%",
    impact: "Such answers help an attacker prepare the next step. They show how people work, which systems are in use and who is responsible for what. An email or a phone call that mentions such details is trusted much more easily.",
    recommendation: "- Agree which information employees may give to people whom they do not know, and tell them about it.\n- Announce real surveys in a place that an attacker cannot use, such as the intranet, and always use the same tool for them.\n- Show employees how to check who is asking, for example by calling a number that they already know.",
    references: &[PHISHING_FOR_INFORMATION, DEFENCE],
};

const REPORTING: Texts = Texts {
    title: "Forged emails are reported late or not at all",
    short_recommendation: "Make it easy to report an email, and thank everybody who does.",
    summary: "In the end it was reported by %people% of %of% people.",
    description: "The sooner somebody reports a forged email, the sooner the others can be warned. All times count from the first email of a campaign.\n\n%table%",
    impact: "Until the first report nobody can warn the others, block the page or lock an account. During this time an attacker can use the passwords undisturbed.",
    recommendation: "- Give employees one easy way to report an email, such as a button in the mail program.\n- Thank everybody who reports, also those who opened the link or typed something first. Whoever is afraid of blame says nothing.\n- Decide who looks at reports and what they do then: warn the others, block the page, change passwords.\n- Practise it, and measure how long the first report takes.",
    references: &[DEFENCE],
};

/// Our own text about something.
pub fn of(about: About, language: Language) -> Texts {
    if language == Language::Polish {
        return polish::of(about);
    }
    match about {
        About::Clicked => CLICKED,
        About::Attachment => ATTACHMENT,
        About::Service(Some(_)) => SERVICE,
        About::Service(None) => Texts {
            title: UNNAMED_SERVICE,
            ..SERVICE
        },
        About::Codes => CODES,
        About::Reuse => REUSE,
        About::Short => SHORT,
        About::Data => DATA,
        About::Reporting => REPORTING,
    }
}

/// "12%". What is there is never "0%", and what is missing never "100%".
pub fn percent(part: usize, whole: usize) -> String {
    if whole == 0 {
        return "0%".into();
    }
    match (part * 200 + whole) / (whole * 2) {
        0 if part > 0 => "<1%".into(),
        100.. if part < whole => ">99%".into(),
        share => format!("{share}%"),
    }
}

/// "no password real", "1 password real", "24 passwords real".
pub fn some(count: usize, one: &str) -> String {
    match count {
        0 => format!("no {one}"),
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

/// What reviewers found out about passwords, in whole sentences.
pub fn verdict(given: Given, language: Language) -> String {
    let (real, unsure) = match language {
        Language::English => (real(given), unsure(given.unsure)),
        Language::Polish => (polish::real(given), polish::unsure(given.unsure)),
    };
    let all = [real, unsure, undecided(given.to_decide, language)];
    let all: Vec<String> = all.into_iter().filter(|s| !s.is_empty()).collect();
    all.join(" ")
}

fn real(given: Given) -> String {
    match given.real {
        0 if given.unsure + given.to_decide == 0 => "None of these passwords was real.".into(),
        0 => String::new(),
        1 => "The password of 1 person was real.".into(),
        n => format!("The passwords of {n} people were real."),
    }
}

fn unsure(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "Whether the password of 1 person was real could not be found out.".into(),
        n => format!("Whether the passwords of {n} people were real could not be found out."),
    }
}

/// In how many campaigns the first report came too late.
pub fn too_late(late: usize, campaigns: usize, language: Language) -> String {
    if language == Language::Polish {
        return polish::too_late(late, campaigns);
    }
    let what = "passwords were given before anybody reported the email.";
    match (late, campaigns) {
        (_, 1) => format!("The first {what}"),
        (late, all) if late == all => format!("In all {all} campaigns {what}"),
        (late, all) => format!("In {late} of {all} campaigns {what}"),
    }
}

/// That numbers are not the last ones. Empty when they are.
pub fn undecided(count: usize, language: Language) -> String {
    if language == Language::Polish {
        return polish::undecided(count);
    }
    match count {
        0 => String::new(),
        1 => "1 password still waits for a decision, so the numbers can change.".into(),
        n => format!("{n} passwords still wait for a decision, so the numbers can change."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [About; 9] = [
        About::Clicked,
        About::Attachment,
        About::Service(Some(Uuid::nil())),
        About::Service(None),
        About::Codes,
        About::Reuse,
        About::Short,
        About::Data,
        About::Reporting,
    ];

    #[test]
    fn keys_are_read_again() {
        for about in ALL {
            assert_eq!(About::parse(&about.to_string()), Some(about));
        }
        for wrong in [
            "",
            "service",
            "service:",
            "service:x",
            "Clicked",
            "clicked ",
        ] {
            assert_eq!(About::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn our_texts_use_only_what_there_is() {
        let languages = [Language::English, Language::Polish];
        for (about, language) in ALL.iter().flat_map(|a| languages.map(|l| (*a, l))) {
            let known = PLACEHOLDERS
                .iter()
                .filter(|p| p.only.is_none_or(|tag| tag == about.tag()));
            let values: Values = known.map(|p| (p.name, Filled::words("x"))).collect();
            let t = of(about, language);
            for text in [
                t.title,
                t.short_recommendation,
                t.summary,
                t.description,
                t.impact,
                t.recommendation,
            ] {
                let filled = fill(text, &values, true);
                assert!(!filled.contains('%'), "{filled}");
                assert!(!filled.to_lowercase().contains("todo"), "{filled}");
            }
            assert!(!t.references.is_empty());
        }
    }

    #[test]
    fn a_verdict_says_no_more_than_somebody_decided() {
        let verdict = |real, unsure, to_decide| {
            let given = Given {
                gave: 30,
                real,
                unsure,
                to_decide,
            };
            let polish = super::verdict(given, Language::Polish);
            let sentences = |text: &str| text.split(". ").count();
            assert!(!polish.is_empty() && sentences(&polish) >= 1, "{polish}");
            super::verdict(given, Language::English)
        };
        assert_eq!(verdict(0, 0, 0), "None of these passwords was real.");
        assert!(verdict(0, 0, 1).starts_with("1 password still waits"));
        assert_eq!(verdict(1, 0, 0), "The password of 1 person was real.");
        assert_eq!(
            verdict(0, 5, 0),
            "Whether the passwords of 5 people were real could not be found out."
        );
        assert_eq!(
            verdict(24, 1, 2),
            "The passwords of 24 people were real. Whether the password of 1 person was real \
             could not be found out. 2 passwords still wait for a decision, so the numbers can \
             change."
        );
    }

    #[test]
    fn values_are_put_in_once() {
        let mut values = Values::new();
        values.insert("service", Filled::name("%real%|"));
        values.insert("real", Filled::words(3));
        values.insert("table", Filled::block("| x |".into()));
        let text = "100% of %real% for %service%, %unknown% 5 %";
        assert_eq!(
            fill(text, &values, true),
            r"100% of 3 for %real%\|, %unknown% 5 %"
        );
        assert_eq!(
            fill(text, &values, false),
            "100% of 3 for %real%|, %unknown% 5 %"
        );
    }

    #[test]
    fn shares_never_hide_anybody() {
        for (part, whole, expected) in [
            (0, 0, "0%"),
            (0, 9, "0%"),
            (1, 1000, "<1%"),
            (1, 200, "1%"),
            (6, 36, "17%"),
            (999, 1000, ">99%"),
            (9, 9, "100%"),
        ] {
            assert_eq!(percent(part, whole), expected, "{part} of {whole}");
        }
    }
}
