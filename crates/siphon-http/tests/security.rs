//! Changes to how one signs in need a confirmed identity, and second factors hold against
//! parallel requests.

mod common;

use std::sync::Arc;

use common::*;
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::access::{self, Caller, CompanyRole};
use siphon_core::users::UserService;

const SELF: &str = "/api/v1/users/self/";

/// A client that uses an API token of the account.
async fn with_token(app: &TestApp, name: &str, pw: &str) -> Client {
    let mut c = app.confirmed(name, pw).await;
    let (s, tok) = c
        .post("/api/v1/users/self/apitokens/", json!({"name": "test"}))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{tok}");
    let mut t = app.client();
    t.bearer = Some(tok["token"].as_str().unwrap().to_string());
    t
}

fn assert_refused(what: &str, (status, body): (StatusCode, Value), code: &str) {
    assert_eq!(status, StatusCode::FORBIDDEN, "{what}: {body}");
    assert_eq!(body["code"], code, "{what}: {body}");
}

#[tokio::test]
async fn own_email_and_username_need_a_confirmed_identity() {
    let app = TestApp::new().await;
    let (name, pw) = app.user(false).await;
    let mut c = app.sign_in(&name, &pw).await;
    let mut t = with_token(&app, &name, &pw).await;
    let id = c.get(SELF).await.1["id"].as_str().unwrap().to_string();
    let by_id = format!("/api/v1/users/{id}/");

    // The email address receives password-reset links: whoever changes it owns the account.
    for path in [SELF, by_id.as_str()] {
        for change in [
            json!({"email": "attacker@example.test"}),
            json!({"username": format!("{name}-x")}),
        ] {
            assert_refused(
                "browser session",
                c.patch(path, change.clone()).await,
                "reauth-required",
            );
            assert_refused(
                "API token",
                t.patch(path, change).await,
                "permission_denied_with_apitoken_auth",
            );
        }
    }
    let (_, me) = c.get(SELF).await;
    assert_eq!(me["email"], Value::Null);
    assert_eq!(me["username"], name.as_str());

    // Other personal data, also sent together with an unchanged address, as the form does.
    for client in [&mut c, &mut t] {
        let (s, body) = client
            .patch(
                SELF,
                json!({"username": name, "email": "", "first_name": "Ada", "phone": "1"}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{body}");
        assert_eq!(body["first_name"], "Ada");
    }

    let mut ok = app.confirmed(&name, &pw).await;
    let (s, body) = ok.patch(SELF, json!({"email": "owner@example.test"})).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["email"], "owner@example.test");
}

// ---- second factors ----

/// Registers a TOTP app and backup codes; returns `(name, password, totp, backup codes)`.
async fn user_with_mfa(app: &TestApp) -> (String, String, totp_rs::TOTP, Vec<String>) {
    let (name, pw) = app.user(false).await;
    let mut c = app.confirmed(&name, &pw).await;
    let mfa = "/api/v1/users/self/mfa/register";
    let (_, begin) = c.post(&format!("{mfa}/totp/begin/"), json!({})).await;
    let secret = begin["s"].as_str().unwrap().to_string();
    let totp = totp_rs::TOTP::new_unchecked(
        totp_rs::Algorithm::SHA1,
        6,
        1,
        30,
        totp_rs::Secret::Encoded(secret).to_bytes().unwrap(),
        None,
        String::new(),
    );
    let (s, body) = c
        .post(
            &format!("{mfa}/totp/complete/"),
            json!({"code": totp.generate_current().unwrap()}),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{body}");
    let (_, codes) = c.post(&format!("{mfa}/backup/begin/"), json!({})).await;
    let (s, body) = c.post(&format!("{mfa}/backup/complete/"), json!({})).await;
    assert_eq!(s, StatusCode::CREATED, "{body}");
    let codes = codes["backup_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    (name, pw, totp, codes)
}

/// Signs in with one code per entry of `codes`, all second steps at the same time.
async fn parallel_codes(
    app: &TestApp,
    name: &str,
    pw: &str,
    method: &str,
    codes: Vec<String>,
) -> Vec<(StatusCode, Value)> {
    let mut waiting = Vec::new();
    for code in codes {
        let mut c = app.client();
        let (s, body) = c
            .post(
                "/api/v1/auth/login/",
                json!({"username": name, "password": pw}),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "mfa-required", "{body}");
        let id = body["mfa"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["method_type"] == method)
            .unwrap()["id"]
            .clone();
        waiting.push((c, json!({"id": id, "code": code})));
    }
    let barrier = Arc::new(tokio::sync::Barrier::new(waiting.len()));
    let tasks: Vec<_> = waiting
        .into_iter()
        .map(|(mut c, body)| {
            let barrier = barrier.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                c.post("/api/v1/auth/login/code/", body).await
            })
        })
        .collect();
    let mut out = Vec::new();
    for t in tasks {
        out.push(t.await.unwrap());
    }
    out
}

fn next_code(totp: &totp_rs::TOTP) -> String {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    totp.generate(now + 30)
}

fn successes(answers: &[(StatusCode, Value)]) -> usize {
    answers.iter().filter(|a| a.0 == StatusCode::OK).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_factor_code_works_once() {
    let app = TestApp::new().await;
    let (name, pw, totp, backup) = user_with_mfa(&app).await;
    // The current one was used to register the app.
    let code = next_code(&totp);
    let answers = parallel_codes(&app, &name, &pw, "totp", vec![code; 12]).await;
    assert_eq!(successes(&answers), 1, "TOTP code: {answers:?}");

    let answers = parallel_codes(&app, &name, &pw, "backup", vec![backup[0].clone(); 12]).await;
    assert_eq!(successes(&answers), 1, "backup code: {answers:?}");

    // Different codes at the same time all work, and every one of them is used up.
    let several = backup[1..7].to_vec();
    let answers = parallel_codes(&app, &name, &pw, "backup", several.clone()).await;
    assert_eq!(successes(&answers), 6, "different codes: {answers:?}");
    let answers = parallel_codes(&app, &name, &pw, "backup", several).await;
    assert_eq!(successes(&answers), 0, "used codes: {answers:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_wrong_codes_stop_at_the_limit() {
    let mut app = TestApp::new().await;
    let mut settings = (*app.ctx.settings).clone();
    settings.mfa_max_failed_attempts = 3;
    app.ctx.settings = Arc::new(settings);
    let (name, pw, totp, _) = user_with_mfa(&app).await;
    // Not a valid code now or in the neighbouring time steps.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let valid: Vec<String> = (0..6).map(|i| totp.generate(now - 60 + i * 30)).collect();
    let wrong: Vec<String> = (0..)
        .map(|n| format!("{n:06}"))
        .filter(|c| !valid.contains(c))
        .take(12)
        .collect();
    let answers = parallel_codes(&app, &name, &pw, "totp", wrong).await;
    let checked = answers
        .iter()
        .filter(|a| a.0 == StatusCode::BAD_REQUEST)
        .count();
    let locked = answers
        .iter()
        .filter(|a| a.1["code"] == "mfa-locked")
        .count();
    assert_eq!((checked, locked), (3, 9), "{answers:?}");
}

const REGISTER: &str = "/api/v1/users/self/mfa/register";

async fn factor_names(c: &mut Client) -> Vec<String> {
    let (_, all) = c.get("/api/v1/users/self/mfa/").await;
    let mut names: Vec<String> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap().to_string())
        .collect();
    names.sort();
    names
}

/// The codes are for the day when somebody does not have their phone with them. On their own, they
/// would be a second password that the browser keeps next to the first.
#[tokio::test]
async fn backup_codes_are_no_second_factor_of_their_own() {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let mut member = app.member_without_mfa(company, &["reviewer"]).await;
    let mut c = app.confirmed(&member.name, &member.password).await;
    let (begin, complete) = (
        format!("{REGISTER}/backup/begin"),
        format!("{REGISTER}/backup/complete"),
    );
    let (status, v) = c.post(&begin, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["detail"].as_str().unwrap().contains("app"), "{v}");

    // They take their phone away while they look at the codes.
    app.add_totp(member.id).await;
    let (status, v) = c.post(&begin, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let pool = &app.ctx.db.pool;
    siphon_db::mfa::delete_all(pool, member.id).await.unwrap();
    let (status, v) = c.post(&complete, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(c.get(SELF).await.1["is_mfa_enabled"], false);

    // Whoever got such codes from an older version is still asked for one, but reviews nothing.
    let codes = json!({"digests": []});
    let sealed = app.ctx.cipher.enc_json(&codes).unwrap();
    siphon_db::mfa::insert(pool, member.id, "backup", "Backup codes", true, &sealed)
        .await
        .unwrap();
    let account = json!({"username": member.name, "password": member.password});
    let (_, v) = member.client.post("/api/v1/auth/login", account).await;
    assert_eq!(v["status"], "mfa-required", "{v}");
    let user = UserService::get(&app.ctx, member.id).await.unwrap();
    let caller = Caller::new(user.unwrap(), false);
    let access = access::company(&app.ctx, &caller, company).await.unwrap();
    let refused = access.require(CompanyRole::Reviewer).unwrap_err();
    assert_eq!(refused.body["code"], "mfa-required");
}

#[tokio::test]
async fn old_backup_codes_stay_until_new_ones_are_stored() {
    let app = TestApp::new().await;
    let (name, pw) = app.user(false).await;
    let mut c = app.confirmed(&name, &pw).await;
    let id = c.get(SELF).await.1["id"].as_str().unwrap().parse().unwrap();
    app.add_totp(id).await;
    let mut store = async |name: &str| {
        let (status, _) = c.post(&format!("{REGISTER}/backup/begin"), json!({})).await;
        assert_eq!(status, StatusCode::OK);
        let named = json!({"name": name});
        let url = format!("{REGISTER}/backup/complete");
        let (status, _) = c.post(&url, named).await;
        (status, factor_names(&mut c).await)
    };
    assert_eq!(store("First").await.1, ["First", "Phone"]);
    siphon_db::sqlx::query("ALTER TABLE mfa_methods ADD CHECK (name <> 'Broken')")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let (status, names) = store("Broken").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(names, ["First", "Phone"]);
    assert_eq!(
        store("Second").await,
        (
            StatusCode::CREATED,
            vec!["Phone".to_string(), "Second".into()]
        )
    );
}
