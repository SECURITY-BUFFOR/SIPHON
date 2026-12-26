//! A campaign that has everything it needs, with its mail server, web address and agent.

use std::time::Duration;

use http::StatusCode;
use serde_json::{Value, json};
use siphon_config::Settings;
use siphon_db::sqlx;
use siphon_protocol::identity::SigningKey;
use siphon_protocol::message::{AgentMessage, PROTOCOL, PortReport, Report};
use siphon_protocol::state::Version;
use uuid::Uuid;

use super::mailbox::{Authority, Mailbox, Speaks};
use super::scripted::{Scripted, eventually};
use super::web::Web;
use super::{Client, TestApp};

/// What an agent answers to a valid link without the name of a page.
pub const LEADS_ON: &str =
    "HTTP/1.1 303 See Other\r\nLocation: {path}/test\r\nContent-Length: 0\r\n\r\n";
pub const LEADS_ELSEWHERE: &str = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nHello";

pub fn text(v: &Value) -> String {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}")).into()
}

/// A connection that goes on until this is dropped.
pub struct Connected(tokio::task::JoinHandle<()>);

impl Drop for Connected {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub struct World {
    pub app: TestApp,
    pub server: siphon_http::Running,
    pub mailbox: Mailbox,
    pub web: Web,
    pub company: Uuid,
    pub engagement: Uuid,
    pub agent: Uuid,
    pub key: SigningKey,
    pub connected: Option<Connected>,
    pub operator: Client,
    /// Addresses in the API.
    pub campaign: String,
    pub copy: String,
    pub list: String,
    pub sender: String,
    pub address: String,
}

impl World {
    /// A campaign that has everything.
    pub async fn new() -> Self {
        Self::with(|_| {}).await
    }

    /// On a server whose settings are changed before it starts.
    pub async fn with(change: impl FnOnce(&mut Settings)) -> Self {
        let app = TestApp::with(|s| {
            s.email.timeout = Duration::from_secs(2);
            change(s);
        })
        .await;
        let authority = Authority::new("Acme");
        let mailbox = Mailbox::start(Speaks::Plain, &authority).await;
        let web = Web::start(&authority).await;
        web.answer(LEADS_ON);
        let company = app.company("Acme").await;
        let engagement = app.engagement(company).await;
        let (agent, key) = app.agent("Agent 1").await;
        let address = app.address(engagement, agent, "localhost", web.port).await;
        let operator = app.member(company, &["operator"]).await;
        let server = app.listen().await;
        let mut w = Self {
            app,
            server,
            mailbox,
            web,
            company,
            engagement,
            agent,
            key,
            connected: None,
            operator,
            campaign: String::new(),
            copy: String::new(),
            list: String::new(),
            sender: String::new(),
            address: format!("/api/v1/engagements/{engagement}/addresses/{address}"),
        };
        let of_company = format!("/api/v1/companies/{company}");
        let made = w.app.example(&mut w.operator, company, "Remote work").await;
        let scenario = made["id"].clone();
        let body = json!({
            "name": "Relay", "host": "localhost", "port": w.mailbox.port, "encryption": "none",
            "username": "", "from_name": "IT", "from_address": "it@acme-support.com",
            "per_minute": 30,
        });
        let sender = w.make(&format!("{of_company}/senders"), body).await["id"].clone();
        w.sender = format!("/api/v1/senders/{}", text(&sender));
        let list = w
            .make(&format!("{of_company}/lists"), json!({"name": "Staff"}))
            .await["id"]
            .clone();
        w.list = format!("/api/v1/lists/{}", text(&list));
        w.person(json!({"email": "anna@acme.com", "first_name": "Anna", "last_name": "Kowalska"}))
            .await;
        let url = format!("/api/v1/engagements/{engagement}/campaigns");
        let made = w.make(&url, json!({"scenario": scenario})).await;
        w.campaign = format!("/api/v1/campaigns/{}", text(&made["id"]));
        w.copy = format!("/api/v1/scenarios/{}", text(&made["scenario"]["id"]));
        w.set(json!({"sender": sender, "address": address, "lists": [list]}))
            .await;
        w.sql("UPDATE companies SET support_address = 'help@acme.com'")
            .await;
        w.sql(
            "INSERT INTO certificates (web_address_id, chain, not_after) \
             SELECT id, 'PEM', now() + interval '1 year' FROM web_addresses",
        )
        .await;
        let service = json!({"name": "VPN", "kind": "vpn"});
        let service = w.make(&format!("{of_company}/services"), service).await["id"].clone();
        w.page(1, json!({"service": service})).await;
        w.connect(PROTOCOL, Vec::new()).await;
        w
    }

    pub async fn make(&mut self, url: &str, body: Value) -> Value {
        let (status, v) = self.operator.post(url, body).await;
        assert_eq!(status, StatusCode::CREATED, "{url}: {v}");
        v
    }

    pub async fn sql(&self, change: &str) {
        let done = sqlx::query(change).execute(&self.app.ctx.db.pool).await;
        done.unwrap();
    }

    pub async fn set(&mut self, body: Value) {
        let (status, v) = self.operator.patch(&self.campaign, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }

    pub async fn person(&mut self, body: Value) -> String {
        let url = format!("{}/people", self.list);
        let id = text(&self.make(&url, body).await["id"]);
        format!("{url}/{id}")
    }

    /// Changes a page of the campaign.
    pub async fn page(&mut self, number: usize, change: Value) {
        let (_, copy) = self.operator.get(&self.copy).await;
        let page = &copy["stages"][number];
        let url = format!("{}/stages/{}", self.copy, text(&page["id"]));
        let mut body = change;
        body["version"] = page["version"].clone();
        let (status, v) = self.operator.patch(&url, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }

    /// From now on the page with the password leaves only its ends and its length.
    pub async fn leave_passwords_out(&mut self) {
        let (_, copy) = self.operator.get(&self.copy).await;
        let mut fields = copy["stages"][1]["fields"].clone();
        for f in fields.as_array_mut().unwrap() {
            if f["handling"] == "password" {
                f["handling"] = json!("masked_password");
            }
        }
        self.page(1, json!({"fields": fields})).await;
    }

    pub async fn email(&mut self, change: Value) {
        let url = format!("{}/email", self.copy);
        let mut body = change;
        body["version"] = self.operator.get(&url).await.1["version"].clone();
        let (status, v) = self.operator.put(&url, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }

    pub async fn online(&self) -> bool {
        self.app.ctx.agents.online(self.agent)
    }

    /// Connects the agent, which reports this from now on.
    pub async fn connect(&mut self, protocol: u16, ports: Vec<PortReport>) {
        self.disconnect().await;
        let addr = self.server.addr();
        let mut agent =
            Scripted::connect_as(&self.app, addr, self.agent, &self.key, protocol).await;
        let report = Report {
            applied: Some(Version {
                epoch: i64::MAX,
                counter: i64::MAX,
            }),
            may_serve: vec![self.engagement],
            ports: ports.clone(),
            ..Default::default()
        };
        agent.say(&AgentMessage::Report(report)).await;
        self.connected = Some(Connected(tokio::spawn(async move {
            agent.listen_for(Duration::from_secs(3600)).await;
        })));
        let id = self.agent;
        let expected = json!(ports);
        eventually("the report is there", async || {
            let row = siphon_db::agents::get(&self.app.ctx.db.pool, id).await;
            let report = row.unwrap().unwrap().report;
            self.online().await && report["ports"] == expected
        })
        .await;
    }

    pub async fn disconnect(&mut self) {
        self.connected = None;
        eventually("the agent is away", async || !self.online().await).await;
    }

    /// A started campaign with so many people more, whose emails are all due.
    pub async fn started(more: usize) -> Self {
        Self::ready(more).await.start().await
    }

    pub async fn start(mut self) -> Self {
        self.step("start").await;
        self.backed_up().await;
        self
    }

    /// Encrypting it takes a while when many tests run.
    pub async fn backed_up(&self) {
        for _ in 0..600 {
            if self.number("SELECT count(*) FROM campaigns WHERE backup IS NULL AND started_at IS NOT NULL").await == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("there is no backup");
    }

    pub async fn ready(more: usize) -> Self {
        Self::new().await.with_people(more).await
    }

    pub async fn with_people(mut self, more: usize) -> Self {
        self.set(json!({"schedule": {"days": 0}})).await;
        for n in 1..=more {
            let person = json!({"email": format!("p{n}@acme.com"), "first_name": format!("P{n}"),
                                "last_name": "Nowak"});
            self.person(person).await;
        }
        self.sql("UPDATE senders SET per_minute = 1000").await;
        self
    }

    pub async fn step(&mut self, step: &str) -> Value {
        let url = format!("{}/{step}", self.campaign);
        let (status, v) = self.operator.post(&url, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{step}: {v}");
        v
    }

    pub async fn number(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.app.ctx.db.pool)
            .await
            .unwrap()
    }

    /// The same campaign with all that happened in it, so many days before.
    pub async fn earlier(&self, name: &str, days: i32) -> Uuid {
        let id = Uuid::new_v4();
        let new = |column: &str| format!("md5({column}::text || '{id}')::uuid");
        let (from, event, person) = (self.campaign_id(), new("t.id"), new("t.person_id"));
        let before = |column: &str| format!("'{column}', t.{column} - interval '{days} days'");
        let copies = [
            (
                "campaigns",
                format!("'id', '{id}', 'name', '{name}', {}", before("started_at")),
                format!("t.id = '{from}'"),
            ),
            (
                "scenarios",
                format!("'id', {event}, 'campaign_id', '{id}'"),
                format!("t.campaign_id = '{from}'"),
            ),
            (
                "stages",
                format!("'id', {event}, 'scenario_id', {}", new("t.scenario_id")),
                format!("t.scenario_id IN (SELECT id FROM scenarios WHERE campaign_id = '{from}')"),
            ),
            (
                "participations",
                format!(
                    "'id', {event}, 'campaign_id', '{id}', {}, {}",
                    before("claimed_at"),
                    before("settled_at")
                ),
                format!("t.campaign_id = '{from}'"),
            ),
            (
                "agent_events",
                format!(
                    "'id', {event}, 'campaign_id', '{id}', 'person_id', {person}, \
                 'stage_id', {}, 'number', t.number + 1000000 * {days}, {}",
                    new("t.stage_id"),
                    before("at")
                ),
                format!("t.campaign_id = '{from}'"),
            ),
            (
                "submissions",
                format!(
                    "'id', {event}, 'participation_id', {}, 'stage_id', {}",
                    new("t.participation_id"),
                    new("t.stage_id")
                ),
                format!(
                    "t.participation_id IN (SELECT id FROM participations WHERE campaign_id = '{from}')"
                ),
            ),
            (
                "submission_passwords",
                format!("'submission_id', {}", new("t.submission_id")),
                format!(
                    "t.submission_id IN (SELECT s.id FROM submissions s JOIN participations p \
                     ON p.id = s.participation_id WHERE p.campaign_id = '{from}')"
                ),
            ),
        ];
        for (table, change, which) in copies {
            self.sql(&format!(
            "INSERT INTO {table} SELECT (jsonb_populate_record(t, jsonb_build_object({change}))).* \
             FROM {table} t WHERE {which}"
        ))
        .await;
        }
        id
    }
}
