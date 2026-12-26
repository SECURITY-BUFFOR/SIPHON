//! Reviewers find out which passwords were real: who may open them, what is logged, and what
//! happens when a review is closed.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_core::identities;
use siphon_core::users::UserService;
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::ready::{World, text};
use common::scripted::eventually;
use common::visits::{Did, Started};
use common::{Client, Member, code};

const EXAMPLE: &str = "example-text-1";
const OTHER: &str = "Another example 22!";

/// A started campaign with a reviewer.
struct Review {
    s: Started,
    reviewer: Member,
}

impl Review {
    async fn new() -> Self {
        Self::of(Started::new().await).await
    }

    async fn of(s: Started) -> Self {
        let company = s.w.company;
        let reviewer = s.w.app.member_with_mfa(company, &["reviewer"]).await;
        Self { s, reviewer }
    }

    async fn arrives(&self, all: &[Did]) {
        self.s.w.deliver(all).await;
        self.s.open().await;
    }

    fn url(&self) -> String {
        format!("{}/review", self.s.w.campaign)
    }

    async fn look(&mut self) -> Value {
        let url = self.url();
        let (status, v) = self.reviewer.client.get(&url).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    /// What the review says about a person.
    async fn about(&mut self, person: Uuid) -> Value {
        let v = self.look().await;
        let mut all = v["entries"].as_array().unwrap().iter();
        let entry = all.find(|e| e["participation"] == json!(person));
        entry.unwrap_or_else(|| panic!("nobody: {v}")).clone()
    }

    async fn show(&mut self, submission: Uuid) -> (StatusCode, Value) {
        let url = format!("/api/v1/submissions/{submission}/password");
        let body = json!({"position": 1});
        self.reviewer.client.post(&url, body).await
    }

    async fn verdict_url(&self, person: Uuid) -> String {
        let service = "SELECT id FROM services WHERE name = 'VPN'";
        let service: Uuid = sqlx::query_scalar(service)
            .fetch_one(&self.s.w.app.ctx.db.pool)
            .await
            .unwrap();
        format!("/api/v1/participations/{person}/verdicts/{service}")
    }

    /// With everything in sight that there is.
    async fn decide(&mut self, person: Uuid, mut body: Value) -> (StatusCode, Value) {
        if body.get("verdict").is_some_and(Value::is_string) && body.get("seen").is_none() {
            let v = self.look().await;
            let mut all = v["entries"].as_array().unwrap().iter();
            let entry = all.find(|e| e["participation"] == json!(person));
            let seen = entry.map_or(1, |e| e["attempts"].as_array().unwrap().len());
            body["seen"] = json!(seen);
        }
        let url = self.verdict_url(person).await;
        self.reviewer.client.put(&url, body).await
    }

    /// What somebody has in sight who closes the review now.
    async fn in_sight(&mut self) -> Value {
        let v = self.look().await;
        let all = v["entries"].as_array().unwrap().iter();
        let seen: usize = all.map(|e| e["attempts"].as_array().unwrap().len()).sum();
        json!({"seen": seen, "to_decide": v["to_decide"]})
    }

    async fn step(&mut self, step: &str, body: Value) -> (StatusCode, Value) {
        let url = format!("{}/{step}", self.url());
        self.reviewer.client.post(&url, body).await
    }

    async fn close(&mut self) {
        let body = self.in_sight().await;
        let (status, v) = self.step("close", body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["state"], "closed");
    }

    /// The entries of the audit log with this code: who did it, and the details.
    async fn logged(&self, event: &str) -> Vec<(Option<Uuid>, DateTime<Utc>, Value)> {
        let rows: Vec<(Option<Uuid>, DateTime<Utc>, Vec<u8>)> = sqlx::query_as(
            "SELECT actor_id, created, details FROM audit_log WHERE event = $1 ORDER BY seq",
        )
        .bind(event)
        .fetch_all(&self.s.w.app.ctx.db.pool)
        .await
        .unwrap();
        let cipher = &self.s.w.app.ctx.cipher;
        let open = |(who, at, sealed): (_, _, Vec<u8>)| {
            let envelope: Value = cipher.dec_json(&sealed).unwrap();
            (who, at, envelope["details"].clone())
        };
        rows.into_iter().map(open).collect()
    }
}

#[tokio::test]
async fn only_reviewers_with_a_second_factor_open_the_review() {
    let mut r = Review::new().await;
    let typed = r.s.signs_in(r.s.anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    let real = json!({"verdict": "real", "seen": 1});
    let requests = [
        (Method::GET, r.url(), None),
        (
            Method::PUT,
            r.verdict_url(r.s.anna).await,
            Some(real.clone()),
        ),
        (
            Method::POST,
            format!("/api/v1/submissions/{}/password", typed.id),
            Some(json!({"position": 1})),
        ),
        (
            Method::POST,
            format!("{}/close", r.url()),
            Some(json!({"seen": 1, "to_decide": 0})),
        ),
        (
            Method::POST,
            format!("{}/reopen", r.url()),
            Some(json!({"reason": "One more look"})),
        ),
    ];
    let app = &r.s.w.app;
    let company = r.s.w.company;
    let other = app.company("Other").await;
    let mut nobody: Vec<(&str, Client, StatusCode, &str)> = vec![
        (
            "a reviewer of another company",
            app.member_with_mfa(other, &["reviewer"]).await.client,
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "an administrator",
            app.admin().await,
            StatusCode::FORBIDDEN,
            "permission_denied",
        ),
        (
            "a reviewer without a second factor",
            app.member(company, &["reviewer"]).await,
            StatusCode::FORBIDDEN,
            "mfa-required",
        ),
    ];
    for roles in [&["operator"][..], &["viewer"], &["operator", "viewer"]] {
        let client = app.member_with_mfa(company, roles).await.client;
        nobody.push((roles[0], client, StatusCode::FORBIDDEN, "permission_denied"));
    }
    for (method, url, body) in &requests {
        for (who, client, expected, code) in &mut nobody {
            let answer = client.call(method.clone(), url, body.clone(), &[]).await;
            let (status, v, _) = answer;
            assert_eq!(status, *expected, "{who} {method} {url}: {v}");
            assert_eq!(v["code"], *code, "{who} {method} {url}: {v}");
            assert!(!v.to_string().contains(EXAMPLE));
        }
        let mut client = app.client();
        let answer = client.call(method.clone(), url, body.clone(), &[]).await;
        assert!([StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&answer.0));
    }
    assert!(r.logged("review.password_shown").await.is_empty());
    for (method, url, body) in &requests {
        let client = &mut r.reviewer.client;
        let answer = client.call(method.clone(), url, body.clone(), &[]).await;
        assert_eq!(answer.0, StatusCode::OK, "{method} {url}: {}", answer.1);
    }
}

#[tokio::test]
async fn a_password_needs_a_sign_in_with_the_second_factor_a_short_time_ago() {
    let short = Duration::from_secs(3);
    let w = World::with(|s| s.sensitive_operation_timeout = short).await;
    let s = Started::of(w.with_people(1).await.start().await).await;
    let mut r = Review::of(s).await;
    let typed = r.s.signs_in(r.s.anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    // Whoever adds the second factor later signed in without it, and so does an API token.
    let company = r.s.w.company;
    let mut late = r.s.w.app.member_without_mfa(company, &["reviewer"]).await;
    r.s.w.app.add_totp(late.id).await;
    std::mem::swap(&mut late, &mut r.reviewer);
    assert_eq!(r.look().await["second_factor"], Value::Null);
    let (status, v) = r.show(typed.id).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(v["code"], "reauth-required", "{v}");
    assert!(!v.to_string().contains(EXAMPLE));

    // Confirming it once more is enough, for some time.
    r.reviewer.sign_in(0).await;
    let (status, v) = r.show(typed.id).await;
    assert_eq!((status, &v["password"]), (StatusCode::OK, &json!(EXAMPLE)));
    let known = r.look().await["second_factor"].clone();
    let time = |v: &Value| text(v).parse::<DateTime<Utc>>().unwrap();
    assert_eq!(
        time(&known["until"]) - time(&known["at"]),
        TimeDelta::from_std(short).unwrap()
    );
    tokio::time::sleep(short).await;
    let (status, v) = r.show(typed.id).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(v["code"], "reauth-required", "{v}");
    assert_eq!(r.look().await["second_factor"], Value::Null);
    assert_eq!(r.logged("review.password_shown").await.len(), 1);
}

/// The provider may have asked for its own second factor, but nobody here knows that.
#[tokio::test]
async fn single_sign_on_alone_shows_no_password() {
    let mut r = Review::new().await;
    let typed = r.s.signs_in(r.s.anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    let ctx = &r.s.w.app.ctx;
    ctx.config
        .set_db_values([("REMOTE_USER_AUTH_ENABLED", json!(true))]);
    let owner = UserService::get(ctx, r.reviewer.id).await;
    let owner = owner.unwrap().unwrap();
    identities::create(ctx, &owner, "remoteuser", "reviewer@idp", &owner)
        .await
        .unwrap();
    r.reviewer.client = r.s.w.app.client();
    let url = "/api/v1/auth/login/remoteuser";
    let header = [("remote-user", "reviewer@idp")];
    let sign_in = async |client: &mut Client| {
        let body = Some(json!({}));
        let (status, v, _) = client.call(Method::POST, url, body, &header).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    };
    let v = sign_in(&mut r.reviewer.client).await;
    assert_eq!(v["status"], "success");
    let (status, v) = r.show(typed.id).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(v["code"], "reauth-required", "{v}");

    // Confirming it asks for the second factor that is known here.
    let v = sign_in(&mut r.reviewer.client).await;
    assert_eq!(v["status"], "mfa-required", "{v}");
    assert_eq!(r.show(typed.id).await.0, StatusCode::FORBIDDEN);
    let body = json!({"id": v["mfa"][0]["id"], "code": code(1)});
    let answer = r.reviewer.client.post("/api/v1/auth/login/code", body);
    assert_eq!(answer.await.1["status"], "success");
    assert_eq!(r.show(typed.id).await.1["password"], EXAMPLE);
}

#[tokio::test]
async fn every_showing_is_logged_with_who_whose_and_when() {
    let mut r = Review::new().await;
    let typed = r.s.signs_in(r.s.anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    let before = Utc::now();
    for _ in 0..2 {
        let (status, v) = r.show(typed.id).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v, json!({"password": EXAMPLE, "seconds": 30}));
    }
    let logged = r.logged("review.password_shown").await;
    assert_eq!(logged.len(), 2);
    for (who, at, details) in &logged {
        assert_eq!(*who, Some(r.reviewer.id));
        assert!(*at >= before - TimeDelta::seconds(1) && *at <= Utc::now());
        assert_eq!(details["person"], "Anna Kowalska <anna@acme.com>");
        assert_eq!(details["participation"], json!(r.s.anna));
        assert_eq!(details["submission"], json!(typed.id));
        assert_eq!(details["service"], "VPN");
        assert!(!details.to_string().contains(EXAMPLE), "{details}");
    }

    // What nobody can write down is not shown.
    r.s.w.sql("ALTER TABLE audit_log RENAME TO away").await;
    let (status, v) = r.show(typed.id).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!v.to_string().contains(EXAMPLE), "{v}");
}

#[tokio::test]
async fn the_review_has_hints_but_no_password() {
    let mut r = Review::new().await;
    r.s.w
        .sql("UPDATE services SET username_pattern = '{f}{last}', min_password_length = 16")
        .await;
    let at = |mut did: Did, seconds| {
        did.at = Utc::now() - TimeDelta::seconds(seconds);
        did
    };
    let (anna, second) = (r.s.anna, r.s.second);
    let first = at(r.s.signs_in(anna, EXAMPLE), 90);
    let other = at(r.s.signs_in(anna, OTHER), 60);
    let again = at(r.s.signs_in(anna, EXAMPLE), 30);
    let typed = [("username", "somebody"), ("password", EXAMPLE)];
    let foreign = at(Did::typed(second, r.s.sign_in, &typed), 20);
    let empty = at(r.s.signs_in(second, ""), 10);
    let questions = Did::typed(second, r.s.questions, &[("days", "3 days")]);
    let all = [first.clone(), other, again, foreign, empty, questions];
    r.arrives(&all).await;

    let v = r.look().await;
    for secret in [EXAMPLE, OTHER, "3 days"] {
        assert!(!v.to_string().contains(secret), "{v}");
    }
    assert_eq!((&v["state"], &v["total"]), (&json!("open"), &json!(2)));
    assert_eq!(v["to_decide"], 2);
    let anna = r.about(anna).await;
    assert_eq!(anna["person"]["last_name"], "Kowalska");
    assert_eq!(anna["person"]["email"], "anna@acme.com");
    assert_eq!(anna["service"]["name"], "VPN");
    assert_eq!(
        (&anna["verdict"], &anna["different"]),
        (&Value::Null, &json!(2))
    );
    let attempts = anna["attempts"].as_array().unwrap();
    assert_eq!(attempts.len(), 3);
    // The newest is first.
    assert_eq!(attempts[2]["submission"], json!(first.id));
    assert_eq!(attempts[2]["position"], 1);
    assert_eq!(attempts[2]["username"], "akowalska");
    let hints = |n: usize| &attempts[n]["hints"];
    assert_eq!(hints(2)["fits_person"], true);
    assert_eq!(hints(2)["length"], 14);
    let too_short = |n: usize| hints(n)["too_short"].as_bool().unwrap();
    assert_eq!([too_short(0), too_short(1)], [true, false]);
    let again = |n: usize| hints(n)["typed_again"].as_bool().unwrap();
    assert_eq!([again(0), again(1), again(2)], [true, false, true]);

    let second = r.about(second).await;
    assert_eq!(second["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(second["attempts"][0]["hints"]["fits_person"], false);
    assert_eq!(second["attempts"][0]["hints"]["typed_again"], false);
}

#[tokio::test]
async fn a_review_works_without_whole_passwords() {
    let mut r = Review::new().await;
    r.s.w.leave_passwords_out().await;
    r.s.w
        .sql("UPDATE services SET min_password_length = 11")
        .await;
    let (anna, second) = (r.s.anna, r.s.second);
    // The last line of defence: this one came whole.
    let whole = r.s.signs_in(anna, "Summer2024!");
    let short = r.s.signs_in(anna, "S***!***11");
    let tiny = r.s.signs_in(second, "abc");
    r.arrives(&[whole.clone(), short, tiny]).await;

    let found = r.about(anna).await;
    assert_eq!(
        (&found["different"], &found["to_decide"]),
        (&json!(1), &json!(true))
    );
    for attempt in found["attempts"].as_array().unwrap() {
        assert_eq!(attempt["masked"], "S***!***11");
        let hints = &attempt["hints"];
        assert_eq!(
            (&hints["length"], &hints["typed_again"]),
            (&json!(11), &json!(true))
        );
        assert_eq!(hints["too_short"], false);
        // Two characters do not say what all the others are.
        assert_eq!(hints["kinds"], Value::Null);
    }
    let found = r.about(second).await;
    assert_eq!(found["attempts"][0]["masked"], "******3");
    assert_eq!(found["attempts"][0]["hints"]["too_short"], true);
    let (status, v) = r.show(whole.id).await;
    assert_eq!(
        (status, &v["password"]),
        (StatusCode::OK, &json!("S***!***11"))
    );
    let person = format!("/api/v1/participations/{anna}");
    let (status, v) = r.reviewer.client.get(&person).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(v["passwords"][0].is_object(), "{v}");
    assert!(!v.to_string().contains("Summer"), "{v}");
    let (status, v) = r.decide(anna, json!({"verdict": "real"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let verified = r.s.verified().await;
    assert_eq!((verified.submissions, verified.changed), (3, Vec::new()));
}

/// Somebody turns it on while the campaign is going.
#[tokio::test]
async fn passwords_from_before_stay_as_they_came() {
    let mut r = Review::new().await;
    let mut late = r.s.signs_in(r.s.anna, "From before 1");
    late.at = Utc::now() - TimeDelta::seconds(5);
    r.s.w.leave_passwords_out().await;
    let after = r.s.signs_in(r.s.anna, "From after 1");
    r.arrives(&[late.clone(), after.clone()]).await;
    assert_eq!(r.show(late.id).await.1["password"], "From before 1");
    assert_eq!(r.show(after.id).await.1["password"], "F***1***12");
    let found = r.about(r.s.anna).await;
    let masked = [
        &found["attempts"][0]["masked"],
        &found["attempts"][1]["masked"],
    ];
    assert_eq!(masked, [&json!("F***1***12"), &Value::Null]);
}

/// The same person in the next campaign of the company.
#[tokio::test]
async fn a_password_from_another_campaign_is_recognised() {
    let mut r = Review::new().await;
    let typed = r.s.signs_in(r.s.anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    let w = &mut r.s.w;
    w.step("end").await;
    let (_, old) = w.operator.get(&w.campaign).await;
    let (_, copy) = w.operator.get(&w.copy).await;
    let (_, all) = w
        .operator
        .get(&format!("/api/v1/companies/{}/scenarios", w.company))
        .await;
    let url = format!("/api/v1/engagements/{}/campaigns", w.engagement);
    let made = w.make(&url, json!({"scenario": all[0]["id"]})).await;
    w.campaign = format!("/api/v1/campaigns/{}", text(&made["id"]));
    w.copy = format!("/api/v1/scenarios/{}", text(&made["scenario"]["id"]));
    let parts = json!({
        "sender": old["sender"]["id"], "address": old["address"]["id"],
        "lists": [old["lists"][0]["id"]], "schedule": {"days": 0},
    });
    w.set(parts).await;
    let payroll = json!({"name": "Payroll", "kind": "other"});
    let url = format!("/api/v1/companies/{}/services", w.company);
    let payroll = w.make(&url, payroll).await;
    // It asks for something else than before.
    assert_ne!(copy["stages"][1]["service"], payroll["id"]);
    w.page(1, json!({"service": payroll["id"]})).await;
    w.step("start").await;
    w.backed_up().await;
    let sign_in = w.pages().await[1];
    let anna = w.everybody().await["anna@acme.com"];
    let second = w.everybody().await["p1@acme.com"];
    let fields = [("username", "akowalska"), ("password", EXAMPLE)];
    let all = [
        Did::typed(anna, sign_in, &fields),
        Did::typed(second, sign_in, &fields),
    ];
    r.arrives(&all).await;
    let hints = r.about(anna).await["attempts"][0]["hints"].clone();
    assert_eq!(
        (&hints["used_elsewhere"], &hints["typed_again"]),
        (&json!(true), &json!(false))
    );
    // What other people type says nothing.
    let hints = r.about(second).await["attempts"][0]["hints"].clone();
    assert_eq!(hints["used_elsewhere"], false);
    // The first campaign has its own review.
    assert_eq!(r.look().await["total"], 2);
}

#[tokio::test]
async fn there_is_one_verdict_for_a_person_and_a_service() {
    let mut r = Review::new().await;
    let (anna, second) = (r.s.anna, r.s.second);
    let typed = r.s.signs_in(anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    // Whoever typed nothing has none.
    let (status, _) = r.decide(second, json!({"verdict": "real"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for wrong in [
        json!({}),
        json!({"verdict": "maybe"}),
        json!({"verdict": 1}),
    ] {
        let (status, v) = r.decide(anna, wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["verdict"].is_array(), "{v}");
    }
    let long = json!({"verdict": "real", "note": "x".repeat(2001)});
    assert!(r.decide(anna, long).await.1["note"].is_array());

    let body = json!({"verdict": "unsure", "note": "Asked the client"});
    let (status, v) = r.decide(anna, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["verdict"]["verdict"], "unsure");
    assert_eq!(v["verdict"]["note"], "Asked the client");
    assert_eq!(v["verdict"]["by"], json!(r.reviewer.name));
    assert_eq!(v["to_decide"], false);
    // A new verdict replaces it. What is not named stays.
    let (_, v) = r.decide(anna, json!({"verdict": "real"})).await;
    assert_eq!(v["verdict"]["note"], "Asked the client");
    assert_eq!(v["to_decide"], false);
    assert_eq!(r.s.w.number("SELECT count(*) FROM verdicts").await, 1);
    let look = r.look().await;
    assert_eq!((&look["to_decide"], &look["total"]), (&json!(0), &json!(1)));
    let logged = r.logged("review.verdict").await;
    let given: Vec<_> = logged
        .iter()
        .map(|(_, _, d)| d["verdict"].clone())
        .collect();
    assert_eq!(given, ["unsure", "real"]);
    assert_eq!(logged[0].2["person"], "Anna Kowalska <anna@acme.com>");
    // One that was a mistake is taken back.
    let (_, v) = r.decide(anna, json!({"verdict": null})).await;
    assert_eq!(
        (&v["verdict"], &v["to_decide"]),
        (&Value::Null, &json!(true))
    );
    assert_eq!(r.s.w.number("SELECT count(*) FROM verdicts").await, 0);

    // Notes and names are stored sealed.
    r.decide(anna, json!({"verdict": "real", "note": "Asked the client"}))
        .await;
    let row: String = sqlx::query_scalar("SELECT v::text FROM verdicts v")
        .fetch_one(&r.s.w.app.ctx.db.pool)
        .await
        .unwrap();
    assert!(!row.contains("Asked") && !row.contains(&r.reviewer.name));
}

#[tokio::test]
async fn a_new_password_asks_for_a_decision_again_unless_one_was_real() {
    let mut r = Review::new().await;
    let (anna, second) = (r.s.anna, r.s.second);
    r.arrives(&[r.s.signs_in(anna, EXAMPLE), r.s.signs_in(second, EXAMPLE)])
        .await;
    r.decide(anna, json!({"verdict": "not_real"})).await;
    r.decide(second, json!({"verdict": "real"})).await;
    assert_eq!(r.look().await["to_decide"], 0);
    r.arrives(&[r.s.signs_in(anna, OTHER), r.s.signs_in(second, OTHER)])
        .await;
    let new = |entry: &Value| {
        let all = entry["attempts"].as_array().unwrap().iter();
        all.map(|a| a["new"].as_bool().unwrap()).collect::<Vec<_>>()
    };
    let one = r.about(anna).await;
    assert_eq!(
        (&one["to_decide"], new(&one)),
        (&json!(true), vec![true, false])
    );
    assert_eq!(one["verdict"]["verdict"], "not_real");
    let two = r.about(second).await;
    assert_eq!(
        (&two["to_decide"], new(&two)),
        (&json!(false), vec![true, false])
    );
    assert_eq!(r.look().await["to_decide"], 1);
    r.decide(anna, json!({"verdict": "not_real"})).await;
    assert_eq!(new(&r.about(anna).await), [false, false]);
}

/// People try a wrong one first and the right one a moment later.
#[tokio::test]
async fn a_verdict_is_only_about_what_somebody_saw() {
    let mut r = Review::new().await;
    let anna = r.s.anna;
    r.arrives(&[r.s.signs_in(anna, "test")]).await;
    for wrong in [
        json!({"verdict": "real", "seen": "1"}),
        json!({"verdict": "real", "seen": null}),
    ] {
        let (status, v) = r.decide(anna, wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    }
    let (status, v) = r
        .decide(anna, json!({"verdict": "not_real", "seen": 1}))
        .await;
    assert_eq!((status, &v["to_decide"]), (StatusCode::OK, &json!(false)));
    r.arrives(&[r.s.signs_in(anna, EXAMPLE)]).await;

    // Somebody still has the page from before in front of them.
    let (status, v) = r
        .decide(anna, json!({"verdict": "not_real", "seen": 1}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(v.to_string().contains("Another password"), "{v}");
    // A note says nothing about the new one, and changes no verdict of a colleague.
    let written = r.about(anna).await["verdict"]["at"].clone();
    let (status, v) = r.decide(anna, json!({"note": "Asked the client"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["verdict"]["note"], "Asked the client");
    assert_eq!(v["verdict"]["verdict"], "not_real");
    assert_eq!(
        (&v["verdict"]["at"], &v["to_decide"]),
        (&written, &json!(true))
    );
    assert_eq!(v["attempts"][0]["new"], true);
    assert_eq!(r.logged("review.verdict").await.len(), 1);
    let noted = r.logged("review.note").await;
    assert_eq!(noted[0].0, Some(r.reviewer.id));
    assert_eq!(noted[0].2["person"], "Anna Kowalska <anna@acme.com>");
    assert!(!noted[0].2.to_string().contains("Asked"));

    let (status, v) = r.decide(anna, json!({"verdict": "real", "seen": 2})).await;
    assert_eq!((status, &v["to_decide"]), (StatusCode::OK, &json!(false)));
    assert_eq!(v["verdict"]["note"], "Asked the client");
    // Without a verdict there is nothing to write a note about.
    r.decide(anna, json!({"verdict": null})).await;
    let (status, v) = r.decide(anna, json!({"note": "Asked"})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
}

#[tokio::test]
async fn a_review_is_closed_only_as_somebody_saw_it() {
    let mut r = Review::new().await;
    let (anna, second) = (r.s.anna, r.s.second);
    r.arrives(&[r.s.signs_in(anna, "test")]).await;
    r.decide(anna, json!({"verdict": "not_real"})).await;
    for wrong in [json!({}), json!({"seen": 1}), json!({"to_decide": 0})] {
        let (status, v) = r.step("close", wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    }
    let before = r.in_sight().await;
    assert_eq!(before, json!({"seen": 1, "to_decide": 0}));
    r.arrives(&[r.s.signs_in(second, EXAMPLE)]).await;
    let (status, v) = r.step("close", before.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    // Also when somebody decided another one meanwhile, so that as many are left.
    r.decide(second, json!({"verdict": "unsure"})).await;
    let (status, _) = r.step("close", before).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(r.look().await["state"], "open");
    r.close().await;
    let logged = r.logged("review.closed").await;
    assert_eq!(logged.len(), 1);
    assert_eq!(
        (&logged[0].2["passwords"], &logged[0].2["undecided"]),
        (&json!(2), &json!(0))
    );
}

/// As many as one form can have at most.
#[tokio::test]
async fn a_form_with_many_passwords_holds_up_nobody() {
    let mut r = Review::new().await;
    let typed = vec![("password", EXAMPLE); 1000];
    r.arrives(&[Did::typed(r.s.anna, r.s.sign_in, &typed)])
        .await;
    let start = std::time::Instant::now();
    let one = r.about(r.s.anna).await;
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(one["attempts"].as_array().unwrap().len(), 1000);
    assert_eq!(one["attempts"][0]["hints"]["typed_again"], true);
    assert_eq!(one["attempts"][0]["label"], "Password");
}

#[tokio::test]
async fn a_closed_review_keeps_its_verdicts_and_its_passwords() {
    let mut r = Review::new().await;
    let (anna, second) = (r.s.anna, r.s.second);
    let typed = r.s.signs_in(anna, EXAMPLE);
    r.arrives(&[typed.clone(), r.s.signs_in(second, OTHER)])
        .await;
    r.decide(anna, json!({"verdict": "real"})).await;
    let (status, _) = r.step("reopen", json!({"reason": "Why not"})).await;
    assert_eq!(status, StatusCode::CONFLICT, "it is open");
    r.close().await;
    let body = r.in_sight().await;
    let (status, _) = r.step("close", body).await;
    assert_eq!(status, StatusCode::CONFLICT, "it is closed already");
    for (person, verdict) in [(anna, json!("not_real")), (second, json!("real"))] {
        let (status, v) = r.decide(person, json!({"verdict": verdict})).await;
        assert_eq!(status, StatusCode::CONFLICT, "{v}");
    }
    assert_eq!(r.about(anna).await["verdict"]["verdict"], "real");
    let (status, v) = r.show(typed.id).await;
    assert_eq!((status, &v["password"]), (StatusCode::OK, &json!(EXAMPLE)));

    // Opening it again takes a reason.
    for wrong in [json!({}), json!({"reason": "  "}), json!({"reason": 7})] {
        let (status, v) = r.step("reopen", wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["reason"].is_array(), "{v}");
    }
    assert_eq!(r.look().await["state"], "closed");
    let (status, v) = r
        .step("reopen", json!({"reason": "The client called"}))
        .await;
    assert_eq!(
        (status, &v["state"]),
        (StatusCode::OK, &json!("open")),
        "{v}"
    );
    let steps = v["steps"].as_array().unwrap();
    let names: Vec<_> = steps.iter().map(|s| &s["step"]).collect();
    assert_eq!(names, ["closed", "reopened"]);
    assert_eq!(steps[1]["reason"], "The client called");
    assert_eq!(steps[1]["by"], json!(r.reviewer.name));
    let (status, _) = r.decide(second, json!({"verdict": "not_real"})).await;
    assert_eq!(status, StatusCode::OK);
    let logged = r.logged("review.reopened").await;
    assert_eq!(logged[0].0, Some(r.reviewer.id));
    assert_eq!(logged[0].2["reason"], "The client called");
    assert_eq!(r.logged("review.closed").await[0].2["undecided"], 1);
}

/// An agent that was away delivers what it had.
#[tokio::test]
async fn late_passwords_open_a_closed_review_again() {
    let mut r = Review::new().await;
    let (anna, second) = (r.s.anna, r.s.second);
    let typed = r.s.signs_in(anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    r.decide(anna, json!({"verdict": "real"})).await;
    r.close().await;
    // A visit or an answer without a password is nothing to decide.
    let answers = Did::typed(second, r.s.questions, &[("days", "3 days")]);
    r.arrives(&[Did::new("visited", second, r.s.sign_in), answers])
        .await;
    assert_eq!(r.look().await["state"], "closed");

    let mut late = r.s.signs_in(second, OTHER);
    late.at = Utc::now() - TimeDelta::hours(5);
    r.arrives(std::slice::from_ref(&late)).await;
    let v = r.look().await;
    assert_eq!((&v["state"], &v["to_decide"]), (&json!("open"), &json!(1)));
    let steps = v["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!(
        (&steps[1]["step"], &steps[1]["by"]),
        (&json!("late"), &Value::Null)
    );
    assert_eq!(r.about(second).await["attempts"][0]["new"], true);
    assert_eq!(r.about(anna).await["attempts"][0]["new"], false);
    let logged = r.logged("review.reopened").await;
    assert_eq!((logged.len(), logged[0].0), (1, None));
    let (_, bell) = r
        .reviewer
        .client
        .get("/api/v1/users/self/notifications")
        .await;
    let bell = bell.to_string();
    assert!(
        bell.contains("opened again") && bell.contains(&r.s.w.campaign[16..]),
        "{bell}"
    );

    // The agent does not know that it arrived and sends it once more.
    r.arrives(std::slice::from_ref(&late)).await;
    let entry = r.about(second).await;
    assert_eq!(entry["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(r.look().await["steps"].as_array().unwrap().len(), 2);
    // Once it is closed again, nothing of this is new any more.
    r.close().await;
    assert_eq!(r.about(second).await["attempts"][0]["new"], false);
}

#[tokio::test]
async fn passwords_open_long_after_everything_is_over() {
    let mut r = Review::new().await;
    let typed = r.s.signs_in(r.s.anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    r.close().await;
    r.s.w.step("end").await;
    for sql in [
        "UPDATE engagements SET starts_on = '2020-01-01', ends_on = '2020-02-01'",
        "UPDATE campaigns SET ended_at = '2020-02-01'",
        "UPDATE agent_events SET at = '2020-01-15', received = '2020-01-15', opened_at = '2020-01-15'",
    ] {
        r.s.w.sql(sql).await;
    }
    // Also when nobody has the agent any more, or the page asks for something else now.
    let (status, v) = r.show(typed.id).await;
    assert_eq!((status, &v["password"]), (StatusCode::OK, &json!(EXAMPLE)));
    assert_eq!(r.look().await["total"], 1);
}

#[tokio::test]
async fn a_password_without_a_service_can_be_decided() {
    let mut r = Review::new().await;
    r.s.w.page(1, json!({"service": null})).await;
    r.s.w.sql("DELETE FROM campaign_versions").await;
    let typed = r.s.signs_in(r.s.anna, EXAMPLE);
    r.arrives(std::slice::from_ref(&typed)).await;
    let entry = r.about(r.s.anna).await;
    assert_eq!(entry["service"], Value::Null);
    let url = format!("/api/v1/participations/{}/verdicts/none", r.s.anna);
    for verdict in ["unsure", "real"] {
        let body = json!({"verdict": verdict, "seen": 1});
        let (status, v) = r.reviewer.client.put(&url, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["verdict"]["verdict"], verdict);
    }
    assert_eq!(r.look().await["to_decide"], 0);
}

#[tokio::test]
async fn wrong_places_have_no_password() {
    let mut r = Review::new().await;
    let typed = r.s.signs_in(r.s.anna, EXAMPLE);
    let empty = r.s.signs_in(r.s.second, "");
    r.arrives(&[typed.clone(), empty.clone()]).await;
    for id in [Uuid::new_v4(), empty.id] {
        assert_eq!(r.show(id).await.0, StatusCode::NOT_FOUND);
    }
    let url = format!("/api/v1/submissions/{}/password", typed.id);
    for (body, expected) in [
        (json!({"position": 0}), StatusCode::NOT_FOUND),
        (json!({"position": "x"}), StatusCode::BAD_REQUEST),
        (json!({}), StatusCode::BAD_REQUEST),
    ] {
        let (status, v) = r.reviewer.client.post(&url, body).await;
        assert_eq!(status, expected, "{v}");
    }
    // Nothing of an answer stays in a browser, and API tokens get none.
    let body = Some(json!({"position": 1}));
    let client = &mut r.reviewer.client;
    let (_, _, headers) = client.call(Method::POST, &url, body.clone(), &[]).await;
    let kept = headers["cache-control"].to_str().unwrap();
    assert!(kept.contains("no-store"), "{kept}");
    let (status, token) = client
        .post("/api/v1/users/self/apitokens", json!({"name": "Script"}))
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "it needs a second sign-in: {token}"
    );
    r.reviewer.sign_in(1).await;
    let (status, token) = r
        .reviewer
        .client
        .post("/api/v1/users/self/apitokens", json!({"name": "Script"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{token}");
    let mut script = r.s.w.app.client();
    script.bearer = Some(text(&token["token"]));
    let (status, v, _) = script.call(Method::POST, &url, body, &[]).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
    assert!(!v.to_string().contains(EXAMPLE));
    eventually("it was shown once", async || {
        r.logged("review.password_shown").await.len() == 1
    })
    .await;
}
