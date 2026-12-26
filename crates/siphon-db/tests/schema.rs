//! The schema on an empty database.

use siphon_db::{MIGRATIONS, sqlx, testing};

#[tokio::test]
async fn migrations_apply_to_an_empty_database_and_can_stop_early() {
    let db = testing::fresh_database().await;
    assert!(!db.migrations_applied().await.unwrap());
    let first = MIGRATIONS.iter().next().unwrap().version;
    db.migrate_to(first).await.unwrap();
    let applied: Vec<i64> = sqlx::query_scalar("SELECT version FROM _sqlx_migrations")
        .fetch_all(&db.pool)
        .await
        .unwrap();
    assert_eq!(applied, [first]);
    db.migrate().await.unwrap();
    assert!(db.migrations_applied().await.unwrap());
    let epoch: i64 = sqlx::query_scalar("SELECT epoch FROM instance")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(epoch > 1_700_000_000);
}

#[tokio::test]
async fn there_is_only_one_instance_row() {
    let db = testing::migrated_database().await;
    assert!(
        sqlx::query("INSERT INTO instance (epoch) VALUES (1)")
            .execute(&db.pool)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn engagements_keep_the_header_that_their_client_knows() {
    let db = testing::fresh_database().await;
    db.migrate_to(20261224000400).await.unwrap();
    for sql in [
        "INSERT INTO companies (id, name, colour, support_address, time_zone) \
         VALUES (gen_random_uuid(), 'Acme', '', '', 'UTC')",
        "INSERT INTO engagements (id, company_id, name, approver, emergency_contact, mail_marker, \
         public_key, private_key, time_zone) \
         SELECT gen_random_uuid(), id, 'Spring', '', '', 'a1b2', '', '', 'UTC' FROM companies",
        "INSERT INTO senders (id, company_id, name, host, port, encryption, from_name, \
         from_address, per_minute) \
         SELECT gen_random_uuid(), id, 'Relay', 'mail', 25, 'none', '', 'a@acme.com', 1 FROM companies",
    ] {
        sqlx::query(sql).execute(&db.pool).await.unwrap();
    }
    db.migrate().await.unwrap();
    let engagement = siphon_db::engagements::list(&db.pool, &companies(&db).await)
        .await
        .unwrap()
        .remove(0);
    let mark = engagement.mark.unwrap().0;
    assert_eq!((&*mark.name, &*mark.value), ("X-Engagement", "a1b2"));
    assert!(engagement.earlier_marks.is_empty());
    let sender = siphon_db::senders::list(&db.pool, companies(&db).await[0]);
    assert!(sender.await.unwrap()[0].fields.headers.is_empty());
}

async fn companies(db: &siphon_db::Db) -> Vec<sqlx::types::Uuid> {
    let sql = "SELECT id FROM companies";
    sqlx::query_scalar(sql).fetch_all(&db.pool).await.unwrap()
}
