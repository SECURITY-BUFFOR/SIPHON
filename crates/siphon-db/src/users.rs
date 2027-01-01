//! `users`: accounts, roles and sign-in bookkeeping.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgExecutor, PgPool};
use uuid::Uuid;

use crate::{DbError, DbResult};

/// One account, plus facts derived from other tables (`has_mfa`, `has_factor`, `has_identity`).
#[derive(Clone, Debug, FromRow)]
pub struct UserRow {
    pub id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub username: String,
    pub password_hash: Option<String>,
    pub password_changed: Option<DateTime<Utc>>,
    pub email: Option<String>,
    pub title_before: Option<String>,
    pub first_name: Option<String>,
    pub middle_name: Option<String>,
    pub last_name: Option<String>,
    pub title_after: Option<String>,
    pub phone: Option<String>,
    pub mobile: Option<String>,
    pub color: String,
    pub is_active: bool,
    pub is_superuser: bool,
    pub is_library_editor: bool,
    pub is_manager: bool,
    pub must_change_password: bool,
    pub local_login_allowed: bool,
    pub last_login: Option<DateTime<Utc>>,
    pub mfa_failures: i32,
    pub has_mfa: bool,
    /// Something besides backup codes, which are no second factor of their own.
    pub has_factor: bool,
    pub has_identity: bool,
}

const SELECT: &str = "SELECT u.*, \
     EXISTS (SELECT 1 FROM mfa_methods m WHERE m.user_id = u.id) AS has_mfa, \
     EXISTS (SELECT 1 FROM mfa_methods m WHERE m.user_id = u.id AND m.kind <> 'backup') \
         AS has_factor, \
     EXISTS (SELECT 1 FROM auth_identities i WHERE i.user_id = u.id) AS has_identity \
     FROM users u";

/// Columns a service may change with [`change`] (everything except ids, timestamps, the
/// password and sign-in counters, which have their own functions).
#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub username: String,
    pub email: Option<String>,
    pub title_before: Option<String>,
    pub first_name: Option<String>,
    pub middle_name: Option<String>,
    pub last_name: Option<String>,
    pub title_after: Option<String>,
    pub phone: Option<String>,
    pub mobile: Option<String>,
    pub color: String,
    pub is_active: bool,
    pub is_superuser: bool,
    pub is_library_editor: bool,
    pub is_manager: bool,
    pub must_change_password: bool,
    pub local_login_allowed: bool,
}

impl From<&UserRow> for Profile {
    fn from(r: &UserRow) -> Self {
        Profile {
            username: r.username.clone(),
            email: r.email.clone(),
            title_before: r.title_before.clone(),
            first_name: r.first_name.clone(),
            middle_name: r.middle_name.clone(),
            last_name: r.last_name.clone(),
            title_after: r.title_after.clone(),
            phone: r.phone.clone(),
            mobile: r.mobile.clone(),
            color: r.color.clone(),
            is_active: r.is_active,
            is_superuser: r.is_superuser,
            is_library_editor: r.is_library_editor,
            is_manager: r.is_manager,
            must_change_password: r.must_change_password,
            local_login_allowed: r.local_login_allowed,
        }
    }
}

pub async fn get(pool: &PgPool, id: Uuid) -> DbResult<Option<UserRow>> {
    Ok(sqlx::query_as(&format!("{SELECT} WHERE u.id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

pub async fn get_many(pool: &PgPool, ids: &[Uuid]) -> DbResult<Vec<UserRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_as(&format!("{SELECT} WHERE u.id = ANY($1)"))
        .bind(ids)
        .fetch_all(pool)
        .await?)
}

/// Case-insensitive lookup.
pub async fn by_username(pool: &PgPool, username: &str) -> DbResult<Option<UserRow>> {
    Ok(
        sqlx::query_as(&format!("{SELECT} WHERE lower(u.username) = lower($1)"))
            .bind(username)
            .fetch_optional(pool)
            .await?,
    )
}

/// Active accounts with this email address (case-insensitive).
pub async fn active_by_email(pool: &PgPool, email: &str) -> DbResult<Vec<UserRow>> {
    Ok(sqlx::query_as(&format!(
        "{SELECT} WHERE lower(u.email) = lower($1) AND u.is_active"
    ))
    .bind(email)
    .fetch_all(pool)
    .await?)
}

pub async fn username_taken(pool: &PgPool, username: &str, except: Option<Uuid>) -> DbResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE lower(username) = lower($1) AND id IS DISTINCT FROM $2)",
    )
    .bind(username)
    .bind(except)
    .fetch_one(pool)
    .await?)
}

/// Create an account. `password_hash` is already in hasher notation (or `None`).
pub async fn insert(
    pool: &PgPool,
    id: Uuid,
    profile: &Profile,
    password_hash: Option<&str>,
) -> DbResult<UserRow> {
    sqlx::query(
        "INSERT INTO users (id, username, password_hash, password_changed, email, title_before, \
           first_name, middle_name, last_name, title_after, phone, mobile, color, is_active, \
           is_superuser, is_library_editor, must_change_password, local_login_allowed, \
           is_manager) \
         VALUES ($1, $2, $3, CASE WHEN $3 IS NULL THEN NULL ELSE now() END, $4, $5, $6, $7, $8, \
           $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)",
    )
    .bind(id)
    .bind(&profile.username)
    .bind(password_hash)
    .bind(&profile.email)
    .bind(&profile.title_before)
    .bind(&profile.first_name)
    .bind(&profile.middle_name)
    .bind(&profile.last_name)
    .bind(&profile.title_after)
    .bind(&profile.phone)
    .bind(&profile.mobile)
    .bind(&profile.color)
    .bind(profile.is_active)
    .bind(profile.is_superuser)
    .bind(profile.is_library_editor)
    .bind(profile.must_change_password)
    .bind(profile.local_login_allowed)
    .bind(profile.is_manager)
    .execute(pool)
    .await?;
    Ok(get(pool, id).await?.expect("row just inserted"))
}

/// `pg_advisory_xact_lock` number of [`Guarded`].
const ADMINISTRATORS_LOCK: i64 = 0x5349_5048_4F4E_0002;

/// The ways to sign in that are switched on.
#[derive(Clone, Debug, Default)]
pub struct SignInWays {
    pub passwords: bool,
    /// Ids of the single sign-on providers.
    pub providers: Vec<String>,
}

/// True when an active administrator can sign in by one of these ways.
pub async fn administrator_can_sign_in(
    exec: impl PgExecutor<'_>,
    ways: &SignInWays,
) -> DbResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users u WHERE u.is_superuser AND u.is_active AND ( \
           ($1 AND u.local_login_allowed AND u.password_hash IS NOT NULL) \
           OR EXISTS (SELECT 1 FROM auth_identities i \
                      WHERE i.user_id = u.id AND i.provider = ANY($2))))",
    )
    .bind(ways.passwords)
    .bind(&ways.providers)
    .fetch_one(exec)
    .await?)
}

/// A change that could lock all administrators out. Such changes wait for each other, and
/// [`Guarded::commit`] refuses one after which no administrator can sign in.
pub(crate) struct Guarded<'a> {
    pub tx: sqlx::Transaction<'static, sqlx::Postgres>,
    ways: &'a SignInWays,
    /// Nothing is refused when nobody could sign in before either.
    possible_before: bool,
}

impl<'a> Guarded<'a> {
    pub async fn begin(pool: &PgPool, ways: &'a SignInWays) -> DbResult<Self> {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(ADMINISTRATORS_LOCK)
            .execute(&mut *tx)
            .await?;
        let possible_before = administrator_can_sign_in(&mut *tx, ways).await?;
        Ok(Self {
            tx,
            ways,
            possible_before,
        })
    }

    pub async fn commit(mut self) -> DbResult<()> {
        if self.possible_before && !administrator_can_sign_in(&mut *self.tx, self.ways).await? {
            return Err(DbError::LastAdministrator);
        }
        Ok(self.tx.commit().await?)
    }
}

/// Changes the profile columns of an existing account as it is now: what `apply` leaves alone
/// keeps its value, also when it was changed a moment ago. Refused with
/// [`DbError::LastAdministrator`] when no administrator could sign in afterwards.
pub async fn change(
    pool: &PgPool,
    id: Uuid,
    ways: &SignInWays,
    apply: impl FnOnce(&mut Profile),
) -> DbResult<Option<UserRow>> {
    let mut change = Guarded::begin(pool, ways).await?;
    let row: Option<UserRow> = sqlx::query_as(&format!("{SELECT} WHERE u.id = $1 FOR UPDATE OF u"))
        .bind(id)
        .fetch_optional(&mut *change.tx)
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let mut p = Profile::from(&row);
    apply(&mut p);
    sqlx::query(
        "UPDATE users SET updated = now(), username = $2, email = $3, title_before = $4, \
           first_name = $5, middle_name = $6, last_name = $7, title_after = $8, phone = $9, \
           mobile = $10, color = $11, is_active = $12, is_superuser = $13, \
           is_library_editor = $14, must_change_password = $15, local_login_allowed = $16, \
           is_manager = $17 \
         WHERE id = $1",
    )
    .bind(id)
    .bind(&p.username)
    .bind(&p.email)
    .bind(&p.title_before)
    .bind(&p.first_name)
    .bind(&p.middle_name)
    .bind(&p.last_name)
    .bind(&p.title_after)
    .bind(&p.phone)
    .bind(&p.mobile)
    .bind(&p.color)
    .bind(p.is_active)
    .bind(p.is_superuser)
    .bind(p.is_library_editor)
    .bind(p.must_change_password)
    .bind(p.local_login_allowed)
    .bind(p.is_manager)
    .execute(&mut *change.tx)
    .await?;
    change.commit().await?;
    get(pool, id).await
}

/// A new password (hash in hasher notation).
#[derive(Clone, Copy, Debug)]
pub struct NewPassword<'a> {
    pub hash: &'a str,
    /// Another one must be chosen at the next sign-in.
    pub must_change: bool,
    /// Gives new tries for the second factor to an account that is locked.
    pub unlock: bool,
    /// Lookup digest of the only session that goes on.
    pub keep_session: Option<&'a [u8]>,
}

/// Replaces the password and ends the sessions of the account.
pub async fn set_password(pool: &PgPool, id: Uuid, new: NewPassword<'_>) -> DbResult<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE users SET password_hash = $2, must_change_password = $3, \
           password_changed = now(), updated = now(), \
           mfa_failures = CASE WHEN $4 THEN 0 ELSE mfa_failures END WHERE id = $1",
    )
    .bind(id)
    .bind(new.hash)
    .bind(new.must_change)
    .bind(new.unlock)
    .execute(&mut *tx)
    .await?;
    crate::sessions::remove_for_user(&mut *tx, id, new.keep_session).await?;
    Ok(tx.commit().await?)
}

/// Store a re-hashed password without touching anything else (hash upgrades on sign-in). `false`
/// when `old` is not the password any more.
pub async fn replace_hash(pool: &PgPool, id: Uuid, old: &str, new: &str) -> DbResult<bool> {
    let done =
        sqlx::query("UPDATE users SET password_hash = $3 WHERE id = $1 AND password_hash = $2")
            .bind(id)
            .bind(old)
            .bind(new)
            .execute(pool)
            .await?;
    Ok(done.rows_affected() > 0)
}

/// Record a completed sign-in. Returns the previous `last_login`, or nothing when the password is
/// not `password_hash` any more.
pub async fn record_login(
    pool: &PgPool,
    id: Uuid,
    password_hash: Option<&str>,
) -> DbResult<Option<Option<DateTime<Utc>>>> {
    Ok(sqlx::query_scalar(
        "UPDATE users u SET last_login = now(), mfa_failures = 0 \
         FROM (SELECT id, last_login FROM users \
               WHERE id = $1 AND password_hash IS NOT DISTINCT FROM $2 FOR UPDATE) old \
         WHERE u.id = old.id RETURNING old.last_login",
    )
    .bind(id)
    .bind(password_hash)
    .fetch_optional(pool)
    .await?)
}

/// Take one of the `max` tries for a second factor, in one step with the check that one is
/// left. The try counts as failed until [`clear_mfa_failures`]. `false`: none is left.
pub async fn take_mfa_attempt(pool: &PgPool, id: Uuid, max: i32) -> DbResult<bool> {
    Ok(sqlx::query(
        "UPDATE users SET mfa_failures = mfa_failures + 1 WHERE id = $1 AND mfa_failures < $2",
    )
    .bind(id)
    .bind(max)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}

pub async fn clear_mfa_failures(pool: &PgPool, id: Uuid) -> DbResult<()> {
    sqlx::query("UPDATE users SET mfa_failures = 0 WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Refused with [`DbError::LastAdministrator`] when no administrator could sign in afterwards.
pub async fn delete(pool: &PgPool, id: Uuid, ways: &SignInWays) -> DbResult<bool> {
    let mut change = Guarded::begin(pool, ways).await?;
    let deleted = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(id)
        .execute(&mut *change.tx)
        .await?
        .rows_affected()
        > 0;
    change.commit().await?;
    Ok(deleted)
}

/// Sort keys accepted by [`list`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Username,
    UsernameDesc,
    Created,
    CreatedDesc,
    LastName,
    LastNameDesc,
}

impl Order {
    /// Parse an `ordering` parameter value (`username`, `-created`, …).
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim() {
            "username" => Order::Username,
            "-username" => Order::UsernameDesc,
            "created" => Order::Created,
            "-created" => Order::CreatedDesc,
            "last_name" | "name" => Order::LastName,
            "-last_name" | "-name" => Order::LastNameDesc,
            _ => return None,
        })
    }

    fn sql(self) -> &'static str {
        match self {
            Order::Username => "lower(u.username), u.id",
            Order::UsernameDesc => "lower(u.username) DESC, u.id",
            Order::Created => "u.created, u.id",
            Order::CreatedDesc => "u.created DESC, u.id",
            Order::LastName => "lower(coalesce(u.last_name, '')), lower(u.username), u.id",
            Order::LastNameDesc => {
                "lower(coalesce(u.last_name, '')) DESC, lower(u.username) DESC, u.id"
            }
        }
    }
}

/// List filter.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// Words matched against username, names and email (all words must match).
    pub search: Option<String>,
    /// Restrict to these ids.
    pub only: Option<Vec<Uuid>>,
    pub is_active: Option<bool>,
    pub order: Order,
}

/// A page of users: `limit + 1` rows are fetched so the caller knows whether more follow.
pub async fn list(pool: &PgPool, f: &Filter, offset: i64, limit: i64) -> DbResult<Vec<UserRow>> {
    let words: Vec<String> = f
        .search
        .as_deref()
        .unwrap_or("")
        .split_whitespace()
        .map(|w| {
            format!(
                "%{}%",
                w.to_lowercase()
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            )
        })
        .collect();
    let sql = format!(
        "{SELECT} WHERE ($1::uuid[] IS NULL OR u.id = ANY($1)) \
           AND ($2::boolean IS NULL OR u.is_active = $2) \
           AND NOT EXISTS (SELECT 1 FROM unnest($3::text[]) w WHERE NOT ( \
             lower(u.username) LIKE w OR lower(coalesce(u.email, '')) LIKE w \
             OR lower(concat_ws(' ', u.title_before, u.first_name, u.middle_name, u.last_name, u.title_after)) LIKE w)) \
         ORDER BY {} OFFSET $4 LIMIT $5",
        f.order.sql()
    );
    Ok(sqlx::query_as(&sql)
        .bind(f.only.as_deref())
        .bind(f.is_active)
        .bind(&words)
        .bind(offset)
        .bind(limit + 1)
        .fetch_all(pool)
        .await?)
}
