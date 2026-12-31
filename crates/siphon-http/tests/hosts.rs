//! Under which name people reach the server, and what browsers keep of it.

mod common;

use common::*;
use http::{Method, StatusCode, header};
use serde_json::json;

const LOGOUT: &str = "/api/v1/auth/logout";

/// Sends a form as a browser does. Only the check of its origin can refuse it.
async fn form(client: &mut Client, to: &str, extra: &[(&str, &str)]) -> StatusCode {
    let token = client.cookies["siphon_csrf"].clone();
    let mut all = vec![
        ("content-type", "multipart/form-data; boundary=x"),
        ("x-csrftoken", token.as_str()),
    ];
    all.extend(extra);
    client.send(Method::POST, to, Vec::new(), &all).await.0
}

/// Browsers say it in another place when they speak HTTP/2, which `LOCAL_TLS` offers.
#[tokio::test]
async fn the_name_also_comes_with_http2() {
    let app = TestApp::with(|s| {
        s.local_tls = true;
        s.allowed_hosts = vec!["*".into()];
    })
    .await;
    let mut admin = app.admin().await;
    app.user(false).await;
    let base = "https://siphon.example.com:8443";
    let list = format!("{base}/api/v1/users?page_size=1");
    let (status, v) = admin.get(&list).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let next = v["next"].as_str().unwrap();
    assert!(next.starts_with(&format!("{base}/api/")), "{next}");

    let logout = format!("{base}{LOGOUT}");
    let other = [("origin", "https://evil.example.com")];
    let refused = form(&mut admin, &logout, &other).await;
    assert_eq!(refused, StatusCode::FORBIDDEN);
    let own = [("origin", base)];
    assert_eq!(
        form(&mut admin, &logout, &own).await,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn forms_arrive_through_a_proxy_that_says_the_name() {
    let app = TestApp::with(|s| {
        s.use_x_forwarded_host = true;
        s.allowed_hosts = vec!["*".into()];
    })
    .await;
    let mut client = app.client();
    client.get("/api/public/utils/settings").await;
    let mut headers = vec![
        ("host", "siphon:8100"),
        ("x-forwarded-host", "siphon.example.com"),
        ("origin", "https://siphon.example.com"),
    ];
    assert_eq!(
        form(&mut client, LOGOUT, &headers).await,
        StatusCode::NO_CONTENT
    );
    headers[2].1 = "https://siphon:8100";
    let refused = form(&mut client, LOGOUT, &headers).await;
    assert_eq!(refused, StatusCode::FORBIDDEN);

    // Without the setting, anybody could have written it.
    let app = TestApp::with(|s| s.allowed_hosts = vec!["*".into()]).await;
    let mut client = app.client();
    client.get("/api/public/utils/settings").await;
    let refused = form(&mut client, LOGOUT, &headers[..2]).await;
    assert_eq!(refused, StatusCode::NO_CONTENT, "no origin");
    headers[2].1 = "https://siphon.example.com";
    let refused = form(&mut client, LOGOUT, &headers).await;
    assert_eq!(refused, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn browsers_keep_files_that_did_not_change() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join("static/assets")).unwrap();
    for file in ["static/logo.svg", "static/assets/index-1a2b.js"] {
        std::fs::write(folder.path().join(file), "x").unwrap();
    }
    let app = TestApp::with(|s| {
        s.frontend_dir = folder.path().into();
        s.debug = false;
    })
    .await;
    let mut client = app.client();
    for (path, kept) in [
        ("/static/logo.svg", "public, max-age=60"),
        (
            "/static/assets/index-1a2b.js",
            "public, max-age=604800, immutable",
        ),
    ] {
        let (status, _, headers) = client.send(Method::GET, path, vec![], &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CACHE_CONTROL], kept);
        let since = headers[header::LAST_MODIFIED].to_str().unwrap();
        let again = [("if-modified-since", since)];
        let (status, _, headers) = client.send(Method::GET, path, vec![], &again).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!(headers[header::CACHE_CONTROL], kept, "{path}");
    }
    let (_, v) = client
        .post("/api/v1/auth/login", json!({"username": "x"}))
        .await;
    assert!(v.is_object());
}
