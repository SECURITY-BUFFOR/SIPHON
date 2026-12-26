//! Notifications of one user: listing, read state, and creating new ones.
//!
//! Content is sealed JSON `{title, text, link_url}`. Other services create notifications with
//! [`notify`].

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use siphon_db::notifications::{NewNotification, NotificationRow};

use crate::{ApiError, AppContext};

/// Text of a notification.
#[derive(Clone, Debug, Default)]
pub struct Message {
    pub title: String,
    pub text: String,
    pub link_url: Option<String>,
}

fn row_json(ctx: &AppContext, r: &NotificationRow) -> Value {
    let content: Value = ctx
        .cipher
        .dec_json(&r.content)
        .unwrap_or_else(|_| json!({"title": "", "text": "", "link_url": null}));
    json!({
        "id": r.id,
        "created": r.created,
        "updated": r.updated,
        "type": r.kind,
        "read": r.read,
        "visible_until": r.visible_until,
        "content": content,
    })
}

/// Notifications of a user, newest first; `read` filters by read state.
pub async fn list(
    ctx: &AppContext,
    user_id: Uuid,
    read: Option<bool>,
) -> Result<Vec<Value>, ApiError> {
    Ok(
        siphon_db::notifications::list_for_user(&ctx.db.pool, user_id, read)
            .await?
            .iter()
            .map(|r| row_json(ctx, r))
            .collect(),
    )
}

pub async fn get(ctx: &AppContext, user_id: Uuid, id: Uuid) -> Result<Value, ApiError> {
    siphon_db::notifications::get(&ctx.db.pool, user_id, id)
        .await?
        .map(|r| row_json(ctx, &r))
        .ok_or_else(ApiError::not_found)
}

pub async fn set_read(
    ctx: &AppContext,
    user_id: Uuid,
    id: Uuid,
    read: bool,
) -> Result<Value, ApiError> {
    siphon_db::notifications::set_read(&ctx.db.pool, user_id, id, read)
        .await?
        .map(|r| row_json(ctx, &r))
        .ok_or_else(ApiError::not_found)
}

pub async fn read_all(ctx: &AppContext, user_id: Uuid) -> Result<u64, ApiError> {
    Ok(siphon_db::notifications::read_all(&ctx.db.pool, user_id).await?)
}

/// Create a notification for each user in `user_ids`.
pub async fn notify(
    ctx: &AppContext,
    user_ids: &[Uuid],
    kind: &str,
    visible_until: Option<DateTime<Utc>>,
    message: &Message,
) -> Result<(), ApiError> {
    let content = ctx.cipher.enc_json(&json!({
        "title": message.title,
        "text": message.text,
        "link_url": message.link_url,
    }))?;
    for user_id in user_ids {
        siphon_db::notifications::insert(
            &ctx.db.pool,
            &NewNotification {
                user_id: *user_id,
                kind,
                visible_until,
                content: &content,
            },
        )
        .await?;
    }
    Ok(())
}
