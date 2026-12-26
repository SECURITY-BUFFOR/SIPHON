//! Visits by programs, from where people came, and links that somebody else opened.

use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::{results, sending};
use siphon_db::sqlx;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod common;
use common::mmdb;
use common::ready::World;
use common::scripted::eventually;
use common::visits::{BROWSER, Did};

const PHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) \
    AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1";

/// A started campaign whose emails all left at that time.
async fn sent_at(time: DateTime<Utc>) -> (World, Uuid, Uuid) {
    let mut w = World::started(1).await;
    let time = time.to_rfc3339();
    w.sql(&format!(
        "UPDATE participations SET sending = 'sent', sent_from = 'it@acme-support.com', \
         claimed_at = '{time}', settled_at = '{time}'"
    ))
    .await;
    let anna = w.everybody().await["anna@acme.com"];
    let page = w.pages().await[0];
    (w, anna, page)
}

impl World {
    async fn delivered(&self, all: &[Did]) {
        self.deliver(all).await;
        results::open_events(&self.app.ctx).await.unwrap();
    }

    async fn mark(&self, did: &Did) -> Option<String> {
        sqlx::query_scalar("SELECT mark FROM agent_events WHERE id = $1")
            .bind(did.id)
            .fetch_one(&self.app.ctx.db.pool)
            .await
            .unwrap()
    }

    async fn origin(&self, did: &Did) -> Value {
        let sealed: Vec<u8> = sqlx::query_scalar("SELECT details FROM agent_events WHERE id = $1")
            .bind(did.id)
            .fetch_one(&self.app.ctx.db.pool)
            .await
            .unwrap();
        self.app.ctx.cipher.dec_json(&sealed).unwrap()
    }
}

#[tokio::test]
async fn a_visit_right_after_the_email_is_marked_until_somebody_moves() {
    let sent = Utc::now() - TimeDelta::minutes(10);
    let (w, anna, page) = sent_at(sent).await;
    let quick = Did {
        at: sent + TimeDelta::seconds(9),
        ..Did::new("visited", anna, page)
    };
    let gateway = Did {
        at: sent + TimeDelta::seconds(2),
        ip: "203.0.113.9".into(),
        ..quick.clone()
    };
    let gateway = Did {
        id: Uuid::new_v4(),
        ..gateway
    };
    let picture = Did {
        id: Uuid::new_v4(),
        kind: "opened",
        stage: w.campaign_id(),
        ..gateway.clone()
    };
    w.delivered(&[quick.clone(), gateway.clone(), picture.clone()])
        .await;
    for did in [&quick, &gateway, &picture] {
        assert_eq!(w.mark(did).await.as_deref(), Some("soon"));
    }
    // It was somebody who is quick; they move a moment later, and that arrives later too.
    let moved = Did {
        at: sent + TimeDelta::seconds(12),
        ..Did::new("active", anna, page)
    };
    w.delivered(std::slice::from_ref(&moved)).await;
    assert_eq!(w.mark(&quick).await, None);
    assert_eq!(w.mark(&moved).await, None);
    assert_eq!(w.mark(&gateway).await.as_deref(), Some("soon"));
}

/// The agent says how late it is on each clock, and SIPHON knows by how much they differ.
#[tokio::test]
async fn a_clock_that_is_wrong_hides_no_program() {
    let sent = Utc::now() - TimeDelta::minutes(10);
    let (w, anna, page) = sent_at(sent).await;
    let second = w.everybody().await["p1@acme.com"];
    for (who, ahead) in [(anna, -45_i64), (second, 45)] {
        w.sql(&format!(
            "UPDATE agents SET clock_offset_ms = {}",
            ahead * 1000
        ))
        .await;
        let after = |seconds: i64| Did {
            at: sent + TimeDelta::seconds(seconds + ahead),
            ip: format!("203.0.113.{}", 100 + seconds),
            ..Did::new("visited", who, page)
        };
        let (gateway, person) = (after(2), after(50));
        w.delivered(&[gateway.clone(), person.clone()]).await;
        assert_eq!(w.mark(&gateway).await.as_deref(), Some("soon"), "{ahead}");
        assert_eq!(w.mark(&person).await, None, "{ahead}");
    }
    // Nobody can open a link before it was sent: then the clocks differ a little.
    w.sql("UPDATE agents SET clock_offset_ms = 0").await;
    let before = Did {
        at: sent - TimeDelta::seconds(3),
        ip: "192.0.2.7".into(),
        ..Did::new("visited", anna, page)
    };
    w.delivered(std::slice::from_ref(&before)).await;
    assert_eq!(w.mark(&before).await.as_deref(), Some("soon"));
}

#[tokio::test]
async fn an_email_that_is_sent_again_makes_no_program_a_person() {
    let sent = Utc::now() - TimeDelta::hours(1);
    let (mut w, anna, page) = sent_at(sent).await;
    w.sql("UPDATE participations SET sending = 'unclear', sent_from = NULL")
        .await;
    let at = |at, ip: &str| Did {
        at,
        ip: ip.into(),
        ..Did::new("visited", anna, page)
    };
    let first = at(sent + TimeDelta::seconds(2), "203.0.113.9");
    w.delivered(std::slice::from_ref(&first)).await;
    assert_eq!(w.mark(&first).await.as_deref(), Some("soon"));

    let url = format!("/api/v1/participations/{anna}/send_again");
    let (status, v) = w.operator.post(&url, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let end = CancellationToken::new();
    let sending = tokio::spawn(sending::run(w.app.ctx.clone(), end.clone()));
    eventually("it leaves again", async || {
        w.number("SELECT count(*) FROM participations WHERE sending = 'sent'")
            .await
            == 1
    })
    .await;
    end.cancel();
    sending.await.unwrap();
    let again = at(Utc::now() + TimeDelta::seconds(1), "203.0.113.10");
    w.delivered(std::slice::from_ref(&again)).await;
    for did in [&first, &again] {
        assert_eq!(w.mark(did).await.as_deref(), Some("soon"));
    }
}

#[tokio::test]
async fn programs_and_passed_on_links_are_marked() {
    let sent = Utc::now() - TimeDelta::hours(3);
    let (w, anna, page) = sent_at(sent).await;
    let later = |minutes, kind, person, ip: &str, program: &str| Did {
        at: sent + TimeDelta::minutes(minutes),
        ip: ip.into(),
        program: program.into(),
        ..Did::new(kind, person, page)
    };
    let first = later(10, "visited", anna, "198.51.100.7", BROWSER);
    let tool = later(11, "visited", anna, "192.0.2.1", "curl/8.23.0");
    let head = Did {
        head: true,
        ..later(12, "visited", anna, "192.0.2.2", BROWSER)
    };
    let colleague = later(30, "visited", anna, "203.0.113.9", PHONE);
    // The same phone on the link of somebody else is just that person.
    let second = w.everybody().await["p1@acme.com"];
    let other = later(30, "visited", second, "203.0.113.9", PHONE);
    let all = [first, tool, head, colleague, other];
    w.delivered(&all).await;
    let mut marks = Vec::new();
    for did in &all {
        marks.push(w.mark(did).await);
    }
    let marks: Vec<_> = marks.iter().map(|m| m.as_deref().unwrap_or("")).collect();
    assert_eq!(marks, ["", "program", "head", "passed_on", ""]);
}

#[tokio::test]
async fn the_country_of_a_visit_is_noted() {
    let (mut w, anna, page) = sent_at(Utc::now() - TimeDelta::hours(1)).await;
    let data = mmdb::countries("Test", &[("198.51.100.0/24", Some("PL"))]);
    let mut admin = w.app.admin().await;
    let url = "/api/v1/utils/countries";
    let (status, v) = admin.put_file(url, "countries.mmdb", &data).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let here = Did::new("visited", anna, page);
    let elsewhere = Did {
        ip: "203.0.113.9".into(),
        ..Did::new("visited", anna, page)
    };
    w.delivered(&[here.clone(), elsewhere.clone()]).await;
    assert_eq!(w.origin(&here).await["country"], "PL");
    assert_eq!(w.origin(&elsewhere).await["country"], Value::Null);

    // Without country data the visits still count.
    w.app.ctx.countries = Arc::default();
    std::fs::remove_dir_all(&w.app.ctx.settings.media_root).unwrap();
    let without = Did::new("visited", anna, page);
    w.delivered(std::slice::from_ref(&without)).await;
    assert_eq!(w.origin(&without).await["country"], Value::Null);
}

/// Anybody with a link can open it as often as they like.
#[tokio::test]
async fn many_visits_with_one_link_hold_up_nobody() {
    let sent = Utc::now() - TimeDelta::hours(3);
    let (w, anna, page) = sent_at(sent).await;
    let visit = |n: i64| Did {
        at: sent + TimeDelta::seconds(60 + n),
        ip: format!("10.0.{}.{}", n / 250, n % 250),
        ..Did::new("visited", anna, page)
    };
    let all: Vec<Did> = (0..3000).map(visit).collect();
    w.deliver(&all).await;
    let start = std::time::Instant::now();
    assert_eq!(results::open_events(&w.app.ctx).await.unwrap(), 3000);
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}
