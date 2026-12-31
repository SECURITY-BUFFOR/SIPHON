//! Parts of pages and emails that somebody keeps to use them again.

use std::io::Write;
use std::slice::from_ref;

use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n made up";
const OTHER: &[u8] = b"\x89PNG\r\n\x1a\n another one";
const CARD: &str = "<style>.look-1:hover { background: url(img/logo.png) }</style>\
    <div class=\"look-1\" onclick=\"x()\"><img src=\"img/logo.png\"><img src=\"img/none.png\">\
    <script>x()</script><p>{{ company.name }}</p></div>";
/// The same without what runs.
const KEPT: &str = "<style>.look-1:hover { background: url(img/logo.png) }</style>\
    <div class=\"look-1\"><img src=\"img/logo.png\"><img src=\"img/none.png\"><p>{{ company.name }}</p></div>";

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}")).into()
}

async fn sql(app: &TestApp, change: &str) {
    let done = sqlx::raw_sql(change).execute(&app.ctx.db.pool).await;
    done.unwrap();
}

/// Somebody who changes the library and has nothing to do with any company.
async fn editor(app: &TestApp) -> Client {
    let (name, password) = app.user(false).await;
    let change = format!("UPDATE users SET is_library_editor = true WHERE username = '{name}'");
    sql(app, &change).await;
    app.sign_in(&name, &password).await
}

/// A scenario with a page; returns their addresses.
async fn page(who: &mut Client, list: &str) -> (String, String) {
    let (status, s) = who.post(list, json!({"name": "Survey"})).await;
    assert_eq!(status, StatusCode::CREATED, "{s}");
    let scenario = format!("/api/v1/scenarios/{}", text(&s["id"]));
    let body = json!({"name": "One", "html": "<p>Hello</p>"});
    let (status, page) = who.post(&format!("{scenario}/import"), body).await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    let one = format!("{scenario}/stages/{}", text(&page["id"]));
    (scenario, one)
}

async fn put(who: &mut Client, page: &str, path: &str, data: &[u8]) {
    let url = format!("{page}/files?path={path}");
    let (status, v) = who.upload(&url, "file", "file", data).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
}

async fn keep(who: &mut Client, page: &str, name: &str) -> Value {
    let body = json!({"name": name, "html": CARD});
    let (status, made) = who.post(&format!("{page}/blocks"), body).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    made
}

async fn bring(who: &mut Client, page: &str, block: &Value) -> (StatusCode, Value) {
    let url = format!("{page}/blocks/{}/use", text(&block["id"]));
    who.post(&url, json!({})).await
}

async fn blocks(who: &mut Client, scenario: &str, kind: &str) -> Vec<Value> {
    let (status, list) = who.get(&format!("{scenario}/blocks?for={kind}")).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list.as_array().unwrap().clone()
}

/// The files of a page, by path, with what is in them.
async fn files(who: &mut Client, page: &str) -> Vec<(String, Vec<u8>)> {
    let (_, list) = who.get(&format!("{page}/files")).await;
    let mut all = Vec::new();
    for f in list.as_array().unwrap() {
        let url = format!("{page}/files/{}", text(&f["id"]));
        all.push((text(&f["path"]), who.download(&url).await));
    }
    all
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn scenarios(company: Uuid) -> String {
    format!("/api/v1/companies/{company}/scenarios")
}

#[tokio::test]
async fn a_block_goes_to_another_page_with_its_pictures() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let (scenario, one) = page(&mut op, &scenarios(acme)).await;
    put(&mut op, &one, "img/logo.png", PNG).await;
    put(&mut op, &one, "img/unused.png", OTHER).await;
    let made = keep(&mut op, &one, "  Our card ").await;
    assert_eq!(made["name"], "Our card");
    assert_eq!(
        (&made["library"], &made["can_change"], &made["tag"]),
        (&json!(false), &json!(true), &json!("div"))
    );
    // Only what it needs comes along.
    assert_eq!(app.stored_file_count().await, 3);
    assert_eq!(blocks(&mut op, &scenario, "page").await, from_ref(&made));
    assert!(blocks(&mut op, &scenario, "email").await.is_empty());

    // It is its own: what happens to the first page does not matter.
    let (status, _) = op.delete(&scenario).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(app.stored_file_count().await, 1);
    let (scenario, two) = page(&mut op, &scenarios(acme)).await;
    let (status, used) = bring(&mut op, &two, &made).await;
    assert_eq!(status, StatusCode::OK, "{used}");
    assert_eq!(used["html"], KEPT);
    assert_eq!(used["files"][0]["path"], "img/logo.png", "{used}");
    let there = [("img/logo.png".to_string(), PNG.to_vec())];
    assert_eq!(files(&mut op, &two).await, there);
    // The page itself is changed by whoever saves it.
    let (_, page_now) = op.get(&two).await;
    assert_eq!(page_now["html"], "<p>Hello</p>");
    // Once more: the picture is there already.
    let (_, used) = bring(&mut op, &two, &made).await;
    assert_eq!(used["html"], KEPT);
    assert_eq!(app.stored_file_count().await, 2);

    // Another picture has that name: then all of the block goes into a folder.
    let body = json!({"name": "Three", "html": "<p>x</p>"});
    let (_, three) = op.post(&format!("{scenario}/import"), body).await;
    let three = format!("{scenario}/stages/{}", text(&three["id"]));
    put(&mut op, &three, "img/logo.png", OTHER).await;
    let moved = KEPT
        .replace("url(img/logo.png)", "url(our-card/img/logo.png)")
        .replace("\"img/logo.png", "\"our-card/img/logo.png");
    for _ in 0..2 {
        let (status, used) = bring(&mut op, &three, &made).await;
        assert_eq!(status, StatusCode::OK, "{used}");
        assert_eq!(
            text(&used["html"]).replace('\'', "").replace(
                "url(\"our-card/img/logo.png\")",
                "url(our-card/img/logo.png)"
            ),
            moved
        );
        let there = [
            ("img/logo.png".to_string(), OTHER.to_vec()),
            ("our-card/img/logo.png".to_string(), PNG.to_vec()),
        ];
        assert_eq!(files(&mut op, &three).await, there);
    }

    // It gets another name, and goes with its file.
    let url = format!("{scenario}/blocks/{}", text(&made["id"]));
    let (status, v) = op.patch(&url, json!({"name": "Card"})).await;
    assert_eq!(
        (status, &v["name"]),
        (StatusCode::OK, &json!("Card")),
        "{v}"
    );
    let count = app.stored_file_count().await;
    let (status, _) = op.delete(&url).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(app.stored_file_count().await, count - 1);
    assert_eq!(bring(&mut op, &three, &made).await.0, StatusCode::NOT_FOUND);
    assert_eq!(op.delete(&url).await.0, StatusCode::NOT_FOUND);

    let mut admin = app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=block").await;
    let codes: Vec<_> = log["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| text(&e["type"]))
        .collect();
    assert_eq!(
        codes,
        ["block.deleted", "block.updated", "block.created"],
        "{log}"
    );
}

#[tokio::test]
async fn blocks_of_emails_are_apart() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let (scenario, one) = page(&mut op, &scenarios(acme)).await;
    let email = format!("{scenario}/email");
    let (status, v) = op
        .post(
            &format!("{email}/blocks"),
            json!({"name": "x", "html": "<p>x</p>"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    let (status, v) = op.put(&email, json!({"subject": "Hello"})).await;
    assert!(status.is_success(), "{v}");
    put(&mut op, &email, "logo.png", PNG).await;
    let html =
        "<table><tr><td background=\"logo.png\"><a href=\"{{ link }}\">Go</a></td></tr></table>";
    let (status, made) = op
        .post(
            &format!("{email}/blocks"),
            json!({"name": "Button", "html": html}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["tag"], "table");
    assert_eq!(blocks(&mut op, &scenario, "email").await, from_ref(&made));
    assert!(blocks(&mut op, &scenario, "page").await.is_empty());
    assert_eq!(bring(&mut op, &one, &made).await.0, StatusCode::NOT_FOUND);
    let (_, other) = page(&mut op, &scenarios(acme)).await;
    let other = format!("{}/email", other.split("/stages").next().unwrap());
    op.put(&other, json!({"subject": "Hello"})).await;
    let (status, used) = bring(&mut op, &other, &made).await;
    assert_eq!(
        (status, &used["html"]),
        (StatusCode::OK, &json!(html)),
        "{used}"
    );
    assert_eq!(
        files(&mut op, &other).await,
        [("logo.png".to_string(), PNG.to_vec())]
    );
}

/// They have a size and a place on a page, which emails know nothing about.
#[tokio::test]
async fn blocks_of_attachments_are_apart() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let (scenario, one) = page(&mut op, &scenarios(acme)).await;
    let email = format!("{scenario}/email");
    let (status, v) = op.put(&email, json!({"subject": "Hello"})).await;
    assert!(status.is_success(), "{v}");
    put(&mut op, &email, "logo.png", PNG).await;
    let html =
        "<div style=\"position: absolute; left: 20mm; top: 30mm\"><img src=\"logo.png\"></div>";
    let url = format!("{email}/blocks");
    let body = json!({"name": "Head", "html": html, "for": "file"});
    let (status, made) = op.post(&url, body).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    // Those of emails have names of their own.
    let body = json!({"name": "Head", "html": "<p>x</p>"});
    assert_eq!(op.post(&url, body).await.0, StatusCode::CREATED);
    let body = json!({"name": "New", "html": "<p>x</p>", "for": "page"});
    assert_eq!(op.post(&url, body).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(blocks(&mut op, &scenario, "file").await, from_ref(&made));
    assert_eq!(blocks(&mut op, &scenario, "email").await.len(), 1);
    assert_eq!(bring(&mut op, &one, &made).await.0, StatusCode::NOT_FOUND);

    let (other, _) = page(&mut op, &scenarios(acme)).await;
    let other = format!("{other}/email");
    op.put(&other, json!({"subject": "Hello"})).await;
    let (status, used) = bring(&mut op, &other, &made).await;
    assert_eq!(
        (status, &used["html"]),
        (StatusCode::OK, &json!(html)),
        "{used}"
    );
    let there = [("logo.png".to_string(), PNG.to_vec())];
    assert_eq!(files(&mut op, &other).await, there);
}

#[tokio::test]
async fn everybody_has_the_blocks_of_the_library_and_only_their_own_others() {
    let app = TestApp::new().await;
    let (acme, globex) = (app.company("Acme").await, app.company("Globex").await);
    let mut op = app.member(acme, &["operator"]).await;
    let mut stranger = app.member(globex, &["operator"]).await;
    let mut ed = editor(&app).await;
    let (scenario, one) = page(&mut op, &scenarios(acme)).await;
    let (elsewhere, theirs) = page(&mut stranger, &scenarios(globex)).await;
    let (entry, shared) = page(&mut ed, "/api/v1/library").await;
    let ours = keep(&mut op, &one, "Ours").await;
    put(&mut ed, &shared, "img/logo.png", PNG).await;
    let public = keep(&mut ed, &shared, "For all").await;
    assert_eq!(
        (&public["library"], &public["can_change"]),
        (&json!(true), &json!(true))
    );

    // Those of the company first.
    let mut seen = public.clone();
    seen["can_change"] = json!(false);
    assert_eq!(
        blocks(&mut op, &scenario, "page").await,
        [ours.clone(), seen.clone()]
    );
    assert_eq!(blocks(&mut stranger, &elsewhere, "page").await, [seen]);
    assert_eq!(blocks(&mut ed, &entry, "page").await, from_ref(&public));
    assert_eq!(bring(&mut op, &one, &public).await.0, StatusCode::OK);

    let at = |scenario: &str, block: &Value| format!("{scenario}/blocks/{}", text(&block["id"]));
    let name = json!({"name": "New"});
    // The library is changed by its editors, wherever somebody meets its blocks.
    assert_eq!(
        op.patch(&at(&scenario, &public), name.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        op.delete(&at(&scenario, &public)).await.0,
        StatusCode::FORBIDDEN
    );
    // Nobody hears of a block of another company.
    for (who, scenario, page) in [
        (&mut stranger, &elsewhere, &theirs),
        (&mut ed, &entry, &shared),
    ] {
        assert_eq!(bring(who, page, &ours).await.0, StatusCode::NOT_FOUND);
        assert_eq!(
            who.patch(&at(scenario, &ours), name.clone()).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            who.delete(&at(scenario, &ours)).await.0,
            StatusCode::NOT_FOUND
        );
    }
    let requests = |scenario: &str, page: &str, block: &Value| {
        [
            (Method::GET, format!("{scenario}/blocks?for=page"), None),
            (
                Method::POST,
                format!("{page}/blocks"),
                Some(json!({"name": "x", "html": "<p>x</p>"})),
            ),
            (
                Method::POST,
                format!("{page}/blocks/{}/use", text(&block["id"])),
                Some(json!({})),
            ),
            (
                Method::PATCH,
                at(scenario, block),
                Some(json!({"name": "x"})),
            ),
            (Method::DELETE, at(scenario, block), None),
        ]
    };
    let mut viewer = app.member(acme, &["viewer", "reviewer"]).await;
    for (method, url, body) in requests(&scenario, &one, &ours) {
        let (status, _, _) = viewer.call(method.clone(), &url, body.clone(), &[]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {url}");
        let (status, _, _) = stranger.call(method.clone(), &url, body, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {url}");
    }
    // Operators read the library, but keep nothing there.
    for (method, url, body) in requests(&entry, &shared, &public) {
        let (status, _, _) = op.call(method.clone(), &url, body, &[]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {url}");
    }

    // With the company its blocks are gone, and those of the library stay.
    let mut admin = app.admin().await;
    let (status, v) = admin.delete(&format!("/api/v1/companies/{acme}")).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    let left: Vec<String> = sqlx::query_scalar("SELECT name FROM blocks")
        .fetch_all(&app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(left, ["For all"]);
    assert_eq!(app.stored_file_count().await, 2);
}

#[tokio::test]
async fn what_cannot_be_done_leaves_nothing_behind() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let (scenario, one) = page(&mut op, &scenarios(acme)).await;
    put(&mut op, &one, "img/logo.png", PNG).await;
    let url = format!("{one}/blocks");
    let made = keep(&mut op, &one, "Card").await;
    let count = app.stored_file_count().await;
    for (body, field, says) in [
        (json!({"html": CARD}), "name", "Enter a name."),
        (json!({"name": " ", "html": CARD}), "name", "Enter a name."),
        (
            json!({"name": "card", "html": CARD}),
            "name",
            "There is a block with this name already. Choose another name.",
        ),
        (json!({"name": "x"}), "html", "There is nothing to keep."),
        (
            json!({"name": "x", "html": "<script>x</script>"}),
            "html",
            "There is nothing to keep.",
        ),
        (
            json!({"name": "x", "html": "x".repeat(200 * 1024 + 1)}),
            "html",
            "A block can have up to 200 KB of HTML. Keep a smaller part.",
        ),
        (
            json!({"name": "x", "html": 5}),
            "html",
            "This must be text.",
        ),
    ] {
        let (status, v) = op.post(&url, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert_eq!(v[field], json!([says]), "{v}");
    }
    assert_eq!(app.stored_file_count().await, count);
    let (_, v) = op.get(&format!("{scenario}/blocks?for=other")).await;
    assert_eq!(
        v["for"],
        json!(["Choose one of: page, email, file."]),
        "{v}"
    );

    // Two people keep something under one name in the same moment.
    let mut second = app.member(acme, &["operator"]).await;
    let body = json!({"name": "Twice", "html": CARD});
    let (a, b) = tokio::join!(op.post(&url, body.clone()), second.post(&url, body));
    let mut both = [a.0, b.0];
    both.sort();
    assert_eq!(both, [StatusCode::CREATED, StatusCode::BAD_REQUEST]);
    assert_eq!(app.stored_file_count().await, count + 1);
    // And the name of another one is taken.
    let (status, v) = op
        .patch(
            &format!("{scenario}/blocks/{}", text(&made["id"])),
            json!({"name": "TWICE"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");

    // They use the block in the same page in the same moment: its picture comes once.
    let (_, shared) = page(&mut op, &scenarios(acme)).await;
    let (a, b) = tokio::join!(
        bring(&mut op, &shared, &made),
        bring(&mut second, &shared, &made)
    );
    assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK), "{a:?} {b:?}");
    assert_eq!(files(&mut op, &shared).await.len(), 1);
    assert_eq!(app.stored_file_count().await, count + 2);

    // A page that has all the files it can have.
    let paths: Vec<String> = (0..200).map(|n| format!("p{n}.png")).collect();
    let pictures: String = paths.iter().map(|p| format!("<img src={p}>")).collect();
    let mut all = vec![("page.html", pictures.as_bytes())];
    all.extend(paths.iter().map(|p| (p.as_str(), PNG)));
    let import = format!("{scenario}/import");
    let (status, full) = op.upload(&import, "file", "p.zip", &zip(&all)).await;
    assert_eq!(status, StatusCode::CREATED, "{full}");
    let full = format!("{scenario}/stages/{}", text(&full["id"]));
    let count = app.stored_file_count().await;
    let (status, v) = bring(&mut op, &full, &made).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["detail"], "Up to 200 files are possible here.", "{v}");
    assert_eq!(app.stored_file_count().await, count);

    // Its picture is lost: that is said, and the page stays as it was.
    let key: String = sqlx::query_scalar("SELECT storage_key FROM stored_files s JOIN block_files f ON f.file_id = s.id JOIN blocks b ON b.id = f.block_id WHERE b.name = 'Card'")
        .fetch_one(&app.ctx.db.pool).await.unwrap();
    app.ctx.files.put(&key, OTHER).await.unwrap();
    let (_, empty) = page(&mut op, &scenarios(acme)).await;
    let (status, v) = bring(&mut op, &empty, &made).await;
    assert!(status.is_server_error(), "{status} {v}");
    assert!(files(&mut op, &empty).await.is_empty());

    // A hundred are enough for a company.
    sql(&app, &format!("INSERT INTO blocks (id, company_id, kind, name, tag, html) SELECT gen_random_uuid(), '{acme}', 'page', 'n' || n, 'p', 'x' FROM generate_series(1, 98) n")).await;
    let (status, v) = op
        .post(&url, json!({"name": "One more", "html": CARD}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["detail"]).contains("up to 100 blocks"), "{v}");
}
