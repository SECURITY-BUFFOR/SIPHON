//! Backups: everything comes back on another server, and a restore that cannot work changes
//! nothing.

use std::path::{Path, PathBuf};

use http::StatusCode;
use serde_json::json;
use siphon_core::{backup, library};
use siphon_db::sqlx;

mod common;
use common::*;

/// The complete backups in the folder, oldest first, and everything else in it.
fn folder(app: &TestApp) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut all: Vec<PathBuf> = std::fs::read_dir(&app.ctx.settings.backup_dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    all.sort();
    all.into_iter()
        .partition(|p| p.extension().is_some_and(|e| e == "siphonbak"))
}

async fn refusal(app: &TestApp, file: &Path) -> String {
    backup::restore(&app.ctx, file, TEST_BACKUP_KEY)
        .await
        .unwrap_err()
        .message()
}

#[tokio::test]
async fn everything_is_there_again_on_a_new_server() {
    let old = TestApp::new().await;
    let acme = old.company("Acme").await;
    let id = old.engagement(acme).await;
    let (name, password) = old.user(true).await;
    old.sign_in(&name, &password).await;
    let file = backup::create_in_dir(&old.ctx, "test").await.unwrap();

    let new = TestApp::with_keys_of(&old).await;
    // Something that is there already and must be gone afterwards.
    let before = new.company("Before").await;
    new.engagement(before).await;
    let summary = backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    assert_eq!(
        (&summary["files"], &summary["missing_files"]),
        (&json!(1), &json!(0))
    );
    assert_eq!(new.stored_file_count().await, 1);

    let mut op = new.member(acme, &["operator"]).await;
    let (_, e) = op.get(&format!("/api/v1/engagements/{id}")).await;
    assert_eq!(e["state"], "running", "{e}");
    assert_eq!(e["approver"]["name"], "Anna Kowalska");
    let auth = e["scope_authorization"].as_str().unwrap();
    let url = format!("/api/v1/engagements/{id}/authorizations/{auth}/file");
    assert_eq!(op.download(&url).await, TEST_AUTHORIZATION);
    let chain = siphon_db::audit::verify(&new.ctx.db.pool).await.unwrap();
    assert_eq!(chain.first_bad, None);
    assert!(new.epoch().await > old.epoch().await);

    let mut admin = new.confirmed(&name, &password).await;
    let (status, _) = admin
        .post("/api/v1/users/self/admin/enable", json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = admin.get("/api/v1/companies").await;
    assert_eq!(list["results"].as_array().unwrap().len(), 1, "{list}");
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=backup.restored")
        .await;
    assert_eq!(log["results"].as_array().unwrap().len(), 1);

    // Again on the same server, which has the same time: the number still grows.
    let epoch = new.epoch().await;
    backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    assert!(new.epoch().await > epoch);
}

#[tokio::test]
async fn scenarios_come_back_with_their_files() {
    let old = TestApp::new().await;
    let acme = old.company("Acme").await;
    let mut op = old.member(acme, &["operator"]).await;
    let body = json!({"name": "Remote work"});
    let (_, s) = op
        .post(&format!("/api/v1/companies/{acme}/scenarios"), body)
        .await;
    let url = format!("/api/v1/scenarios/{}", s["id"].as_str().unwrap());
    for name in ["One", "Two"] {
        let html = "<h1>Zażółć</h1><img src=a.png><form><input name=a><button>x</button></form>";
        let (status, _) = op
            .post(
                &format!("{url}/import"),
                json!({"name": name, "html": html}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let (_, before) = op.get(&url).await;
    let page = format!(
        "{url}/stages/{}",
        before["stages"][0]["id"].as_str().unwrap()
    );
    let (_, file) = op
        .upload(
            &format!("{page}/files?path=a.png"),
            "file",
            "a.png",
            b"\x89PNG",
        )
        .await;
    let (_, page_before) = op.get(&page).await;
    let file = format!("{page}/files/{}", file["id"].as_str().unwrap());

    let backup = backup::create_in_dir(&old.ctx, "test").await.unwrap();
    let new = TestApp::with_keys_of(&old).await;
    backup::restore(&new.ctx, &backup, TEST_BACKUP_KEY)
        .await
        .unwrap();
    let mut op = new.member(acme, &["operator"]).await;
    let (_, after) = op.get(&url).await;
    assert_eq!(after["stages"], before["stages"]);
    assert_eq!(op.get(&page).await.1, page_before);
    assert_eq!(op.download(&file).await, b"\x89PNG");
    assert_eq!(new.stored_file_count().await, 1);
}

#[tokio::test]
async fn the_library_comes_back() {
    let old = TestApp::new().await;
    library::begin(&old.ctx).await.unwrap();
    let (name, password) = old.user(false).await;
    let editor = "UPDATE users SET is_library_editor = true WHERE username = $1";
    let editor = sqlx::query(editor).bind(&name).execute(&old.ctx.db.pool);
    editor.await.unwrap();
    let mut ed = old.sign_in(&name, &password).await;
    let (_, entry) = ed
        .post("/api/v1/library", json!({"name": "Made here"}))
        .await;
    let url = format!("/api/v1/scenarios/{}", entry["id"].as_str().unwrap());
    let body = json!({"name": "One", "html": "<img src=a.png>"});
    let (_, page) = ed.post(&format!("{url}/import"), body).await;
    let page = format!("{url}/stages/{}", page["id"].as_str().unwrap());
    let picture = format!("{page}/files?path=a.png");
    let (status, _) = ed.upload(&picture, "file", "a.png", b"\x89PNG").await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, before) = ed.get("/api/v1/library").await;
    let file = backup::create_in_dir(&old.ctx, "test").await.unwrap();

    let new = TestApp::with_keys_of(&old).await;
    let restored = backup::restore(&new.ctx, &file, TEST_BACKUP_KEY).await;
    assert_eq!(restored.unwrap()["missing_files"], 0);
    // The server starts again.
    library::begin(&new.ctx).await.unwrap();
    let mut ed = new.sign_in(&name, &password).await;
    let (_, after) = ed.get("/api/v1/library").await;
    assert_eq!(after, before);
    assert_eq!(after.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn sessions_end_with_a_restore() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut viewer = app.member(acme, &["viewer"]).await;
    let file = backup::create_in_dir(&app.ctx, "test").await.unwrap();
    assert_eq!(viewer.get("/api/v1/users/self").await.0, StatusCode::OK);
    backup::restore(&app.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    assert_eq!(
        viewer.get("/api/v1/users/self").await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_restore_that_cannot_work_changes_nothing() {
    let old = TestApp::new().await;
    let acme = old.company("Acme").await;
    old.engagement(acme).await;
    let file = backup::create_in_dir(&old.ctx, "test").await.unwrap();
    let whole = std::fs::read(&file).unwrap();
    let mut damaged = whole.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 1;
    let damaged_file = file.with_extension("damaged");
    std::fs::write(&damaged_file, damaged).unwrap();
    let cut_file = file.with_extension("cut");
    std::fs::write(&cut_file, &whole[..whole.len() - 40]).unwrap();

    let other_keys = TestApp::new().await;
    let kept = other_keys.company("Kept").await;
    other_keys.engagement(kept).await;
    let mut admin = other_keys.admin().await;
    for (path, key, says) in [
        (
            &file,
            TEST_BACKUP_KEY,
            "This backup was made with other encryption keys. Put the ENCRYPTION_KEYS of the old server into app.env.",
        ),
        (&file, "wrong-key-wrong-key-wrong", "wrong BACKUP_KEY"),
        (&damaged_file, TEST_BACKUP_KEY, "damaged"),
        (&cut_file, TEST_BACKUP_KEY, "damaged"),
    ] {
        let refused = backup::restore(&other_keys.ctx, path, key)
            .await
            .unwrap_err();
        assert!(refused.message().contains(says), "{}", refused.message());
        let (status, _) = admin.get(&format!("/api/v1/companies/{kept}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(other_keys.stored_file_count().await, 1);
    }
}

#[tokio::test]
async fn a_restore_that_fails_while_loading_changes_nothing() {
    let old = TestApp::new().await;
    let acme = old.company("Acme").await;
    old.engagement(acme).await;
    // Data that the new server cannot take.
    sqlx::query("ALTER TABLE companies DROP CONSTRAINT companies_name_not_blank")
        .execute(&old.ctx.db.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE companies SET name = ''")
        .execute(&old.ctx.db.pool)
        .await
        .unwrap();
    let file = backup::create_in_dir(&old.ctx, "test").await.unwrap();

    let new = TestApp::with_keys_of(&old).await;
    let kept = new.company("Kept").await;
    new.engagement(kept).await;
    assert!(
        backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
            .await
            .is_err()
    );
    let mut viewer = new.member(kept, &["viewer"]).await;
    let (status, _) = viewer.get(&format!("/api/v1/companies/{kept}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        new.stored_file_count().await,
        1,
        "no files of the backup stay"
    );
}

#[tokio::test]
async fn a_backup_from_an_older_version_restores_on_a_new_install() {
    let first = siphon_db::MIGRATIONS.iter().next().unwrap().version;
    let old = TestApp::at_version(first).await;
    let password = "Some-Pass-2026!";
    let name = old.stored_user(false, Some(password)).await.username;
    let file = backup::create_in_dir(&old.ctx, "test").await.unwrap();

    let new = TestApp::with_keys_of(&old).await;
    new.user(true).await;
    backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    assert!(new.ctx.db.migrations_applied().await.unwrap());
    let mut c = new.sign_in(&name, password).await;
    let (status, _) = c.get("/api/v1/companies").await;
    assert_eq!(status, StatusCode::OK);

    let used = TestApp::with_keys_of(&old).await;
    let kept = used.company("Kept").await;
    assert_eq!(
        refusal(&used, &file).await,
        "This backup comes from an older version. Restore it on a new installation."
    );
    let mut viewer = used.member(kept, &["viewer"]).await;
    let (status, _) = viewer.get(&format!("/api/v1/companies/{kept}")).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_backup_from_a_newer_version_is_refused() {
    let newer = TestApp::new().await;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
         VALUES (99991231000000, 'later', true, '', 0)",
    )
    .execute(&newer.ctx.db.pool)
    .await
    .unwrap();
    let file = backup::create_in_dir(&newer.ctx, "test").await.unwrap();
    let app = TestApp::with_keys_of(&newer).await;
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        refusal(&app, &file).await,
        format!("This backup comes from a newer version. Install SIPHON {version} or later first.")
    );
}

#[tokio::test]
async fn old_nightly_files_are_removed_and_half_written_ones_never_appear() {
    let app = TestApp::with(|s| s.backup_keep = 3).await;
    let acme = app.company("Acme").await;
    app.engagement(acme).await;
    std::fs::create_dir_all(&app.ctx.settings.backup_dir).unwrap();
    let foreign = app.ctx.settings.backup_dir.join("notes.txt");
    std::fs::write(&foreign, "not a backup").unwrap();
    let mut made = Vec::new();
    for _ in 0..5 {
        made.push(backup::create_in_dir(&app.ctx, "nightly").await.unwrap());
    }
    let (complete, rest) = folder(&app);
    assert_eq!(complete, made[2..]);
    assert_eq!(rest, std::slice::from_ref(&foreign));

    // Reading a file fails in the middle of writing.
    let shard = std::fs::read_dir(&app.ctx.settings.media_root)
        .unwrap()
        .next()
        .unwrap();
    let stored = std::fs::read_dir(shard.unwrap().path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::remove_file(&stored).unwrap();
    std::fs::create_dir(&stored).unwrap();
    assert!(backup::create_in_dir(&app.ctx, "nightly").await.is_err());
    assert_eq!(folder(&app), (complete, vec![foreign]));

    // A file that is gone does not stop the backup of everything else, but it is counted.
    std::fs::remove_dir(&stored).unwrap();
    let file = backup::create_in_dir(&app.ctx, "nightly").await.unwrap();
    let new = TestApp::with_keys_of(&app).await;
    let summary = backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    assert_eq!(summary["missing_files"], 1, "{summary}");
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_server_account_can_read_backups() {
    use std::os::unix::fs::PermissionsExt;
    let app = TestApp::new().await;
    let file = backup::create_in_dir(&app.ctx, "test").await.unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[tokio::test]
async fn administrators_are_told_when_backups_stop() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let notes = "/api/v1/users/self/notifications";
    backup::create_in_dir(&app.ctx, "nightly").await.unwrap();
    backup::remind(&app.ctx).await.unwrap();
    assert_eq!(admin.get(notes).await.1, json!([]));
    sqlx::query("UPDATE backup_log SET created = now() - interval '49 hours'")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    backup::remind(&app.ctx).await.unwrap();
    let (_, list) = admin.get(notes).await;
    assert_eq!(list[0]["type"], "backup_missing", "{list}");
}

#[tokio::test]
async fn a_backup_can_be_downloaded_with_the_key() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut viewer = app.member(acme, &["viewer"]).await;
    let url = "/api/v1/utils/backup";
    let key = json!({"key": TEST_BACKUP_KEY});
    assert_eq!(viewer.get(url).await.0, StatusCode::FORBIDDEN);
    assert_eq!(viewer.post(url, key.clone()).await.0, StatusCode::FORBIDDEN);

    let mut admin = app.admin().await;
    let (status, _) = admin.post(url, json!({"key": "wrong"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let body = key.to_string().into_bytes();
    let (status, bytes, _) = admin
        .send(
            http::Method::POST,
            url,
            body,
            &[("content-type", "application/json")],
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let file = app.dir().join("downloaded");
    std::fs::write(&file, bytes).unwrap();
    let new = TestApp::with_keys_of(&app).await;
    backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    let (_, state) = admin.get(url).await;
    assert_eq!(state["configured"], true);
    assert!(state["last_backup"].is_string(), "{state}");
    let (_, logs) = admin.get("/api/v1/utils/backuplogs").await;
    assert_eq!(logs["results"][0]["type"], "backup");
}

#[tokio::test]
async fn nothing_readable_lies_in_the_backup_folder_meanwhile() {
    let app = TestApp::new().await;
    app.company("Acme").await;
    backup::create_in_dir(&app.ctx, "first").await.unwrap();
    // Reading the rows waits for this table, so the backup stops half way.
    let mut hold = app.ctx.db.pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE users IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *hold)
        .await
        .unwrap();
    let ctx = app.ctx.clone();
    let second = tokio::spawn(async move { backup::create_in_dir(&ctx, "second").await });
    let waits = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE NOT granted)";
    while !sqlx::query_scalar::<_, bool>(waits)
        .fetch_one(&app.ctx.db.pool)
        .await
        .unwrap()
    {
        assert!(!second.is_finished());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (complete, rest) = folder(&app);
    assert_eq!((complete.len(), rest), (1, vec![]));
    hold.commit().await.unwrap();
    second.await.unwrap().unwrap();
    assert_eq!(folder(&app).0.len(), 2);
}

#[tokio::test]
async fn a_lost_file_is_reported_and_the_backups_that_have_it_stay() {
    let app = TestApp::with(|s| s.backup_keep = 2).await;
    let acme = app.company("Acme").await;
    app.engagement(acme).await;
    let mut admin = app.admin().await;
    let notes = "/api/v1/users/self/notifications";
    let page = "/api/v1/utils/backup";
    let whole = backup::create_in_dir(&app.ctx, "nightly").await.unwrap();
    assert_eq!(admin.get(page).await.1["missing_files"], 0);
    assert_eq!(admin.get(notes).await.1, json!([]));

    std::fs::remove_dir_all(&app.ctx.settings.media_root).unwrap();
    for _ in 0..3 {
        backup::create_in_dir(&app.ctx, "nightly").await.unwrap();
    }
    assert_eq!(admin.get(page).await.1["missing_files"], 1);
    let (_, list) = admin.get(notes).await;
    assert_eq!(list[0]["type"], "files_missing", "{list}");
    assert!(whole.exists(), "the only backup that has the file");

    // Once nothing is missing any more, old backups go again.
    sqlx::query("DELETE FROM engagements")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM stored_files")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    backup::create_in_dir(&app.ctx, "nightly").await.unwrap();
    assert_eq!(folder(&app).0.len(), 2);
}
