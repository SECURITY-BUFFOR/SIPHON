//! `people`, `people_lists` and who is on which list.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct ListRow {
    pub id: Uuid,
    pub company_id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub name: String,
    /// How many are on it.
    pub people: i64,
}

#[derive(Clone, Debug, FromRow)]
pub struct PersonRow {
    pub id: Uuid,
    pub email_hash: Vec<u8>,
    /// Sealed.
    pub data: Vec<u8>,
}

const LIST: &str = "SELECT l.*, (SELECT count(*) FROM people_list_members m \
    WHERE m.list_id = l.id) AS people FROM people_lists l";

pub async fn lists(pool: &PgPool, company: Uuid) -> DbResult<Vec<ListRow>> {
    let sql = format!("{LIST} WHERE l.company_id = $1 ORDER BY lower(l.name), l.id");
    Ok(sqlx::query_as(&sql).bind(company).fetch_all(pool).await?)
}

pub async fn list(pool: &PgPool, id: Uuid) -> DbResult<Option<ListRow>> {
    let sql = format!("{LIST} WHERE l.id = $1");
    Ok(sqlx::query_as(&sql).bind(id).fetch_optional(pool).await?)
}

pub async fn insert_list(pool: &PgPool, company: Uuid, name: &str) -> DbResult<ListRow> {
    Ok(sqlx::query_as(
        "INSERT INTO people_lists (id, company_id, name) VALUES ($1, $2, $3) \
         RETURNING *, 0::bigint AS people",
    )
    .bind(Uuid::new_v4())
    .bind(company)
    .bind(name)
    .fetch_one(pool)
    .await?)
}

pub async fn rename_list(pool: &PgPool, id: Uuid, name: &str) -> DbResult<Option<ListRow>> {
    let changed = sqlx::query("UPDATE people_lists SET name = $2, updated = now() WHERE id = $1")
        .bind(id)
        .bind(name)
        .execute(pool)
        .await?;
    match changed.rows_affected() {
        0 => Ok(None),
        _ => list(pool, id).await,
    }
}

pub async fn members(pool: &PgPool, list: Uuid) -> DbResult<Vec<PersonRow>> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.email_hash, p.data FROM people p \
         JOIN people_list_members m ON m.person_id = p.id WHERE m.list_id = $1",
    )
    .bind(list)
    .fetch_all(pool)
    .await?)
}

pub(crate) async fn lock(tx: &mut PgConnection, company: Uuid) -> DbResult<()> {
    sqlx::query("SELECT 1 FROM companies WHERE id = $1 FOR NO KEY UPDATE")
        .bind(company)
        .execute(tx)
        .await?;
    Ok(())
}

/// Everybody who is on at least one of these lists.
pub async fn on_lists(pool: &PgPool, lists: &[Uuid]) -> DbResult<Vec<PersonRow>> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.email_hash, p.data FROM people p WHERE p.id IN \
         (SELECT m.person_id FROM people_list_members m WHERE m.list_id = ANY($1))",
    )
    .bind(lists)
    .fetch_all(pool)
    .await?)
}

/// Changes to the people of one company, one after the other. Nothing is kept without
/// [`Changing::finish`].
pub struct Changing {
    tx: Transaction<'static, Postgres>,
    company: Uuid,
}

impl Changing {
    pub async fn begin(pool: &PgPool, company: Uuid) -> DbResult<Self> {
        let mut tx = pool.begin().await?;
        lock(&mut tx, company).await?;
        Ok(Self { tx, company })
    }

    pub async fn find(&mut self, hashes: &[Vec<u8>]) -> DbResult<Vec<PersonRow>> {
        Ok(sqlx::query_as(
            "SELECT id, email_hash, data FROM people \
             WHERE company_id = $1 AND email_hash = ANY($2)",
        )
        .bind(self.company)
        .bind(hashes)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    pub async fn member_ids(&mut self, list: Uuid) -> DbResult<Vec<Uuid>> {
        let sql = "SELECT person_id FROM people_list_members WHERE list_id = $1";
        let ids = sqlx::query_scalar(sql).bind(list);
        Ok(ids.fetch_all(&mut *self.tx).await?)
    }

    /// What is known of a person on a list.
    pub async fn member(&mut self, list: Uuid, person: Uuid) -> DbResult<Option<Vec<u8>>> {
        Ok(sqlx::query_scalar(
            "SELECT p.data FROM people p JOIN people_list_members m ON m.person_id = p.id \
             WHERE m.list_id = $1 AND p.id = $2",
        )
        .bind(list)
        .bind(person)
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    /// New people, and new data of known ones.
    pub async fn store(&mut self, people: &[PersonRow]) -> DbResult<()> {
        let ids: Vec<Uuid> = people.iter().map(|p| p.id).collect();
        let hashes: Vec<&[u8]> = people.iter().map(|p| p.email_hash.as_slice()).collect();
        let data: Vec<&[u8]> = people.iter().map(|p| p.data.as_slice()).collect();
        sqlx::query(
            "INSERT INTO people (id, company_id, email_hash, data) \
             SELECT p.id, $1, p.hash, p.data \
             FROM unnest($2::uuid[], $3::bytea[], $4::bytea[]) p (id, hash, data) \
             ON CONFLICT (company_id, email_hash) \
             DO UPDATE SET data = excluded.data, updated = now()",
        )
        .bind(self.company)
        .bind(ids)
        .bind(hashes)
        .bind(data)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Also changes the address.
    pub async fn change(&mut self, id: Uuid, email_hash: &[u8], data: &[u8]) -> DbResult<()> {
        sqlx::query("UPDATE people SET email_hash = $2, data = $3, updated = now() WHERE id = $1")
            .bind(id)
            .bind(email_hash)
            .bind(data)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn put_on(&mut self, list: Uuid, people: &[Uuid]) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO people_list_members (list_id, person_id) \
             SELECT $1, unnest($2::uuid[]) ON CONFLICT DO NOTHING",
        )
        .bind(list)
        .bind(people)
        .execute(&mut *self.tx)
        .await?;
        self.touch(list).await
    }

    /// Returns how many were on it.
    pub async fn take_off(&mut self, list: Uuid, people: &[Uuid]) -> DbResult<u64> {
        let gone = sqlx::query(
            "DELETE FROM people_list_members WHERE list_id = $1 AND person_id = ANY($2)",
        )
        .bind(list)
        .bind(people)
        .execute(&mut *self.tx)
        .await?;
        self.touch(list).await?;
        Ok(gone.rows_affected())
    }

    async fn touch(&mut self, list: Uuid) -> DbResult<()> {
        sqlx::query("UPDATE people_lists SET updated = now() WHERE id = $1")
            .bind(list)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn delete_list(&mut self, list: Uuid) -> DbResult<bool> {
        let gone = sqlx::query("DELETE FROM people_lists WHERE id = $1")
            .bind(list)
            .execute(&mut *self.tx)
            .await?;
        Ok(gone.rows_affected() > 0)
    }

    pub async fn finish(mut self) -> DbResult<()> {
        drop_unused(&mut self.tx, self.company).await?;
        Ok(self.tx.commit().await?)
    }
}

/// Nobody has a use for people who are on no list and in no campaign any more. The company is
/// locked already.
pub(crate) async fn drop_unused(tx: &mut PgConnection, company: Uuid) -> DbResult<()> {
    sqlx::query(
        "DELETE FROM people p WHERE company_id = $1 \
         AND NOT EXISTS (SELECT 1 FROM people_list_members m WHERE m.person_id = p.id) \
         AND NOT EXISTS (SELECT 1 FROM participations t WHERE t.person_id = p.id)",
    )
    .bind(company)
    .execute(tx)
    .await?;
    Ok(())
}
