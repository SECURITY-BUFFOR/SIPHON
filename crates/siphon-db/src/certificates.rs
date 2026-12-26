//! `certificates` of web addresses.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct CertificateRow {
    pub web_address_id: Uuid,
    pub csr: Option<Vec<u8>>,
    /// Sealed.
    pub private_key: Option<Vec<u8>>,
    pub chain: Option<String>,
    pub not_after: Option<DateTime<Utc>>,
    pub problem: Option<String>,
}

pub async fn of(pool: &PgPool, addresses: &[Uuid]) -> DbResult<Vec<CertificateRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM certificates WHERE web_address_id = ANY($1)")
            .bind(addresses)
            .fetch_all(pool)
            .await?,
    )
}

/// A local certificate that must be issued again, with what is needed for it.
#[derive(Clone, Debug, FromRow)]
pub struct Due {
    pub web_address_id: Uuid,
    pub host: String,
    pub csr: Vec<u8>,
}

/// Writes a certificate from SIPHON's own authority, with the request it was made for. The key
/// belongs to the agent, so none is stored. Returns `false` and changes nothing if the address has
/// another name by now, or an uploaded certificate.
pub async fn set_issued(
    pool: &PgPool,
    address: Uuid,
    host: &str,
    csr: &[u8],
    chain: &str,
    not_after: DateTime<Utc>,
) -> DbResult<bool> {
    // FOR SHARE waits for a change of the address that is under way, and looks at it again then.
    let done = sqlx::query(
        "INSERT INTO certificates (web_address_id, updated, csr, chain, not_after) \
         SELECT id, now(), $3, $4, $5 FROM web_addresses \
         WHERE id = $1 AND host = $2 AND certificate = 'local' FOR SHARE \
         ON CONFLICT (web_address_id) DO UPDATE SET updated = now(), csr = $3, chain = $4, \
         not_after = $5, private_key = NULL, problem = NULL",
    )
    .bind(address)
    .bind(host)
    .bind(csr)
    .bind(chain)
    .bind(not_after)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// An uploaded certificate with its sealed key.
pub struct Uploaded<'a> {
    pub private_key: &'a [u8],
    pub chain: &'a str,
    pub not_after: DateTime<Utc>,
    /// A warning about one that is used all the same.
    pub problem: Option<&'a str>,
}

/// Writes an uploaded certificate, which the address uses from now on. Returns `false` and changes
/// nothing if the address has another name by now, or uses plain HTTP.
pub async fn set_own(
    pool: &PgPool,
    address: Uuid,
    host: &str,
    new: Uploaded<'_>,
) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let own = sqlx::query(
        "UPDATE web_addresses SET certificate = 'own', updated = now() \
         WHERE id = $1 AND host = $2 AND https",
    )
    .bind(address)
    .bind(host)
    .execute(&mut *tx)
    .await?;
    if own.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO certificates (web_address_id, updated, private_key, chain, not_after, problem) \
         VALUES ($1, now(), $2, $3, $4, $5) \
         ON CONFLICT (web_address_id) DO UPDATE SET updated = now(), private_key = $2, chain = $3, \
         not_after = $4, problem = $5, csr = NULL",
    )
    .bind(address)
    .bind(new.private_key)
    .bind(new.chain)
    .bind(new.not_after)
    .bind(new.problem)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Notes why there is no local certificate. What is there goes on being served.
pub async fn set_problem(pool: &PgPool, address: Uuid, host: &str, problem: &str) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO certificates (web_address_id, updated, problem) \
         SELECT id, now(), $3 FROM web_addresses \
         WHERE id = $1 AND host = $2 AND certificate = 'local' FOR SHARE \
         ON CONFLICT (web_address_id) DO UPDATE SET updated = now(), problem = $3",
    )
    .bind(address)
    .bind(host)
    .bind(problem)
    .execute(pool)
    .await?;
    Ok(())
}

/// Local certificates that end before `soon` and can be issued again.
pub async fn due(pool: &PgPool, soon: DateTime<Utc>) -> DbResult<Vec<Due>> {
    Ok(sqlx::query_as(
        "SELECT c.web_address_id, w.host, c.csr FROM certificates c \
         JOIN web_addresses w ON w.id = c.web_address_id \
         WHERE w.certificate = 'local' AND c.csr IS NOT NULL AND c.not_after < $1 \
         ORDER BY c.not_after",
    )
    .bind(soon)
    .fetch_all(pool)
    .await?)
}
