//! There is always an active administrator left, whatever happens at the same time.

use siphon_db::users::{self, Profile, SignInWays};
use siphon_db::{Db, DbError, sqlx, testing::migrated_database};
use uuid::Uuid;

async fn administrator(db: &Db, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    let profile = Profile {
        username: name.into(),
        color: "#000000".into(),
        is_active: true,
        is_superuser: true,
        local_login_allowed: true,
        ..Default::default()
    };
    users::insert(&db.pool, id, &profile, Some("hash"))
        .await
        .unwrap();
    id
}

fn passwords() -> SignInWays {
    SignInWays {
        passwords: true,
        providers: Vec::new(),
    }
}

#[tokio::test]
async fn administrators_cannot_remove_each_other_at_the_same_time() {
    let db = migrated_database().await;
    for _ in 0..10 {
        sqlx::query("DELETE FROM users")
            .execute(&db.pool)
            .await
            .unwrap();
        let (a, b) = (administrator(&db, "a").await, administrator(&db, "b").await);
        // Both changes wait for these rows, so they go on at the same moment.
        let mut hold = db.pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM users FOR UPDATE")
            .execute(&mut *hold)
            .await
            .unwrap();
        let demote = |id: Uuid| {
            let db = db.clone();
            tokio::spawn(async move {
                users::change(&db.pool, id, &passwords(), |p| p.is_superuser = false)
                    .await
                    .map(|_| ())
            })
        };
        let delete = |id: Uuid| {
            let db = db.clone();
            tokio::spawn(async move { users::delete(&db.pool, id, &passwords()).await.map(|_| ()) })
        };
        let (one, two) = (demote(a), delete(b));
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        hold.commit().await.unwrap();
        let results = [one.await.unwrap(), two.await.unwrap()];
        let refused = results
            .iter()
            .filter(|r| matches!(r, Err(DbError::LastAdministrator)))
            .count();
        assert_eq!(refused, 1, "{results:?}");
        assert!(results.iter().any(Result::is_ok), "{results:?}");
    }
}
