//! Sessions: what ended stays ended, and nobody is told something else than what happened.

mod common;

use axum::body::{Body, Bytes};
use common::*;
use futures_util::stream;
use http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use siphon_db::sqlx;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tower::ServiceExt;

const SELF: &str = "/api/v1/users/self";
const LOGIN: &str = "/api/v1/auth/login";

/// A request whose body has not arrived yet, although the server works on it already.
struct Held {
    rest: oneshot::Sender<Bytes>,
    answer: JoinHandle<http::Response<Body>>,
}

impl Held {
    async fn post(app: &TestApp, client: &Client, path: &str) -> Self {
        let (begins, begun) = oneshot::channel();
        let (rest, comes) = oneshot::channel::<Bytes>();
        let body = Body::from_stream(stream::once(async move {
            // Whoever reads it has looked at the session before.
            let _ = begins.send(());
            comes.await.map_err(std::io::Error::other)
        }));
        let cookies = client.cookies.iter().map(|(k, v)| format!("{k}={v}"));
        let request = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header(header::COOKIE, cookies.collect::<Vec<_>>().join("; "))
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .unwrap();
        let router = siphon_http::build_router(app.ctx.clone());
        let answer = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
        begun.await.unwrap();
        Self { rest, answer }
    }

    async fn finish(self, body: Value) -> http::Response<Body> {
        self.rest.send(body.to_string().into()).unwrap();
        self.answer.await.unwrap()
    }
}

async fn sql(app: &TestApp, sql: &'static str) {
    sqlx::raw_sql(sql).execute(&app.ctx.db.pool).await.unwrap();
}

/// So little is left of all sessions that the next request makes them longer.
async fn nearly_over(app: &TestApp) {
    sql(
        app,
        "UPDATE sessions SET expires = now() + interval '1 hour'",
    )
    .await;
}

/// Nothing can be done with sessions in this way any more.
async fn refuse(app: &TestApp, what: &str) {
    let sql = format!(
        "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN RAISE EXCEPTION 'no'; END $$; \
         CREATE TRIGGER refuse BEFORE {what} ON sessions FOR EACH ROW EXECUTE FUNCTION refuse()"
    );
    sqlx::raw_sql(&sql).execute(&app.ctx.db.pool).await.unwrap();
}

#[tokio::test]
async fn a_session_that_ended_stays_ended() {
    let app = TestApp::new().await;
    let (name, password) = app.user(false).await;
    let mut client = app.sign_in(&name, &password).await;
    nearly_over(&app).await;
    // Somebody holds a request open while the owner ends all sessions.
    let held = Held::post(&app, &client, "/api/v1/auth/login/code").await;
    sql(&app, "DELETE FROM sessions").await;
    let answer = held.finish(json!({"id": "x", "code": "1"})).await;
    assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(client.get(SELF).await.0, StatusCode::UNAUTHORIZED);

    // The same when the request changes the session.
    let mut client = app.sign_in(&name, &password).await;
    let held = Held::post(&app, &client, LOGIN).await;
    sql(&app, "DELETE FROM sessions").await;
    let account = json!({"username": name, "password": password});
    held.finish(account).await;
    assert_eq!(client.get(SELF).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_late_request_does_not_bring_administrator_mode_back() {
    let app = TestApp::new().await;
    let (name, password) = app.user(true).await;
    let mut admin = app.confirmed(&name, &password).await;
    let enable = "/api/v1/users/self/admin/enable";
    let disable = "/api/v1/users/self/admin/disable";
    let is_on = async |c: &mut Client| {
        let settings = c.get("/api/v1/utils/configuration").await.0;
        settings == StatusCode::OK
    };

    assert_eq!(admin.post(enable, json!({})).await.0, StatusCode::OK);
    assert!(is_on(&mut admin).await);
    nearly_over(&app).await;
    let held = Held::post(&app, &admin, "/api/v1/auth/login/code").await;
    assert_eq!(admin.post(disable, json!({})).await.0, StatusCode::OK);
    held.finish(json!({"id": "x", "code": "1"})).await;
    assert!(!is_on(&mut admin).await);

    // One that changes the session itself is told that it came too late.
    assert_eq!(admin.post(enable, json!({})).await.0, StatusCode::OK);
    let held = Held::post(&app, &admin, LOGIN).await;
    assert_eq!(admin.post(disable, json!({})).await.0, StatusCode::OK);
    let account = json!({"username": name, "password": password});
    let answer = held.finish(account).await;
    assert_eq!(answer.status(), StatusCode::CONFLICT);
    assert!(!is_on(&mut admin).await);
}

#[tokio::test]
async fn sessions_go_on_while_somebody_works() {
    let app = TestApp::new().await;
    let (name, password) = app.user(false).await;
    let mut client = app.sign_in(&name, &password).await;
    nearly_over(&app).await;
    assert_eq!(client.get(SELF).await.0, StatusCode::OK);
    let hours: f64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM expires - now()) / 3600)::float8 FROM sessions",
    )
    .fetch_one(&app.ctx.db.pool)
    .await
    .unwrap();
    assert!(hours > 2.0, "{hours}");
}

#[tokio::test]
async fn whoever_is_told_that_they_signed_out_did() {
    let app = TestApp::new().await;
    let (name, password) = app.user(false).await;
    let mut client = app.sign_in(&name, &password).await;
    refuse(&app, "DELETE").await;
    let (status, said) = client.post("/api/v1/auth/logout", json!({})).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{said}");
    // They can try once more.
    assert_eq!(client.get(SELF).await.0, StatusCode::OK);
    sql(&app, "DROP TRIGGER refuse ON sessions").await;
    let (status, _) = client.post("/api/v1/auth/logout", json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(client.get(SELF).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn nobody_is_signed_in_without_a_session() {
    let app = TestApp::new().await;
    let (name, password) = app.user(false).await;
    refuse(&app, "INSERT").await;
    let account = json!({"username": name, "password": password});
    let (status, said) = app.client().post(LOGIN, account).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{said}");
}

#[tokio::test]
async fn a_database_that_is_gone_signs_nobody_out() {
    let app = TestApp::new().await;
    let (name, password) = app.user(false).await;
    let mut client = app.sign_in(&name, &password).await;
    app.ctx.db.pool.close().await;
    let (status, said) = client.get(SELF).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{said}");
    let (status, _) = client.post("/api/v1/auth/logout", json!({})).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(client.cookies.contains_key("siphon_session"));
    // Files of the web interface have nothing to do with sessions.
    let file = client.get("/static/nothing.js").await.0;
    assert_eq!(file, StatusCode::NOT_FOUND);
}

/// Whoever reads the database does not get into the sessions of others.
#[tokio::test]
async fn the_value_of_the_cookie_is_stored_nowhere() {
    let app = TestApp::new().await;
    let (name, password) = app.user(false).await;
    let client = app.sign_in(&name, &password).await;
    let cookie = &client.cookies["siphon_session"];
    let row: Value = sqlx::query_scalar("SELECT to_jsonb(s) FROM sessions s")
        .fetch_one(&app.ctx.db.pool)
        .await
        .unwrap();
    for (column, value) in row.as_object().unwrap() {
        let Some(bytes) = value.as_str().and_then(|v| v.strip_prefix("\\x")) else {
            continue;
        };
        let bytes: Vec<u8> = (0..bytes.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&bytes[i..i + 2], 16).unwrap())
            .collect();
        let plain = app.ctx.cipher.dec_str(&bytes).unwrap_or_default();
        assert!(!plain.contains(cookie), "{column}");
    }
}
