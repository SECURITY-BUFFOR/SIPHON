//! A campaign some time after its emails, for tests of results and files.

use chrono::{DateTime, SubsecRound, TimeDelta, Utc};
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::results;
use siphon_db::sqlx;
use siphon_protocol::link::Token;
use uuid::Uuid;

use super::Client;
use super::ready::{World, text};
use super::scripted::eventually;
use super::visits::Did;

pub const EXAMPLE: &str = "example-text-1";
const SCANNER: &str = "Mozilla/5.0 (compatible; MailScanner/5.4; +https://scanner.example)";

/// A campaign that was sent an hour ago to Anna and five more people.
pub struct Sent {
    pub w: World,
    pub people: Vec<Uuid>,
    pub questions: Uuid,
    pub sign_in: Uuid,
    pub last: Uuid,
    pub at: DateTime<Utc>,
    pub viewer: Client,
}

impl Sent {
    pub async fn new() -> Self {
        let mut w = World::ready(0).await;
        let departments = ["Finance", " finance", "Sales", "Sales", ""];
        for (n, department) in (1..).zip(departments) {
            w.person(json!({
                "email": format!("p{n}@acme.com"), "first_name": format!("P{n}"),
                "last_name": "Nowak", "department": department,
            }))
            .await;
        }
        let mut w = w.start().await;
        eventually("the agent has the campaign", async || {
            w.number("SELECT count(*) FROM campaign_agents").await == 1
        })
        .await;
        w.step("pause").await;
        // The database rounds what is smaller.
        let at = Utc::now().trunc_subsecs(0) - TimeDelta::hours(1);
        w.sql(&format!(
            "UPDATE participations SET sending = 'sent', sent_from = 'it@acme-support.com', \
             claimed_at = '{0}', settled_at = '{0}'",
            at.to_rfc3339()
        ))
        .await;
        w.sql("UPDATE campaigns SET started_at = started_at - interval '2 hours'")
            .await;
        // Anna is the first.
        let people = w.everybody().await.into_values().collect();
        let pages = w.pages().await;
        let viewer = w.app.member(w.company, &["viewer"]).await;
        Self {
            people,
            questions: pages[0],
            sign_in: pages[1],
            last: pages[2],
            at,
            viewer,
            w,
        }
    }

    /// Something that a person did so many seconds after the email.
    pub fn did(&self, kind: &'static str, person: usize, stage: Uuid, after: i64) -> Did {
        Did {
            at: self.at + TimeDelta::seconds(after),
            ..Did::new(kind, self.people[person], stage)
        }
    }

    pub fn typed(&self, person: usize, stage: Uuid, after: i64, typed: &[(&str, &str)]) -> Did {
        Did {
            at: self.at + TimeDelta::seconds(after),
            ..Did::typed(self.people[person], stage, typed)
        }
    }

    pub async fn arrives(&self, all: &[Did]) {
        self.w.deliver(all).await;
        results::open_events(&self.w.app.ctx).await.unwrap();
    }

    /// Anna goes to the end, the others not so far, and p2 only has a program that looks.
    pub async fn everything(&self) -> Did {
        let password = self.typed(
            0,
            self.sign_in,
            700,
            &[("username", "akowalska"), ("password", EXAMPLE)],
        );
        let answers = [("days", "3 or 4 days"), ("device", "Both"), ("missing", "")];
        let scanner = |kind, after| Did {
            program: SCANNER.into(),
            ip: "203.0.113.9".into(),
            ..self.did(kind, 2, self.questions, after)
        };
        let events = [
            self.did("opened", 0, self.questions, 590),
            self.did("visited", 0, self.questions, 600),
            self.did("active", 0, self.questions, 602),
            self.typed(0, self.questions, 650, &answers),
            self.did("visited", 0, self.sign_in, 650),
            password.clone(),
            self.did("finished", 0, self.last, 700),
            self.did("visited", 0, self.last, 701),
            self.did("opened", 1, self.questions, 1200),
            scanner("opened", 2),
            scanner("visited", 3),
            scanner("visited", 4),
            self.did("visited", 3, self.questions, 1800),
            self.typed(5, self.questions, 1900, &answers),
            self.typed(
                5,
                self.sign_in,
                1950,
                &[("username", "nobody"), ("password", "")],
            ),
        ];
        self.w
            .sql(&format!(
                "UPDATE participations SET sending = 'refused', sent_from = NULL WHERE id = '{}'",
                self.people[4]
            ))
            .await;
        self.arrives(&events).await;
        password
    }

    /// So many more people whose email was sent.
    pub async fn crowd(&self, count: usize) -> Vec<Uuid> {
        let ctx = &self.w.app.ctx;
        let pool = &ctx.db.pool;
        let person = |n: usize| {
            let person = json!({"email": format!("n{n}@acme.com"), "first_name": format!("N{n}"),
                "last_name": "Nowak", "department": format!("Department {}", n % 40),
                "position": "", "extra": {}});
            let token = Token::random().to_string();
            ctx.cipher
                .enc_json(&json!({"token": token, "person": person}))
                .unwrap()
        };
        let people: Vec<Vec<u8>> = (0..count).map(person).collect();
        let ids: Vec<Uuid> = people.iter().map(|_| Uuid::new_v4()).collect();
        sqlx::query(
            "WITH p AS (INSERT INTO people (id, company_id, email_hash, data) \
                 SELECT id, $3, id::text::bytea, '\\x' FROM unnest($1::uuid[]) id) \
             INSERT INTO participations (id, campaign_id, person_id, data, sending, claimed_at, \
                 settled_at, sent_from) \
             SELECT id, $4, id, data, 'sent', $5, $5, 'it@acme-support.com' \
             FROM unnest($1::uuid[], $2::bytea[]) t (id, data)",
        )
        .bind(&ids)
        .bind(&people)
        .bind(self.w.company)
        .bind(self.w.campaign_id())
        .bind(self.at)
        .execute(pool)
        .await
        .unwrap();
        ids
    }

    pub async fn get(&mut self, path: &str) -> Value {
        let (status, v) = self.viewer.get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {v}");
        v
    }

    pub async fn numbers(&mut self) -> Value {
        let url = format!("{}/results", self.w.campaign);
        self.get(&url).await
    }

    /// The first names of those whom this finds.
    pub async fn found(&mut self, query: &str) -> Vec<String> {
        let url = format!("{}/people?{query}", self.w.campaign);
        let v = self.get(&url).await;
        let all = v["results"].as_array().unwrap().iter();
        all.map(|p| text(&p["first_name"])).collect()
    }

    pub async fn person(&mut self, person: usize) -> Value {
        let url = format!("/api/v1/participations/{}", self.people[person]);
        self.get(&url).await
    }

    pub fn reported(&self, person: usize) -> String {
        format!("/api/v1/participations/{}/reported", self.people[person])
    }

    /// Every password that is there turns out to be real.
    pub async fn all_real(&self) {
        self.w
            .sql(
                "INSERT INTO verdicts (id, participation_id, service_id, verdict, decided_at, \
                     decided_by_name) \
                 SELECT gen_random_uuid(), participation_id, service_id, 'real', now(), '\\x' \
                 FROM submissions JOIN submission_passwords ON submission_id = id",
            )
            .await;
    }
}
