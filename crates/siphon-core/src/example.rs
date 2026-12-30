//! A scenario to begin with: an email, a questionnaire, a page to sign in, and an explanation. It looks
//! like the company and like no product.

use serde_json::json;
use siphon_db::emails::EmailContent;
use siphon_db::scenarios::{About, StageContent, Whole};
use siphon_protocol::rules::{self, Rule, Test, Then};
use uuid::Uuid;

use crate::pages;

const PAGES: [(&str, &str, &str); 3] = [
    (
        "Questionnaire",
        "questionnaire",
        include_str!("example/questionnaire.html"),
    ),
    ("Sign in", "sign-in", include_str!("example/sign-in.html")),
    (
        "Explanation",
        "explanation",
        include_str!("example/awareness.html"),
    ),
];

pub fn whole() -> Whole {
    let stages = stages().into_iter();
    Whole {
        about: About {
            name: "Staff survey with sign-in".into(),
            description: "A short survey about working from home, then a page to sign in, and at \
                          the end an explanation of what this was."
                .into(),
            language: "en".into(),
            tags: ["Awareness", "Phishing", "Survey"].map(String::from).into(),
            ..About::default()
        },
        email: Some((email(), Vec::new())),
        stages: stages.map(|s| (Uuid::new_v4(), s, Vec::new())).collect(),
    }
}

fn email() -> EmailContent {
    EmailContent {
        subject: "How do you work best?".into(),
        html: include_str!("example/email.html").into(),
        ..EmailContent::default()
    }
}

fn stages() -> Vec<StageContent> {
    let pages = PAGES.iter().map(|(name, slug, html)| {
        let fields = pages::suggested(html);
        let password = fields.iter().find(|f| f.name == "password");
        let rules = password.map(|field| Rule {
            about: rules::About::Field {
                field: field.name.clone(),
            },
            test: Test::Empty,
            then: Then::AskAgain {
                message: "Enter your password.".into(),
            },
        });
        StageContent {
            name: (*name).into(),
            slug: (*slug).into(),
            html: (*html).into(),
            rules: json!(rules.into_iter().collect::<Vec<_>>()),
            fields: json!(fields),
            service_kind: password.map(|_| "vpn".into()),
            ..StageContent::default()
        }
    });
    pages.collect()
}
