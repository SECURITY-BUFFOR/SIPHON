//! `notifications`: messages for one user (content sealed).

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct NotificationRow {
    pub id: Uuid,
    pub user_id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub kind: String,
    pub read: bool,
    pub visible_until: Option<DateTime<Utc>>,
    pub content: Vec<u8>,
}

/// New notification for a user.
pub struct NewNotification<'a> {
    pub user_id: Uuid,
    pub kind: &'a str,
    pub visible_until: Option<DateTime<Utc>>,
    /// Sealed JSON `{title, text, link_url}`.
    pub content: &'a [u8],
}

pub async fn insert(pool: &PgPool, n: &NewNotification<'_>) -> DbResult<NotificationRow> {
    Ok(sqlx::query_as(
        "INSERT INTO notifications (id, user_id, kind, visible_until, content) \
         VALUES ($1, $2, $3, $4, $5) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(n.user_id)
    .bind(n.kind)
    .bind(n.visible_until)
    .bind(n.content)
    .fetch_one(pool)
    .await?)
}

/// Visible notifications of a user, newest first (`read` filters on the read flag).
pub async fn list_for_user(
    pool: &PgPool,
    user_id: Uuid,
    read: Option<bool>,
) -> DbResult<Vec<NotificationRow>> {
    Ok(sqlx::query_as(
        "SELECT * FROM notifications WHERE user_id = $1 \
           AND (visible_until IS NULL OR visible_until > now()) \
           AND ($2::boolean IS NULL OR read = $2) \
         ORDER BY created DESC, id",
    )
    .bind(user_id)
    .bind(read)
    .fetch_all(pool)
    .await?)
}

pub async fn get(pool: &PgPool, user_id: Uuid, id: Uuid) -> DbResult<Option<NotificationRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM notifications WHERE user_id = $1 AND id = $2")
            .bind(user_id)
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn set_read(
    pool: &PgPool,
    user_id: Uuid,
    id: Uuid,
    read: bool,
) -> DbResult<Option<NotificationRow>> {
    Ok(sqlx::query_as(
        "UPDATE notifications SET read = $3, updated = now() WHERE user_id = $1 AND id = $2 RETURNING *",
    )
    .bind(user_id)
    .bind(id)
    .bind(read)
    .fetch_optional(pool)
    .await?)
}

pub async fn read_all(pool: &PgPool, user_id: Uuid) -> DbResult<u64> {
    Ok(sqlx::query(
        "UPDATE notifications SET read = true, updated = now() WHERE user_id = $1 AND NOT read",
    )
    .bind(user_id)
    .execute(pool)
    .await?
    .rows_affected())
}

/// Delete read notifications created before `cutoff` and expired ones.
pub async fn cleanup(pool: &PgPool, cutoff: DateTime<Utc>) -> DbResult<u64> {
    Ok(sqlx::query(
        "DELETE FROM notifications WHERE (read AND created < $1) OR visible_until < now()",
    )
    .bind(cutoff)
    .execute(pool)
    .await?
    .rows_affected())
}
