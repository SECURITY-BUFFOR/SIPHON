//! Database access for SIPHON: the PostgreSQL pool, the embedded schema migrations
//! (`migrations/` at the repository root), sealed columns (values stored as encryption
//! containers, see [`Cipher`]) and one repository module per table group.
//!
//! Queries are plain async functions taking a `&PgPool` (or any executor) and returning row
//! structs; they know nothing about permissions or HTTP. Sealed columns are passed in and out as
//! bytes: callers seal and open them with the [`Cipher`] of the application context.

pub mod agent_events;
pub mod agents;
pub mod api_tokens;
pub mod attachments;
pub mod audit;
pub mod axiom;
pub mod backups;
pub mod blocks;
pub mod campaigns;
pub mod certificates;
pub mod cipher;
pub mod companies;
pub mod configuration;
pub mod country_data;
pub mod emails;
pub mod engagements;
pub mod export;
pub mod files;
pub mod identities;
pub mod instance;
pub mod mailboxes;
pub mod mfa;
pub mod notifications;
pub mod page_files;
pub mod people;
pub mod periodic;
pub mod progress;
pub mod reports;
pub mod results;
pub mod review;
pub mod scenarios;
pub mod senders;
pub mod sending;
pub mod services;
pub mod sessions;
#[cfg(feature = "testing")]
pub mod testing;
pub mod users;
pub mod web_addresses;

use std::collections::HashSet;
use std::time::Duration;

pub use cipher::Cipher;
pub use sqlx;
pub use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

/// Errors of the database layer.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error(transparent)]
    Crypto(#[from] siphon_crypto::CryptoError),
    #[error("stored JSON cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("stored text is not valid UTF-8")]
    Utf8,
    /// The change would have left the installation without an active administrator.
    #[error("this is the last active administrator")]
    LastAdministrator,
    /// What people got to see in a campaign stays as it was.
    #[error("this campaign has ended")]
    CampaignEnded,
}

impl DbError {
    /// True when the error is a violated unique constraint (a duplicate).
    pub fn is_unique_violation(&self) -> bool {
        matches!(self, DbError::Sqlx(sqlx::Error::Database(e)) if e.is_unique_violation())
    }

    /// True when the error is a violated check of a row.
    pub fn is_check_violation(&self) -> bool {
        matches!(self, DbError::Sqlx(sqlx::Error::Database(e)) if e.is_check_violation())
    }

    /// True when the error is a violated foreign key (the row is still referenced).
    pub fn is_foreign_key_violation(&self) -> bool {
        matches!(self, DbError::Sqlx(sqlx::Error::Database(e)) if e.is_foreign_key_violation())
    }
}

pub type DbResult<T> = Result<T, DbError>;

/// The schema migrations, embedded at build time.
pub static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// Version of the newest migration.
pub fn newest_migration() -> i64 {
    MIGRATIONS.iter().map(|m| m.version).max().unwrap_or(0)
}

/// Apply the migrations up to and including `version` on one connection. In a transaction they
/// are undone with it.
pub async fn migrate_on(conn: &mut sqlx::PgConnection, version: i64) -> DbResult<()> {
    let migrations: Vec<_> = MIGRATIONS
        .iter()
        .filter(|m| m.version <= version)
        .cloned()
        .collect();
    let some = sqlx::migrate::Migrator {
        migrations: migrations.into(),
        ..sqlx::migrate::Migrator::DEFAULT
    };
    some.run(conn).await?;
    Ok(())
}

/// Connection pool handle (cheap to clone).
#[derive(Clone, Debug)]
pub struct Db {
    pub pool: PgPool,
}

impl Db {
    /// Open a pool. Connections are made lazily, so this succeeds while the database is still
    /// starting; the first query waits for it (up to the acquire timeout).
    pub async fn connect(url: &str, max_connections: u32) -> DbResult<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections.max(1))
            .acquire_timeout(Duration::from_secs(30))
            .connect_lazy(url)?;
        Ok(Self { pool })
    }

    /// Apply every pending migration.
    pub async fn migrate(&self) -> DbResult<()> {
        MIGRATIONS.run(&self.pool).await?;
        Ok(())
    }

    /// Apply the migrations up to and including `version`.
    pub async fn migrate_to(&self, version: i64) -> DbResult<()> {
        migrate_on(&mut *self.pool.acquire().await?, version).await
    }

    /// True when every embedded migration has been applied successfully.
    pub async fn migrations_applied(&self) -> DbResult<bool> {
        let table: Option<String> =
            sqlx::query_scalar("SELECT to_regclass('public._sqlx_migrations')::text")
                .fetch_one(&self.pool)
                .await?;
        if table.is_none() {
            return Ok(MIGRATIONS.iter().next().is_none());
        }
        let applied: Vec<i64> =
            sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
                .fetch_all(&self.pool)
                .await?;
        let applied: HashSet<i64> = applied.into_iter().collect();
        Ok(MIGRATIONS
            .iter()
            .filter(|m| m.migration_type.is_up_migration())
            .all(|m| applied.contains(&m.version)))
    }

    /// True when the database answers a trivial query.
    pub async fn ping(&self) -> bool {
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&self.pool)
            .await
            .is_ok()
    }
}
