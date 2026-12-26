//! The one row that describes this installation: values made once and kept for good.

use sqlx::PgPool;

use crate::DbResult;

/// Columns that are filled on first use. Of two processes that fill one at the same time, the
/// first wins and both get its value.
#[derive(Clone, Copy, Debug)]
pub enum Kept {
    CaKey,
    TlsKey,
    SigningKey,
    PeopleKey,
}

impl Kept {
    fn sql(self) -> (&'static str, &'static str) {
        match self {
            Self::CaKey => (
                "SELECT ca_key FROM instance",
                "UPDATE instance SET ca_key = coalesce(ca_key, $1) RETURNING ca_key",
            ),
            Self::TlsKey => (
                "SELECT tls_key FROM instance",
                "UPDATE instance SET tls_key = coalesce(tls_key, $1) RETURNING tls_key",
            ),
            Self::SigningKey => (
                "SELECT signing_key FROM instance",
                "UPDATE instance SET signing_key = coalesce(signing_key, $1) RETURNING signing_key",
            ),
            Self::PeopleKey => (
                "SELECT people_key FROM instance",
                "UPDATE instance SET people_key = coalesce(people_key, $1) RETURNING people_key",
            ),
        }
    }
}

pub async fn get(pool: &PgPool, which: Kept) -> DbResult<Option<Vec<u8>>> {
    Ok(sqlx::query_scalar(which.sql().0).fetch_one(pool).await?)
}

/// Stores `value` if there is none yet; returns the one that counts.
pub async fn keep(pool: &PgPool, which: Kept, value: &[u8]) -> DbResult<Vec<u8>> {
    Ok(sqlx::query_scalar(which.sql().1)
        .bind(value)
        .fetch_one(pool)
        .await?)
}

pub async fn ca_certificate(pool: &PgPool) -> DbResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT ca_certificate FROM instance")
        .fetch_one(pool)
        .await?)
}

/// Like [`keep`].
pub async fn keep_ca_certificate(pool: &PgPool, pem: &str) -> DbResult<String> {
    Ok(sqlx::query_scalar(
        "UPDATE instance SET ca_certificate = coalesce(ca_certificate, $1) RETURNING ca_certificate",
    )
    .bind(pem)
    .fetch_one(pool)
    .await?)
}
