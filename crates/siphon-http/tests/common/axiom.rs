//! AXIOM as SIPHON sees it: requests that somebody makes in the tab, signed by AXIOM.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::Utc;
use hmac::{Hmac, Mac};
use http::{Method, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use siphon_core::configuration::ConfigurationService;
use uuid::Uuid;

use crate::common::{Client, Member, TestApp};

pub const PLUGIN: &str = "b6d1f0a4-7c1e-4e0f-9a53-2e8d3c5f7a10";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A request on its way.
#[derive(Clone, Debug)]
pub struct Sent {
    pub method: Method,
    /// Below the address of the plugin, with percent encoding.
    pub path: String,
    pub query: String,
    pub body: Vec<u8>,
    pub headers: Vec<(&'static str, String)>,
}

impl Sent {
    pub fn header(&mut self, name: &str) -> &mut String {
        let mut all = self.headers.iter_mut();
        &mut all.find(|(n, _)| *n == name).unwrap().1
    }

    pub fn without(mut self, name: &str) -> Self {
        self.headers.retain(|(n, _)| *n != name);
        self
    }
}

/// Somebody who is signed in there.
#[derive(Clone)]
pub struct Axiom {
    pub client: Client,
    pub key: String,
    pub user: Uuid,
    pub username: String,
}

impl Axiom {
    /// Gives SIPHON the key of a new AXIOM.
    pub async fn new(app: &TestApp) -> Self {
        let key = siphon_crypto::hash::random_hex(32);
        let Value::Object(change) = json!({"AXIOM_PLUGIN_SECRET": key}) else {
            unreachable!()
        };
        let saved = ConfigurationService::update(&app.ctx, change, None).await;
        saved.unwrap();
        Self {
            client: app.client(),
            key,
            user: Uuid::new_v4(),
            username: "k.nowak".into(),
        }
    }

    /// Another user of the same AXIOM.
    pub fn colleague(&self, username: &str) -> Self {
        Self {
            user: Uuid::new_v4(),
            username: username.into(),
            ..self.clone()
        }
    }

    pub fn sign(&self, method: Method, address: &str, body: Vec<u8>) -> Sent {
        self.sign_at(method, address, body, Utc::now().timestamp())
    }

    /// As `sidecar.rs` in AXIOM does it. `address` is the path as somebody would write it, and
    /// the query as it is sent.
    pub fn sign_at(&self, method: Method, address: &str, body: Vec<u8>, at: i64) -> Sent {
        let (path, query) = address.split_once('?').unwrap_or((address, ""));
        let user = json!({
            "id": self.user, "username": self.username, "name": "Kamil Nowak",
            "is_superuser": true, "is_admin": true, "is_project_admin": false, "is_guest": false,
        });
        let user = STANDARD.encode(user.to_string());
        let (at, id) = (at.to_string(), Uuid::new_v4().to_string());
        let sign = |parts: &[&str]| {
            let mut mac = Hmac::<Sha256>::new_from_slice(self.key.as_bytes()).unwrap();
            mac.update(parts.join("\n").as_bytes());
            hex(&mac.finalize().into_bytes())
        };
        let digest = hex(&Sha256::digest(&body));
        let method_name = method.as_str();
        let whole = ["v2", &at, &id, method_name, path, query, &digest, &user];
        let signatures = (sign(&whole), sign(&[&at, &id, method_name, path, &user]));
        let encoded = path.split('/').map(urlencoding::encode);
        Sent {
            path: encoded.collect::<Vec<_>>().join("/"),
            query: query.into(),
            body,
            headers: vec![
                ("x-axiom-plugin", PLUGIN.into()),
                ("x-axiom-timestamp", at),
                ("x-axiom-request-id", id),
                ("x-axiom-user", user),
                ("x-axiom-signature", signatures.1),
                ("x-axiom-signature-v2", signatures.0),
            ],
            method,
        }
    }

    pub async fn send(&mut self, sent: Sent) -> (StatusCode, Vec<u8>) {
        let mut address = format!("/api/axiom{}", sent.path);
        if !sent.query.is_empty() {
            address = format!("{address}?{}", sent.query);
        }
        let headers = sent.headers.iter().map(|(k, v)| (*k, v.as_str()));
        let mut headers: Vec<_> = headers.collect();
        headers.push(("content-type", "application/json"));
        let done = self.client.send(sent.method, &address, sent.body, &headers);
        let (status, body, _) = done.await;
        assert!(self.client.cookies.is_empty(), "{address} sets a cookie");
        (status, body)
    }

    pub async fn ask(
        &mut self,
        method: Method,
        address: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let body = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        let sent = self.sign(method, address, body);
        let (status, body) = self.send(sent).await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    pub async fn get(&mut self, address: &str) -> (StatusCode, Value) {
        self.ask(Method::GET, address, None).await
    }

    pub async fn post(&mut self, address: &str, body: Value) -> (StatusCode, Value) {
        self.ask(Method::POST, address, Some(body)).await
    }

    /// Connects this user with the account of somebody in SIPHON.
    pub async fn connect(&mut self, app: &TestApp, member: &Member) {
        let mut browser = app.confirmed(&member.name, &member.password).await;
        let code = new_code(&mut browser).await;
        let (status, v) = self.post("/connection", json!({"code": code})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
}

/// A code from the page *Security* of SIPHON.
pub async fn new_code(browser: &mut Client) -> String {
    let code = "/api/v1/users/self/axiom/code";
    let (status, v) = browser.post(code, json!({})).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    v["code"].as_str().unwrap().into()
}
