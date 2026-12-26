//! A database of its own for every test, on the server `scripts/test.sh` starts.

use uuid::Uuid;

use crate::Db;

/// Creates an empty database `siphon_test_<random>` and returns its address. The server is
/// thrown away after the tests, so nothing is dropped here.
pub async fn fresh_database_url() -> String {
    let server = std::env::var("TEST_DATABASE_URL")
        .expect("TEST_DATABASE_URL is not set: run scripts/test.sh");
    let name = format!("siphon_test_{}", Uuid::new_v4().simple());
    let admin = Db::connect(&server, 1).await.expect("TEST_DATABASE_URL");
    sqlx::query(&format!("CREATE DATABASE {name}"))
        .execute(&admin.pool)
        .await
        .expect("create a test database");
    admin.pool.close().await;
    let (base, _) = server.rsplit_once('/').expect("TEST_DATABASE_URL");
    format!("{base}/{name}")
}

/// An empty database, without any tables.
pub async fn fresh_database() -> Db {
    Db::connect(&fresh_database_url().await, 5)
        .await
        .expect("open the test database")
}

/// A database with the current schema.
pub async fn migrated_database() -> Db {
    let db = fresh_database().await;
    db.migrate().await.expect("migrations");
    db
}
