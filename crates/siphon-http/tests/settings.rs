//! Changes of settings: all of a request or nothing, and in every program that runs.

use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::AppContext;
use siphon_db::sqlx;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::watch;

mod common;
use common::scripted::eventually;
use common::*;

const SETTINGS: &str = "/api/v1/utils/configuration";
const FIRST: &str = "FORGOT_PASSWORD_ENABLED";
const SECOND: &str = "REMOTE_USER_AUTH_ENABLED";

/// As much of Redis as the program needs. It answers a subscription only while `open` says so.
async fn redis(open: watch::Receiver<bool>, asked: watch::Sender<bool>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut tcp, _) = listener.accept().await.unwrap();
            let (mut open, asked) = (open.clone(), asked.clone());
            tokio::spawn(async move {
                let (read, mut write) = tcp.split();
                let mut read = BufReader::new(read);
                while let Some(command) = command(&mut read).await {
                    let answer = match command[0].to_uppercase().as_str() {
                        "SUBSCRIBE" => {
                            asked.send_replace(true);
                            open.wait_for(|open| *open).await.unwrap();
                            let name = &command[1];
                            let length = name.len();
                            format!("*3\r\n$9\r\nsubscribe\r\n${length}\r\n{name}\r\n:1\r\n")
                        }
                        "PUBLISH" => ":1\r\n".into(),
                        "PING" => "+PONG\r\n".into(),
                        _ => "+OK\r\n".into(),
                    };
                    write.write_all(answer.as_bytes()).await.unwrap();
                }
            });
        }
    });
    format!("redis://{address}")
}

/// The words of the next command, or `None` after the last one.
async fn command(read: &mut (impl AsyncBufReadExt + Unpin)) -> Option<Vec<String>> {
    let number = async |read: &mut _| -> Option<usize> {
        let mut line = String::new();
        AsyncBufReadExt::read_line(read, &mut line).await.ok()?;
        line.get(1..)?.trim().parse().ok()
    };
    let mut words = Vec::new();
    for _ in 0..number(read).await? {
        let mut word = vec![0; number(read).await? + 2];
        read.read_exact(&mut word).await.ok()?;
        word.truncate(word.len() - 2);
        words.push(String::from_utf8(word).unwrap());
    }
    Some(words)
}

/// Stores a value as another program does it.
async fn stored_elsewhere(ctx: &AppContext, id: &str, value: Value) {
    let sealed = ctx.cipher.enc_json(&value).unwrap();
    sqlx::query("INSERT INTO config_values (id, value) VALUES ($1, $2)")
        .bind(id)
        .bind(sealed)
        .execute(&ctx.db.pool)
        .await
        .unwrap();
}

/// Nobody repeats what was announced while a program was not listening.
#[tokio::test]
async fn a_change_is_not_lost_while_nobody_listens() {
    let (open, is_open) = watch::channel(false);
    let (asks, mut asked) = watch::channel(false);
    let url = redis(is_open, asks).await;
    let app = TestApp::with(|s| s.redis_url = Some(url)).await;
    asked.wait_for(|asked| *asked).await.unwrap();
    assert!(!app.ctx.config.get_bool(FIRST));
    stored_elsewhere(&app.ctx, FIRST, json!(true)).await;
    open.send_replace(true);
    eventually("the program knows it", async || {
        app.ctx.config.get_bool(FIRST)
    })
    .await;
}

#[tokio::test]
async fn settings_change_together_and_with_their_entry_or_not_at_all() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let both = json!({FIRST: true, SECOND: true});
    for (table, fine) in [
        ("config_values", format!("id <> '{FIRST}'")),
        ("config_values", format!("id <> '{SECOND}'")),
        ("audit_log", "event <> 'settings.changed'".to_string()),
    ] {
        let pool = &app.ctx.db.pool;
        let broken = format!("ALTER TABLE {table} ADD CONSTRAINT broken CHECK ({fine})");
        sqlx::query(&broken).execute(pool).await.unwrap();
        let (status, v) = admin.post(SETTINGS, both.clone()).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{fine}: {v}");
        let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM config_values")
            .fetch_one(pool)
            .await
            .unwrap();
        let (_, now) = admin.get(SETTINGS).await;
        assert_eq!(
            (stored, &now[FIRST], &now[SECOND]),
            (0, &json!(false), &json!(false)),
            "{fine}"
        );
        let mended = format!("ALTER TABLE {table} DROP CONSTRAINT broken");
        sqlx::query(&mended).execute(pool).await.unwrap();
    }
    let (status, now) = admin.post(SETTINGS, both).await;
    assert_eq!(status, StatusCode::OK, "{now}");
    assert_eq!((&now[FIRST], &now[SECOND]), (&json!(true), &json!(true)));
}
