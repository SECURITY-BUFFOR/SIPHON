//! The test page of a web address: two stages that show whether everything works, before a
//! campaign has pages of its own. They are neutral: strangers can see them, too.

use uuid::{Uuid, uuid};

pub struct TestStage {
    pub id: Uuid,
    /// For operators.
    pub name: &'static str,
    pub slug: &'static str,
    pub page: &'static str,
    /// Nothing of it is kept, because only links for trying lead here.
    pub fields: &'static [&'static str],
}

pub const STAGES: [TestStage; 2] = [
    TestStage {
        id: uuid!("5f0c1c52-8d1e-4d0f-9a57-0d6f3f6f0a01"),
        name: "Test page",
        slug: "test",
        fields: &["answer"],
        page: r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Test page</title>
<style>
body { font: 16px/1.5 system-ui, sans-serif; max-width: 26rem; margin: 12vh auto; padding: 0 1rem; }
label { display: block; margin: 1rem 0 .25rem; }
input, button { font: inherit; padding: .5rem .75rem; box-sizing: border-box; }
input { width: 100%; }
button { margin-top: 1rem; }
</style>
</head>
<body>
<h1>Test page</h1>
<p>Nothing typed here is kept.</p>
<form method="post">
<label for="answer">Type anything</label>
<input id="answer" name="answer" autocomplete="off" autofocus>
<button type="submit">Send</button>
</form>
</body>
</html>
"#,
    },
    TestStage {
        id: uuid!("5f0c1c52-8d1e-4d0f-9a57-0d6f3f6f0a02"),
        name: "Last page",
        slug: "done",
        fields: &[],
        page: r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Test page</title>
<style>
body { font: 16px/1.5 system-ui, sans-serif; max-width: 26rem; margin: 12vh auto; padding: 0 1rem; }
</style>
</head>
<body>
<h1>It works</h1>
<p>You can close this page.</p>
</body>
</html>
"#,
    },
];
