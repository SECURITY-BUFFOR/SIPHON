//! The WebSocket that every agent keeps open to the server.

use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use chrono::Utc;
use siphon_core::agents::hub::Timing;
use siphon_core::agents::session::{Answer, Session};
use siphon_core::{ApiError, AppContext};
use siphon_protocol::identity::Nonce;
use siphon_protocol::message::{MAX_MESSAGE, ServerMessage};
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout};

use crate::extract::ClientAddr;

/// The agent must take a message, however large, in this time.
const SENDING: Duration = Duration::from_secs(120);
const GOODBYE: Duration = Duration::from_secs(1);

/// Why a conversation is over.
enum Ended {
    /// The agent is gone, or does not answer.
    Lost,
    Problem(ApiError),
}

impl From<ApiError> for Ended {
    fn from(e: ApiError) -> Self {
        Self::Problem(e)
    }
}

pub async fn connect(
    State(ctx): State<AppContext>,
    ClientAddr(from): ClientAddr,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |mut socket| async move {
            if let Err(Ended::Problem(e)) = talk(&ctx, &from, &mut socket).await {
                tracing::warn!("connection of an agent at {from} ended: {}", e.message());
            }
            let _ = timeout(GOODBYE, socket.send(Message::Close(None))).await;
        })
}

async fn send(socket: &mut WebSocket, message: Message) -> Result<(), Ended> {
    match timeout(SENDING, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) | Err(_) => Err(Ended::Lost),
    }
}

async fn say(socket: &mut WebSocket, message: &ServerMessage) -> Result<(), Ended> {
    let text = serde_json::to_string(message).map_err(ApiError::internal)?;
    send(socket, Message::text(text)).await
}

/// The first message with content.
async fn first(socket: &mut WebSocket) -> Result<String, Ended> {
    loop {
        match socket.recv().await {
            Some(Ok(Message::Text(text))) => return Ok(text.to_string()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return Err(Ended::Lost),
        }
    }
}

async fn talk(ctx: &AppContext, from: &str, socket: &mut WebSocket) -> Result<(), Ended> {
    let timing = ctx.agents.timing();
    let nonce = Nonce::random();
    let time = Utc::now();
    say(socket, &ServerMessage::Challenge { nonce, time }).await?;
    let hello = timeout(timing.greeting, first(socket)).await;
    let hello = hello.map_err(|_| Ended::Lost)??;
    let (mut session, welcome) = match Session::begin(ctx, from, &nonce, &hello).await? {
        Ok(accepted) => accepted,
        Err(reason) => {
            tracing::warn!("agent at {from} refused: {reason}");
            return say(socket, &ServerMessage::Refused { reason }).await;
        }
    };
    let connection = ctx.agents.connect(session.agent());
    let mut heard = Instant::now();
    let result = tokio::select! {
        result = converse(ctx, &mut session, socket, timing, welcome, &mut heard) => result,
        () = connection.ended() => Ok(()),
    };
    drop(connection);
    note_seen(&session, heard).await?;
    result
}

async fn note_seen(session: &Session, heard: Instant) -> Result<(), ApiError> {
    session.seen(Utc::now() - heard.elapsed()).await
}

/// Whether there was anything to tell.
async fn tell_news(session: &mut Session, socket: &mut WebSocket) -> Result<bool, Ended> {
    let news = session.news().await?;
    for message in &news {
        say(socket, message).await?;
    }
    Ok(!news.is_empty())
}

async fn converse(
    ctx: &AppContext,
    session: &mut Session,
    socket: &mut WebSocket,
    timing: Timing,
    welcome: ServerMessage,
    heard: &mut Instant,
) -> Result<(), Ended> {
    // Before the first look, so no change is missed.
    let mut changes = ctx.agents.changes();
    say(socket, &welcome).await?;
    tell_news(session, socket).await?;
    let start = Instant::now();
    let mut look = interval_at(start + timing.look, timing.look);
    let mut ping = interval_at(start + timing.ping, timing.ping);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            message = socket.recv() => {
                let Some(Ok(message)) = message else {
                    return Err(Ended::Lost);
                };
                *heard = Instant::now();
                match message {
                    Message::Text(text) => {
                        let message = serde_json::from_str(&text).map_err(|e| {
                            ApiError::bad_request(format!("it sent something unknown: {e}"))
                        })?;
                        for answer in session.answer(message).await? {
                            match answer {
                                Answer::Message(m) => say(socket, &m).await?,
                                Answer::Blob(data) => {
                                    send(socket, Message::Binary(Bytes::from_owner(data))).await?;
                                    // Whoever takes everything is there, also without a word.
                                    *heard = Instant::now();
                                }
                            }
                            // A stop does not wait for the rest. The agent asks again for what it
                            // still needs.
                            if changes.has_changed().map_err(|_| Ended::Lost)? {
                                changes.mark_unchanged();
                                if tell_news(session, socket).await? {
                                    break;
                                }
                            }
                        }
                    }
                    Message::Binary(_) => {
                        return Err(ApiError::bad_request("it sent something unknown").into());
                    }
                    Message::Ping(_) | Message::Pong(_) => {}
                    Message::Close(_) => return Ok(()),
                }
            }
            changed = changes.changed() => {
                changed.map_err(|_| Ended::Lost)?;
                tell_news(session, socket).await?;
            }
            _ = look.tick() => {
                note_seen(session, *heard).await?;
                tell_news(session, socket).await?;
            }
            _ = ping.tick() => {
                if heard.elapsed() > timing.silence {
                    return Err(Ended::Lost);
                }
                send(socket, Message::Ping(Default::default())).await?;
            }
        }
    }
}
