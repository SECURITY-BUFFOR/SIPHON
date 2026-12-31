//! Shared helpers for the end-to-end tests: a whole server per test, with its own database,
//! folders and encryption keys.
#![allow(dead_code)]

pub mod mailbox;
pub mod mmdb;
pub mod ready;
pub mod scripted;
pub mod sent;
pub mod visits;
pub mod web;

use std::collections::HashMap;
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::body::Body;
use chrono::{Days, Utc};
use http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use siphon_config::Settings;
use siphon_core::access::{self, Caller, CompanyRole};
use siphon_core::password::hash_async;
use siphon_core::users::{CreateUserInput, UserService};
use siphon_core::{AppContext, agents, companies, engagements, web_addresses};
use siphon_db::Db;
use siphon_db::users::UserRow;
use siphon_protocol::identity::SigningKey;
use siphon_protocol::message::Enrollment;
use tower::{Layer, ServiceExt};
use tower_http::normalize_path::{NormalizePath, NormalizePathLayer};
use uuid::Uuid;

pub const TEST_BACKUP_KEY: &str = "test-backup-key-0123456789abcdef0123456789abcdef";

/// The content of the authorization file of [`TestApp::engagement`].
pub const TEST_AUTHORIZATION: &[u8] = b"%PDF-1.7 signed by Anna Kowalska";

/// A port that nobody uses. The system gives connections their ports from 32768 on, so none of
/// them takes it before the test does.
pub fn free_port() -> u16 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    loop {
        // Programs that run beside this one begin elsewhere.
        let number = std::process::id() * 256 + NEXT.fetch_add(1, Ordering::Relaxed);
        let port = 10_000 + (number % 20_000) as u16;
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

pub struct TestApp {
    pub ctx: AppContext,
    /// Uploads and backups; removed with the test.
    dir: tempfile::TempDir,
}

impl TestApp {
    pub async fn new() -> Self {
        Self::with(|_| {}).await
    }

    /// A server whose settings are changed before it starts.
    pub async fn with(change: impl FnOnce(&mut Settings)) -> Self {
        Self::build(i64::MAX, change).await
    }

    /// A new server that can read what `other` stored.
    pub async fn with_keys_of(other: &TestApp) -> Self {
        let keys = other.ctx.settings.encryption_keys_json.clone();
        Self::with(|s| s.encryption_keys_json = keys).await
    }

    /// A server as it was right after this migration.
    pub async fn at_version(version: i64) -> Self {
        Self::build(version, |_| {}).await
    }

    async fn build(version: i64, change: impl FnOnce(&mut Settings)) -> Self {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_test_writer()
            .try_init();
        let url = siphon_db::testing::fresh_database_url().await;
        let dir = tempfile::tempdir().unwrap();
        let key = siphon_crypto::EncryptionKey::generate("test-key");
        let mut settings = Settings::from_env().unwrap();
        settings.database_url = url.clone();
        settings.database_pool_max = 5;
        settings.secret_key = siphon_crypto::hash::random_hex(32);
        settings.encryption_keys_json = Some(json!([key.to_config_json()]).to_string());
        settings.default_encryption_key_id = Some("test-key".into());
        settings.encryption_plaintext_fallback = false;
        settings.redis_url = None;
        settings.configured_url = Some("https://localhost:9".into());
        settings.media_root = dir.path().join("files");
        settings.backup_dir = dir.path().join("backups");
        settings.backup_key = Some(TEST_BACKUP_KEY.into());
        settings.update_check_url = None;
        change(&mut settings);
        let db = Db::connect(&url, 1).await.unwrap();
        db.migrate_to(version).await.unwrap();
        db.pool.close().await;
        let ctx = AppContext::init(settings).await.unwrap();
        Self { ctx, dir }
    }

    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// A browser that is not signed in.
    pub fn client(&self) -> Client {
        Client {
            app: NormalizePathLayer::trim_trailing_slash()
                .layer(siphon_http::build_router(self.ctx.clone())),
            cookies: HashMap::new(),
            bearer: None,
        }
    }

    /// A new account; returns user name and password.
    pub async fn user(&self, superuser: bool) -> (String, String) {
        let username = format!("user-{}", siphon_crypto::hash::random_hex(6));
        let password = format!("Pw-{}-xyz!", siphon_crypto::hash::random_hex(8));
        UserService::create(
            &self.ctx,
            CreateUserInput {
                username: username.clone(),
                password: Some(password.clone()),
                is_active: true,
                is_superuser: superuser,
                can_login_local: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        (username, password)
    }

    /// A new account in a database of any version: today's code expects columns that an old one
    /// does not have.
    pub async fn stored_user(&self, superuser: bool, password: Option<&str>) -> UserRow {
        let hash = match password {
            Some(password) => Some(hash_async(password.into()).await.unwrap()),
            None => None,
        };
        let user = UserRow {
            id: Uuid::new_v4(),
            created: Utc::now(),
            updated: Utc::now(),
            username: format!("user-{}", siphon_crypto::hash::random_hex(6)),
            password_hash: hash,
            password_changed: None,
            email: None,
            title_before: None,
            first_name: None,
            middle_name: None,
            last_name: None,
            title_after: None,
            phone: None,
            mobile: None,
            color: "#64b5f6".into(),
            is_active: true,
            is_superuser: superuser,
            is_library_editor: false,
            is_manager: false,
            must_change_password: false,
            local_login_allowed: true,
            last_login: None,
            mfa_failures: 0,
            has_mfa: false,
            has_factor: false,
            has_identity: false,
        };
        siphon_db::sqlx::query(
            "INSERT INTO users (id, username, password_hash, is_superuser) VALUES ($1, $2, $3, $4)",
        )
        .bind(user.id)
        .bind(&user.username)
        .bind(&user.password_hash)
        .bind(user.is_superuser)
        .execute(&self.ctx.db.pool)
        .await
        .unwrap();
        user
    }

    /// The account behind [`Self::company`] and similar helpers.
    async fn helper(&self) -> Caller {
        Caller::new(self.stored_user(true, None).await.into(), true)
    }

    /// A new company in the time zone Europe/Warsaw.
    pub async fn company(&self, name: &str) -> Uuid {
        let body = object(json!({"name": name, "time_zone": "Europe/Warsaw"}));
        companies::create(&self.ctx, &self.helper().await, body)
            .await
            .unwrap()
            .company
            .id
    }

    /// A complete engagement for acme.com that is running today.
    pub async fn engagement(&self, company: Uuid) -> Uuid {
        let mut access = access::company(&self.ctx, &self.helper().await, company)
            .await
            .unwrap();
        access.roles.insert(CompanyRole::Operator);
        let e = engagements::create(&self.ctx, &access, object(json!({"name": "Spring test"})))
            .await
            .unwrap();
        let contacts = json!({
            "approver": {"name": "Anna Kowalska", "role": "CISO", "contact": "anna@acme.com"},
            "emergency_contact": {"name": "Service desk", "contact": "+48 22 000 00 00"},
        });
        let e = engagements::update(&self.ctx, &access, &e, object(contacts))
            .await
            .unwrap();
        let today = Utc::now().date_naive();
        let scope = json!({
            "domains": ["acme.com"],
            "starts_on": today - Days::new(2),
            "ends_on": today + Days::new(30),
        });
        let e = engagements::set_scope(&self.ctx, &access, &e, object(scope))
            .await
            .unwrap();
        engagements::add_authorization(&self.ctx, &access, &e, "signed.pdf", TEST_AUTHORIZATION)
            .await
            .unwrap();
        e.id
    }

    /// An agent for all companies that was set up a moment ago, and its key.
    pub async fn agent(&self, name: &str) -> (Uuid, SigningKey) {
        let body = object(json!({"name": name}));
        let made = agents::create(&self.ctx, &self.helper().await, body)
            .await
            .unwrap();
        let key = SigningKey::generate();
        let enrollment = Enrollment {
            code: code_in(&made.setup.command).into(),
            public_key: key.public(),
            version: "test".into(),
        };
        let enrolled = agents::enroll(&self.ctx, "192.0.2.10", enrollment)
            .await
            .unwrap();
        assert_eq!(enrolled.agent, made.agent.id);
        (made.agent.id, key)
    }

    /// The server on a free port of this machine.
    pub async fn listen(&self) -> siphon_http::Running {
        let any_port = "127.0.0.1:0".parse().unwrap();
        siphon_http::start(self.ctx.clone(), any_port)
            .await
            .unwrap()
    }

    /// An address whose certificate comes from SIPHON, as all did until operators brought their own.
    pub async fn make_old(&self, address: Uuid) {
        let sql = "UPDATE web_addresses SET certificate = 'local' WHERE id = $1";
        let done = siphon_db::sqlx::query(sql)
            .bind(address)
            .execute(&self.ctx.db.pool);
        assert_eq!(done.await.unwrap().rows_affected(), 1);
        self.ctx.agents.changed();
    }

    /// A web address that needs nothing more.
    pub async fn address(&self, engagement: Uuid, agent: Uuid, host: &str, port: u16) -> Uuid {
        let caller = self.helper().await;
        let (e, mut access) = engagements::get(&self.ctx, &caller, engagement)
            .await
            .unwrap();
        access.roles.insert(CompanyRole::Operator);
        let body = object(json!({"agent": agent, "host": host, "port": port}));
        let made = web_addresses::create(&self.ctx, &access, &e, body).await;
        let id = made.unwrap().id;
        self.make_old(id).await;
        id
    }

    /// A web address as the server knows it.
    pub async fn web_address(&self, engagement: Uuid, id: Uuid) -> web_addresses::WebAddress {
        let caller = self.helper().await;
        let (e, _) = engagements::get(&self.ctx, &caller, engagement)
            .await
            .unwrap();
        web_addresses::get(&self.ctx, &e, id).await.unwrap()
    }

    /// The example of the library as a scenario of the company; its services are not chosen.
    pub async fn example(&self, operator: &mut Client, company: Uuid, name: &str) -> Value {
        siphon_core::library::begin(&self.ctx).await.unwrap();
        let (_, list) = operator.get("/api/v1/library").await;
        let entry = format!("/api/v1/scenarios/{}", list[0]["id"].as_str().unwrap());
        let (_, now) = operator.get(&entry).await;
        let pages = now["stages"].as_array().unwrap().iter();
        let asks = pages.filter(|p| !p["service_kind"].is_null());
        let services: serde_json::Map<String, Value> = asks
            .map(|p| (p["id"].as_str().unwrap().into(), Value::Null))
            .collect();
        let body = json!({"company": company, "name": name, "services": services});
        let (status, s) = operator.post(&format!("{entry}/copy"), body).await;
        assert_eq!(status, StatusCode::CREATED, "{s}");
        s
    }

    /// Signed in as a new account with these roles in the company.
    pub async fn member(&self, company: Uuid, roles: &[&str]) -> Client {
        self.member_without_mfa(company, roles).await.client
    }

    /// A new user with these roles in a company who signed in with a second factor a moment ago.
    pub async fn member_with_mfa(&self, company: Uuid, roles: &[&str]) -> Member {
        let mut member = self.member_without_mfa(company, roles).await;
        self.add_totp(member.id).await;
        member.client = self.client();
        member.sign_in(0).await;
        member
    }

    pub async fn member_without_mfa(&self, company: Uuid, roles: &[&str]) -> Member {
        let (name, password) = self.user(false).await;
        let user = UserService::by_username(&self.ctx, &name).await;
        let id = user.unwrap().unwrap().id;
        let access = access::company(&self.ctx, &self.helper().await, company)
            .await
            .unwrap();
        let roles = object(json!({"roles": roles}));
        companies::set_roles(&self.ctx, &access, id, roles)
            .await
            .unwrap();
        Member {
            client: self.sign_in(&name, &password).await,
            id,
            name,
            password,
        }
    }

    /// Gives the account a second factor.
    pub async fn add_totp(&self, user: Uuid) {
        let secret = json!({"secret": TOTP_SECRET});
        let sealed = self.ctx.cipher.enc_json(&secret).unwrap();
        siphon_db::mfa::insert(&self.ctx.db.pool, user, "totp", "Phone", true, &sealed)
            .await
            .unwrap();
    }

    /// The number that grows with every restore.
    pub async fn epoch(&self) -> i64 {
        siphon_db::sqlx::query_scalar("SELECT epoch FROM instance")
            .fetch_one(&self.ctx.db.pool)
            .await
            .unwrap()
    }

    /// How many files the storage folder holds.
    pub fn files_on_disk(&self) -> usize {
        let folders = std::fs::read_dir(&self.ctx.settings.media_root).unwrap();
        folders
            .map(|f| std::fs::read_dir(f.unwrap().path()).unwrap().count())
            .sum()
    }

    /// Uploaded files; the database and the storage folder must agree.
    pub async fn stored_file_count(&self) -> usize {
        let rows: i64 = siphon_db::sqlx::query_scalar("SELECT count(*) FROM stored_files")
            .fetch_one(&self.ctx.db.pool)
            .await
            .unwrap();
        assert_eq!(rows as usize, self.files_on_disk());
        rows as usize
    }

    pub async fn sign_in(&self, name: &str, password: &str) -> Client {
        let mut c = self.client();
        c.enter_password(name, password).await;
        c
    }

    /// Signed in and confirmed the identity a moment ago (a second sign-in in the session).
    pub async fn confirmed(&self, name: &str, password: &str) -> Client {
        let mut c = self.sign_in(name, password).await;
        c.enter_password(name, password).await;
        c
    }

    /// A new administrator with admin mode on.
    pub async fn admin(&self) -> Client {
        let (name, password) = self.user(true).await;
        let mut c = self.confirmed(&name, &password).await;
        let (status, body) = c.post("/api/v1/users/self/admin/enable", json!({})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        c
    }
}

const TOTP_SECRET: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";

/// The code of the second factor that tests use, so many times half a minute from now. Each works
/// once, and only after those before it.
pub fn code(later: u64) -> String {
    let secret = totp_rs::Secret::Encoded(TOTP_SECRET.into());
    let totp = totp_rs::TOTP::new_unchecked(
        totp_rs::Algorithm::SHA1,
        6,
        1,
        30,
        secret.to_bytes().unwrap(),
        None,
        String::new(),
    );
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    totp.generate(now + 30 * later)
}

/// A user with everything it takes to sign in again.
pub struct Member {
    pub client: Client,
    pub id: Uuid,
    pub name: String,
    pub password: String,
}

impl Member {
    /// With the password and [`code`]`(later)`.
    pub async fn sign_in(&mut self, later: u64) {
        let body = json!({"username": self.name, "password": self.password});
        let (_, asked) = self.client.post("/api/v1/auth/login", body).await;
        assert_eq!(asked["status"], "mfa-required", "{asked}");
        let body = json!({"id": asked["mfa"][0]["id"], "code": code(later)});
        let (status, v) = self.client.post("/api/v1/auth/login/code", body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(v["status"], "success", "{v}");
    }
}

#[derive(Clone)]
pub struct Client {
    app: NormalizePath<axum::Router>,
    pub cookies: HashMap<String, String>,
    pub bearer: Option<String>,
}

impl Client {
    async fn enter_password(&mut self, name: &str, password: &str) {
        let (status, body) = self
            .post(
                "/api/v1/auth/login",
                json!({"username": name, "password": password}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    /// Sends a request with the cookies kept so far and keeps the new ones.
    pub async fn send(
        &mut self,
        method: Method,
        path: &str,
        body: Vec<u8>,
        extra: &[(&str, &str)],
    ) -> (StatusCode, Vec<u8>, HeaderMap) {
        let mut req = Request::builder().method(method).uri(path);
        if !self.cookies.is_empty() {
            let cookies: Vec<String> = self
                .cookies
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            req = req.header(header::COOKIE, cookies.join("; "));
        }
        if let Some(b) = &self.bearer {
            req = req.header(header::AUTHORIZATION, format!("Bearer {b}"));
        }
        for (k, v) in extra {
            req = req.header(*k, *v);
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        for sc in headers.get_all(header::SET_COOKIE) {
            let c = cookie::Cookie::parse(sc.to_str().unwrap().to_string()).unwrap();
            if c.value().is_empty() {
                self.cookies.remove(c.name());
            } else {
                self.cookies
                    .insert(c.name().to_string(), c.value().to_string());
            }
        }
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec(), headers)
    }

    /// [`Self::send`] with a JSON body and a JSON answer (text when it is not JSON).
    pub async fn call(
        &mut self,
        method: Method,
        path: &str,
        body: Option<Value>,
        extra: &[(&str, &str)],
    ) -> (StatusCode, Value, HeaderMap) {
        let mut all = extra.to_vec();
        if body.is_some() {
            all.push(("content-type", "application/json"));
        }
        let bytes = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        let (status, bytes, headers) = self.send(method, path, bytes, &all).await;
        (status, to_json(&bytes), headers)
    }

    pub async fn get(&mut self, path: &str) -> (StatusCode, Value) {
        let (s, v, _) = self.call(Method::GET, path, None, &[]).await;
        (s, v)
    }

    pub async fn download(&mut self, path: &str) -> Vec<u8> {
        let (status, bytes, _) = self.send(Method::GET, path, vec![], &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        bytes
    }

    /// POST with a JSON body, for answers that are files.
    pub async fn post_for_file(
        &mut self,
        path: &str,
        body: Value,
    ) -> (StatusCode, Vec<u8>, HeaderMap) {
        let json = [("content-type", "application/json")];
        let body = body.to_string().into_bytes();
        self.send(Method::POST, path, body, &json).await
    }

    pub async fn delete(&mut self, path: &str) -> (StatusCode, Value) {
        let (s, v, _) = self.call(Method::DELETE, path, None, &[]).await;
        (s, v)
    }

    /// DELETE with a JSON body.
    pub async fn delete_with(&mut self, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, v, _) = self.call(Method::DELETE, path, Some(body), &[]).await;
        (s, v)
    }

    pub async fn post(&mut self, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, v, _) = self.call(Method::POST, path, Some(body), &[]).await;
        (s, v)
    }

    pub async fn put(&mut self, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, v, _) = self.call(Method::PUT, path, Some(body), &[]).await;
        (s, v)
    }

    pub async fn patch(&mut self, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, v, _) = self.call(Method::PATCH, path, Some(body), &[]).await;
        (s, v)
    }

    /// Posts one file as a form, with the CSRF token as the web app sends it.
    pub async fn upload(
        &mut self,
        path: &str,
        field: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> (StatusCode, Value) {
        self.upload_with(path, field, file_name, bytes, &[]).await
    }

    /// [`Self::upload`] with extra request headers.
    pub async fn upload_with(
        &mut self,
        path: &str,
        field: &str,
        file_name: &str,
        bytes: &[u8],
        extra: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        self.send_file(Method::POST, path, field, file_name, bytes, extra)
            .await
    }

    /// Replaces a file: like [`Self::upload`] in the field `file`, with PUT.
    pub async fn put_file(
        &mut self,
        path: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> (StatusCode, Value) {
        self.send_file(Method::PUT, path, "file", file_name, bytes, &[])
            .await
    }

    /// Several named files as one form, with PUT: `(field, file name, content)`.
    pub async fn put_files(
        &mut self,
        path: &str,
        files: &[(&str, &str, &[u8])],
    ) -> (StatusCode, Value) {
        self.send_files(Method::PUT, path, files, &[]).await
    }

    /// The same with POST.
    pub async fn post_files(
        &mut self,
        path: &str,
        files: &[(&str, &str, &[u8])],
    ) -> (StatusCode, Value) {
        self.send_files(Method::POST, path, files, &[]).await
    }

    async fn send_file(
        &mut self,
        method: Method,
        path: &str,
        field: &str,
        file_name: &str,
        bytes: &[u8],
        extra: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let files = [(field, file_name, bytes)];
        self.send_files(method, path, &files, extra).await
    }

    async fn send_files(
        &mut self,
        method: Method,
        path: &str,
        files: &[(&str, &str, &[u8])],
        extra: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let boundary = "siphonboundary7a9c";
        let mut body = Vec::new();
        for (field, file_name, bytes) in files {
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; \
                     filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
                )
                .as_bytes(),
            );
            body.extend_from_slice(bytes);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        let content_type = format!("multipart/form-data; boundary={boundary}");
        let token = self.cookies.get("siphon_csrf").cloned();
        let mut all = extra.to_vec();
        all.push(("content-type", &content_type));
        if let Some(t) = &token {
            all.push(("x-csrftoken", t));
        }
        let (status, bytes, _) = self.send(method, path, body, &all).await;
        (status, to_json(&bytes))
    }
}

/// The code in a setup command: what follows the server's address.
pub fn code_in(command: &str) -> &str {
    let mut words = command.split_whitespace();
    words.find(|w| *w == "--").unwrap();
    words.nth(1).unwrap()
}

fn object(v: Value) -> serde_json::Map<String, Value> {
    match v {
        Value::Object(m) => m,
        other => panic!("not an object: {other}"),
    }
}

fn to_json(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(bytes).into()))
}
