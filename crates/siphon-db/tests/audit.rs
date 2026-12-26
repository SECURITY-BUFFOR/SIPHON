//! The audit log is a chain: every entry contains the hash of the one before it.

use siphon_db::audit::{self, NewEntry};
use siphon_db::{Db, sqlx, testing::migrated_database};

async fn add(db: &Db, event: &str) -> i64 {
    audit::append(
        &db.pool,
        NewEntry {
            event,
            actor_id: None,
            subject_type: Some("user"),
            subject_id: None,
            details: b"{}",
        },
    )
    .await
    .unwrap()
}

async fn run(db: &Db, sql: &str) {
    assert_eq!(
        sqlx::query(sql)
            .execute(&db.pool)
            .await
            .unwrap()
            .rows_affected(),
        1
    );
}

#[tokio::test]
async fn an_empty_log_is_unbroken() {
    let db = migrated_database().await;
    let report = audit::verify(&db.pool).await.unwrap();
    assert_eq!(
        (report.entries, report.first_bad, report.head),
        (0, None, None)
    );
}

#[tokio::test]
async fn parallel_writers_make_one_unbroken_chain() {
    let db = migrated_database().await;
    let tasks: Vec<_> = (0..50)
        .map(|_| {
            let db = db.clone();
            tokio::spawn(async move { add(&db, "user.created").await })
        })
        .collect();
    let mut numbers = Vec::new();
    for t in tasks {
        numbers.push(t.await.unwrap());
    }
    numbers.sort();
    assert_eq!(numbers, (1..=50).collect::<Vec<i64>>());
    let report = audit::verify(&db.pool).await.unwrap();
    assert_eq!((report.entries, report.first_bad), (50, None));
    let head: Vec<u8> = sqlx::query_scalar("SELECT hash FROM audit_log WHERE seq = 50")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(report.head, Some(head));
}

#[tokio::test]
async fn changed_and_removed_entries_are_found() {
    for (change, first_bad) in [
        ("UPDATE audit_log SET details = 'x' WHERE seq = 2", 2),
        (
            "UPDATE audit_log SET event = 'user.deleted' WHERE seq = 2",
            2,
        ),
        (
            "UPDATE audit_log SET created = created + interval '1 microsecond' WHERE seq = 2",
            2,
        ),
        ("UPDATE audit_log SET subject_type = NULL WHERE seq = 2", 2),
        (
            "UPDATE audit_log SET actor_id = gen_random_uuid() WHERE seq = 2",
            2,
        ),
        ("DELETE FROM audit_log WHERE seq = 2", 3),
        ("DELETE FROM audit_log WHERE seq = 1", 2),
    ] {
        let db = migrated_database().await;
        for _ in 0..4 {
            add(&db, "user.created").await;
        }
        run(&db, change).await;
        assert_eq!(
            audit::verify(&db.pool).await.unwrap().first_bad,
            Some(first_bad),
            "{change}"
        );
    }
}

/// Moving text from one column to the next must not give the same hash.
#[tokio::test]
async fn fields_cannot_run_into_each_other() {
    let db = migrated_database().await;
    audit::append(
        &db.pool,
        NewEntry {
            event: "ab",
            actor_id: None,
            subject_type: Some("c"),
            subject_id: None,
            details: b"{}",
        },
    )
    .await
    .unwrap();
    run(&db, "UPDATE audit_log SET event = 'a', subject_type = 'bc'").await;
    assert_eq!(audit::verify(&db.pool).await.unwrap().first_bad, Some(1));
}
