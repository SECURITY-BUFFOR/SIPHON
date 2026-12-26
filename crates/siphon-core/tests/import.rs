//! Importing pages: what becomes of real ones.

use std::io::Write;

use siphon_core::ApiError;
use siphon_core::pages::{Brand, Files, Imported, Script, View, import, inspect, render};
use siphon_protocol::rules::Handling;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const MB: usize = 1024 * 1024;

fn html(text: &str) -> Imported {
    import("page.html", text.as_bytes(), None).unwrap()
}

/// The page inside of `<body>`.
fn body(text: &str) -> String {
    html(&format!("<body>{text}</body>"))
        .html
        .replace("<body>", "")
        .replace("</body>", "")
}

fn refused(name: &str, data: &[u8]) -> String {
    let error = import(name, data, None).map(|i| i.html).unwrap_err();
    assert_eq!(error.status, 400);
    detail(&error)
}

fn detail(error: &ApiError) -> String {
    error.body["detail"].as_str().unwrap().to_string()
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Whether one of the sentences has all of these parts.
fn says(changed: &[String], parts: &[&str]) -> bool {
    changed.iter().any(|s| parts.iter().all(|p| s.contains(p)))
}

#[test]
fn a_login_page_without_its_script_still_sends() {
    let done = html(include_str!("pages/scripted.html"));
    let expected = "<body><form method=\"post\">\n<div id=\"app\">\n\
        <input type=\"text\" id=\"user\" placeholder=\"Login\" name=\"user\">\n\
        <input type=\"password\" id=\"secret\" placeholder=\"Password\" name=\"secret\">\n\
        <button class=\"button\" type=\"submit\">Next</button>\n</div>\n</form></body>";
    assert!(done.html.contains(expected), "{}", done.html);
    for parts in [
        ["“Login”", "“user”"],
        ["“Password”", "“secret”"],
        ["form", "around"],
        ["“Next”", "sends"],
    ] {
        assert!(
            says(&done.report.changed, &parts),
            "{parts:?} {:?}",
            done.report.changed
        );
    }
    let fields: Vec<_> = done
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.label.as_str(), f.handling))
        .collect();
    assert_eq!(
        fields,
        [
            ("user", "Login", Handling::Username),
            ("secret", "Password", Handling::Password)
        ]
    );
    assert_eq!(inspect(&done.html).problems, []);
    assert_eq!(done.name, "Portal");

    // Names are one of a kind.
    let text = body(
        "<form><input><input id=a><input name=a><input name=field_1><button>x</button></form>",
    );
    let names: Vec<_> = inspect(&text).inputs.into_iter().map(|i| i.name).collect();
    assert_eq!(names, ["field_2", "a_2", "a", "field_1"]);
    // Another form stays as it is.
    let two = body(
        "<form id=search><input name=q><button>?</button></form><input name=u><input name=p type=password><button type=button>In</button>",
    );
    assert_eq!(
        two,
        "<form id=search><input name=q><button>?</button></form><input name=u form=\"form_1\"><input name=p type=password form=\"form_1\">\
         <button type=\"submit\" form=\"form_1\">In</button><form id=\"form_1\" method=\"post\"></form>"
    );
    // The last button sends, and buttons come before links.
    for (text, expected) in [
        (
            "<button type=button>Back</button><button type=button>Next</button><a href='javascript:x()'>Help</a>",
            "<button type=\"submit\">Next</button>",
        ),
        (
            "<input type=button value=Next>",
            "<input type=\"submit\" value=Next>",
        ),
        (
            "<div role=button tabindex=0 class=b>Next</div>",
            "<button tabindex=0 class=b type=\"submit\">Next</button>",
        ),
        ("", "<button type=\"submit\">Send</button></form>"),
    ] {
        let done = body(&format!("<form><input name=a>{text}</form>"));
        assert!(done.contains(expected), "{done}");
        assert_eq!(done.matches("submit").count(), 1, "{done}");
    }
    for fine in [
        "<button>x</button>",
        "<input type=submit>",
        "<input type=image src=a.png>",
        "<button type=submit>x</button>",
    ] {
        let text = format!("<form><input name=a>{fine}<button type=button>y</button></form>");
        assert_eq!(body(&text), text);
    }
    let outside = "<form id=f><input name=a></form><button form=f>x</button>";
    assert_eq!(body(outside), outside);
    // What only a script switches on is on.
    let off = html(
        "<body><form><input name=a disabled><button disabled class=b>Go</button></form></body>",
    );
    assert!(
        off.html
            .contains("<input name=a><button class=b>Go</button>"),
        "{}",
        off.html
    );
    assert!(
        says(&off.report.changed, &["switched off"]),
        "{:?}",
        off.report.changed
    );
    // Pages without a body, and forms that nobody closed.
    let bare = html("<!DOCTYPE html><title>x</title><input name=a><button>Go</button>").html;
    assert_eq!(
        bare,
        "<!DOCTYPE html><form method=\"post\"><title>x</title><input name=a><button>Go</button></form>"
    );
    let open = html("<body><form><input name=a></body>").html;
    assert_eq!(
        open,
        "<body><form><input name=a><button type=\"submit\">Send</button></body>"
    );
    // Nothing to fill in, nothing to change.
    let text = "<h1>Thank you</h1><a href='https://example.com'>Home</a>";
    assert_eq!(body(text), text);
}

#[test]
fn a_broken_letter_is_only_one() {
    let text = "<html><head><meta charset=\"utf-8\"><body><p>Zażółć gęślą jaźń";
    for text in [text, "<p>Zażółć gęślą jaźń"] {
        let mut data = text.as_bytes().to_vec();
        data.extend(b" caf\xe9.");
        let done = import("a.html", &data, None).unwrap();
        assert!(
            done.html.contains("Zażółć gęślą jaźń caf\u{fffd}."),
            "{}",
            done.html
        );
    }
}

#[test]
fn letters_stay_right() {
    use encoding_rs::{ISO_8859_2, WINDOWS_1250};
    let text = "<title>Zażółć gęślą jaźń</title><p>ŚĆŻŹ ąęśź";
    let named = |name: &str| format!("<html><head><meta charset=\"{name}\">{text}");
    let old = |name: &str| {
        format!(
            "<html><head><META http-equiv=Content-Type content='text/html; charset={name}'>{text}"
        )
    };
    let utf16 = |text: &str| -> Vec<u8> {
        let units = "\u{feff}".encode_utf16().chain(text.encode_utf16());
        units.flat_map(u16::to_le_bytes).collect()
    };
    let bom = [b"\xef\xbb\xbf", text.as_bytes()].concat();
    for (what, data) in [
        ("UTF-8", named("utf-8").into_bytes()),
        ("UTF-8 without a name", text.as_bytes().to_vec()),
        ("UTF-8 with BOM", bom),
        ("UTF-16", utf16(text)),
        (
            "windows-1250",
            WINDOWS_1250.encode(&named("windows-1250")).0.into_owned(),
        ),
        (
            "ISO-8859-2",
            ISO_8859_2.encode(&old("iso-8859-2")).0.into_owned(),
        ),
        (
            "iso-8859-2 in the first line",
            ISO_8859_2
                .encode(&format!(
                    "<?xml version=\"1.0\" encoding=\"iso-8859-2\"?>\n<html><head>{text}"
                ))
                .0
                .into_owned(),
        ),
        (
            "windows-1250 without a name",
            WINDOWS_1250.encode(text).0.into_owned(),
        ),
        (
            "windows-1250 that says UTF-8",
            WINDOWS_1250.encode(&named("utf-8")).0.into_owned(),
        ),
    ] {
        let done = import("a.html", &data, None).unwrap();
        assert!(done.html.ends_with(text), "{what}: {}", done.html);
        assert_eq!(done.name, "Zażółć gęślą jaźń", "{what}");
    }
    // Styles, too, and names of files as Windows writes them in a ZIP.
    let style = WINDOWS_1250
        .encode("@charset \"windows-1250\"; a::after{content:'żółw'}")
        .0;
    let page = "<link rel=stylesheet href='./Zaloguj%20si%C4%99_files/a.css'>";
    let mut data = zip(&[
        ("Zaloguj siX.html", page.as_bytes()),
        ("Zaloguj siX_files/a.css", &style),
    ]);
    let name = b"Zaloguj siX";
    for at in 0..data.len() - name.len() {
        if data[at..].starts_with(name) {
            data[at + name.len() - 1] = 0xa9; // "ę" in code page 852
        }
    }
    let done = import("a.zip", &data, None).unwrap();
    assert_eq!(done.name, "Zaloguj się");
    let (path, file) = done.files.first_key_value().unwrap();
    assert_eq!(path, "Zaloguj się_files/a.css");
    assert!(
        String::from_utf8(file.data.clone())
            .unwrap()
            .contains("żółw")
    );
}

#[test]
fn a_page_that_hides_itself_is_named() {
    let done = html(include_str!("pages/hidden.html"));
    let sentence =
        "This page hides itself until its script runs. Remove the rule in line 7 to see it.";
    assert!(
        done.report.changed.contains(&sentence.to_string()),
        "{:?}",
        done.report.changed
    );
    let hides = |text: &str| says(&html(text).report.changed, &["hides itself"]);
    for hidden in [
        "<style>a{b:c} body , p{color:red;VISIBILITY : hidden !important}</style>",
        "<style>@media screen { html{opacity:0} }</style>",
        "<body style='display: none'>",
        "<body hidden>",
        "<html style='visibility:hidden'><body>",
        // By a class or another mark, which a script would take away.
        "<style>.wait{display:none}</style><body class='a wait'>x",
        "<style>body.wait, p{display:none}</style><body class=wait>x",
        "<style>html.js-off body{opacity:0}</style><html class=js-off><body>x",
        "<style>:root.a > BODY#b{opacity:0}</style><html class=a><body id=b>x",
        "<style>body[unresolved]{display:none}</style><body unresolved>x",
        "<style>body[data-state=\"loading\"]{display:none}</style><body data-state=loading>x",
        "<style>body:not(.ready){visibility:hidden}</style><body>x",
        "<style>body:not(.ready){visibility:hidden}</style>x",
        // A box around everything.
        "<body><noscript>Turn it on</noscript>\n<div id=app style='display:none'><p>x</p></div><script>1</script>",
        "<body><div></div><main hidden><input name=a><button>x</button></main>",
        "<style>#app{display:none}</style><body><div><div id=app>x</div></div>",
        "<style>div > .cloak{display:none}</style><div><div class=cloak>x",
    ] {
        assert!(hides(hidden), "{hidden}");
    }
    for shown in [
        "<style>body p{display:none} .body{display:none} body.dark{display:none}</style>",
        "<style>@media print { body{display:none} }</style>",
        "<style>/* body{display:none} */ body{opacity:0.9;display:block}</style>",
        "<body style='display:flex'><p style='display:none'>",
        "<body><p style='display:none'>x</p>y",
        "<body><h1>x</h1><div hidden>y</div>",
        "<body><input name=a><div hidden>y</div>",
        "<style>.wait{display:none}</style><body class=ready><p class=wait>x</p>y",
        "<style>html.old body{display:none}</style><html class=new><body>x",
        "<style>body.wait::before, body:hover, .wait p{display:none}</style><body class=wait>x<p>y",
        "<style>body:not(.ready){opacity:0}</style><body class=ready>x",
    ] {
        assert!(!hides(shown), "{shown}");
    }
    let css = b"\nbody{display:none}";
    let page = b"<link rel=stylesheet href=css/a.css>";
    let done = import("a.zip", &zip(&[("a.html", page), ("css/a.css", css)]), None).unwrap();
    assert!(
        says(&done.report.changed, &["line 2 of css/a.css"]),
        "{:?}",
        done.report.changed
    );
    let page = b"<link rel=stylesheet href=css/a.css><body class=wait>x";
    let css = b"a{b:c}\n\n.wait{display:none}";
    let done = import("a.zip", &zip(&[("a.html", page), ("css/a.css", css)]), None).unwrap();
    assert!(
        says(&done.report.changed, &["line 3 of css/a.css"]),
        "{:?}",
        done.report.changed
    );
    // A page that is nothing without its script says so.
    let empty = html("<body><div id=root></div><script src=app.js></script></body>");
    assert!(
        says(&empty.report.changed, &["empty without its script"]),
        "{:?}",
        empty.report.changed
    );
}

#[test]
fn scripts_are_taken_out_and_listed() {
    let page = "<!DOCTYPE html>\n<html ><head><base href='https://login.example.com/'>\
        <meta http-equiv='refresh' content='5;url=https://x.example.com'><meta name=a content=b>\
        <META HTTP-EQUIV=Content-Security-Policy CONTENT=\"default-src 'none'\">\
        <link rel=preconnect href='https://cdn.example.com'>\
        <script src='https://cdn.example.com/a.js' async></script>\
        <script>if (a < b) { c(\"</p>\") }</script></head>\n\
        <body  onload='x()' class=\"b\"><!-- note --><a href=' JavaScript:void(0)' ONCLICK='y()'>x</a>\
        <iframe src='https://ads.example.com'></iframe><object data=a.swf><p>Old</p></object><embed src=a.swf>\
        <form action='https://login.example.com/in' method=post><input name=a><button>Go</button></form>\
        <p>Zażółć</p></body></html>";
    let done = html(page);
    assert_eq!(
        done.html,
        "<!DOCTYPE html>\n<html ><head><meta name=a content=b></head>\n\
         <body class=\"b\"><!-- note --><a href=\"#\">x</a><p>Old</p>\
         <form method=post><input name=a><button>Go</button></form><p>Zażółć</p></body></html>"
    );
    assert_eq!(
        done.report.scripts,
        [
            Script::Address("https://cdn.example.com/a.js".into()),
            Script::Code("if (a < b) { c(\"</p>\") }".into())
        ]
    );
    for part in ["login.example.com", "onclick", "onload", "frame", "refresh"] {
        let changed = &done.report.changed;
        assert!(says(changed, &[part]), "{part}: {changed:?}");
    }
    assert_eq!(done.report.elsewhere, [""; 0]);
    assert_eq!(done.report.missing, [""; 0]);
    let page = "<body><img src='https://a.example.com/x.png'><img src='img/y.png'><p>{{ first_name }}</p></body>\r\n";
    let done = html(page);
    assert_eq!(done.html, page);
    assert_eq!(done.report.changed, [""; 0]);
    assert_eq!(done.report.elsewhere, ["https://a.example.com/x.png"]);
    assert_eq!(done.report.missing, ["img/y.png"]);
}

#[test]
fn what_waited_for_a_script_is_on() {
    let styles = "<link rel=preload as=style href=a.css onload=\"this.rel='stylesheet'\">\
        <link rel=stylesheet media=print href=b.css onload=\"this.media='all'\"><p>x";
    let done = html(styles);
    let expected = "<link rel=\"stylesheet\" href=a.css><link rel=stylesheet href=b.css><p>x";
    assert_eq!(done.html, expected);
    assert_eq!(done.report.missing, ["a.css", "b.css"]);
    let locked = "<form><input name=p readonly onfocus=\"this.removeAttribute('readonly')\">\
        <input name=q readonly><button>x</button></form>";
    let open = "<form><input name=p><input name=q readonly><button>x</button></form>";
    assert_eq!(body(locked), open);
}

#[test]
fn a_zip_from_a_browser_works() {
    let png = b"\x89PNG\r\n\x1a\n rest";
    let page = "<title>Sign in</title><img src=\"./Sign%20in_files/logo\"><script src=\"./Sign in_files/app.js.download\"></script>\
        <link rel=\"stylesheet\" integrity=\"sha384-x\" crossorigin href=\"./Sign in_files/a.css\"><img src='gone.png'>";
    let files: &[(&str, &[u8])] = &[
        ("Sign in.html", page.as_bytes()),
        ("Sign in_files/logo", png),
        (
            "Sign in_files/a.css",
            b"a{b:url(back.jpg);c:url(https://f.example.com/x.woff2);d:url(no.png)}",
        ),
        ("Sign in_files/back.jpg", b"\xff\xd8\xff jpeg"),
        ("Sign in_files/app.js.download", b"go()"),
        ("Sign in_files/saved_resource.html", b"<p>ad"),
        ("Sign in_files/unused.png", png),
        ("__MACOSX/Sign in.html", b"x"),
        (".DS_Store", b"x"),
        ("Sign in_files/.hidden.html", b"x"),
    ];
    let done = import("page.zip", &zip(files), None).unwrap();
    let kinds: Vec<_> = done
        .files
        .iter()
        .map(|(p, f)| (p.as_str(), f.content_type.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("Sign in_files/a.css", "text/css"),
            ("Sign in_files/app.js.download", "text/javascript"),
            ("Sign in_files/back.jpg", "image/jpeg"),
            ("Sign in_files/logo", "image/png"),
        ]
    );
    assert_eq!(done.report.missing, ["Sign in_files/no.png", "gone.png"]);
    assert_eq!(done.report.elsewhere, ["https://f.example.com/x.woff2"]);
    let brand = Brand {
        name: String::new(),
        support_address: String::new(),
        colour: String::new(),
        logo: None,
    };
    let finished = render(&done.html, &done.files, &brand, View::Page).unwrap();
    assert!(finished.contains("data:text/css") && finished.contains("data:image/png"));
    // Its text is another one now, so a browser would refuse it.
    assert!(
        !finished.contains("integrity") && !finished.contains("crossorigin"),
        "{finished}"
    );

    // Several pages: somebody has to choose.
    let several = zip(&[
        (
            "site/one.html",
            b"<title>One</title><img src='../img/a.png'><img src='css/b.png'>",
        ),
        ("site/two.htm", b"<title>Two</title>"),
        ("img/a.png", png),
        ("site/css/b.png", png),
    ]);
    let error = import("a.zip", &several, None).map(|_| ()).unwrap_err();
    assert_eq!(
        (error.status, &error.body["code"]),
        (400, &"choose_page".into())
    );
    assert_eq!(
        error.body["pages"],
        serde_json::json!(["site/one.html", "site/two.htm"])
    );
    let one = import("a.zip", &several, Some("site/one.html")).unwrap();
    assert_eq!(one.name, "One");
    let paths: Vec<_> = one.files.keys().collect();
    assert_eq!(paths, ["css/b.png", "img/a.png"]);
    assert_eq!(one.report.missing, [""; 0]);
    assert_eq!(
        import("a.zip", &several, Some("site/two.htm"))
            .unwrap()
            .name,
        "Two"
    );
    assert_eq!(
        import("a.zip", &several, Some("nope"))
            .map(|_| ())
            .unwrap_err()
            .status,
        400
    );
    assert!(refused("a.zip", &zip(&[("a.png", png)])).contains("no page"));
}

#[test]
fn a_harmful_zip_does_nothing() {
    let page: &[u8] = b"<p>x";
    for name in [
        "../a.png",
        "a/../../b.png",
        "/etc/x.png",
        "C:\\x.png",
        "a\\..\\..\\b.png",
    ] {
        let said = refused("a.zip", &zip(&[("a.html", page), (name, b"x")]));
        assert!(said.contains(name), "{name}: {said}");
    }
    // Two files of one name: the second one could replace the one that somebody looked at.
    let mut twice = zip(&[("a.html", page), ("one.png", b"1"), ("two.png", b"2")]);
    for at in 0..twice.len() - 7 {
        if twice[at..].starts_with(b"two.png") {
            twice[at..at + 3].copy_from_slice(b"one");
        }
    }
    assert!(refused("a.zip", &twice).contains("twice"));
    assert!(refused("a.zip", &zip(&[("a.html", page), ("./a.html", page)])).contains("twice"));

    // It unpacks to far more than it says.
    let size = 41 * MB;
    let mut bomb = zip(&[("a.html", page), ("a.css", &vec![b' '; size])]);
    assert!(bomb.len() < MB);
    assert!(refused("a.zip", &bomb).contains("40 MB"));
    let real = u32::try_from(size).unwrap().to_le_bytes();
    for at in 0..bomb.len() - 4 {
        if bomb[at..].starts_with(&real) {
            bomb[at..at + 4].copy_from_slice(&100_u32.to_le_bytes());
        }
    }
    let said = refused("a.zip", &bomb);
    assert!(said.contains("40 MB") || said.contains("damaged"), "{said}");
    assert!(refused("a.zip", &vec![b'P'; 20 * MB + 1]).contains("20 MB"));
    let many: Vec<String> = (0..2001).map(|i| format!("{i}.png")).collect();
    let many: Vec<(&str, &[u8])> = many.iter().map(|n| (n.as_str(), page)).collect();
    assert!(refused("a.zip", &zip(&many)).contains("2000"));

    // The sign for "encrypted" in both places of a name.
    let mut locked = zip(&[("a.html", page)]);
    let central = locked.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    locked[6] |= 1;
    locked[central + 8] |= 1;
    assert!(refused("a.zip", &locked).contains("password"));
    let whole = zip(&[("a.html", page)]);
    assert!(refused("a.zip", &whole[..whole.len() - 10]).contains("damaged"));

    // One large file, and too many of them.
    let large = vec![1; 2 * MB + 1];
    let said = refused(
        "a.zip",
        &zip(&[("a.html", b"<img src=x.png>"), ("x.png", &large)]),
    );
    assert!(said.contains("x.png") && said.contains("2 MB"), "{said}");
    let names: Vec<String> = (0..201).map(|i| format!("{i}.png")).collect();
    let html: String = names.iter().map(|n| format!("<img src={n}>")).collect();
    let mut files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page)).collect();
    files.push(("a.html", html.as_bytes()));
    assert!(refused("a.zip", &zip(&files)).contains("200"));
}

#[test]
fn placeholders_of_gophish_are_taken_over() {
    let done = html(
        "<body><p>{{.FirstName}} {{ .LastName }} {{.Email}} {{.Position}}</p><a href='{{.URL}}'>x</a>{{.Tracker}}</body>",
    );
    assert_eq!(
        done.html,
        "<body><p>{{ first_name }} {{ last_name }} {{ email }} {{ position }}</p><a href='{{.URL}}'>x</a>{{.Tracker}}</body>"
    );
    let changed = &done.report.changed;
    assert!(says(changed, &["{{.URL}}", "{{.Tracker}}"]), "{changed:?}");
}

#[test]
fn other_files_are_refused_with_advice() {
    let mhtml = b"From: <Saved by Blink>\r\nSnapshot-Content-Location: https://example.com/\r\nMIME-Version: 1.0\r\n";
    for name in ["a.mhtml", "a.MHT", "a.html"] {
        let said = refused(name, mhtml);
        assert!(
            said.contains("no page in this file") && said.contains("ZIP"),
            "{said}"
        );
    }
    for (name, data) in [
        ("a.pdf", &b"%PDF-1.7 \xe2\xe3"[..]),
        ("a.png", b"\x89PNG\r\n\x1a\n\0\0"),
        ("a.html", b"\x89PNG\r\n\x1a\n\0\0"),
        ("a.docx", &zip(&[("word/document.xml", b"<a/>")])),
        ("a.txt", b"Hello"),
        ("a.html", b"\0\0\0"),
    ] {
        let said = refused(name, data);
        assert!(
            said.contains("HTML") || said.contains("no page"),
            "{name}: {said}"
        );
    }
    for empty in [&b""[..], b" \r\n"] {
        assert!(refused("a.html", empty).contains("empty"));
    }
    let large = format!("<p>{}</p>", "x".repeat(MB));
    assert!(refused("a.html", large.as_bytes()).contains("1 MB"));
    // Scripts do not count, because they go.
    let scripts = format!("<p>Hi</p><script>{}</script>", "x".repeat(2 * MB));
    let done = html(&scripts);
    assert_eq!(done.html, "<p>Hi</p>");
    assert!(done.report.scripts.is_empty() && says(&done.report.changed, &["too large"]));
    assert_eq!(
        import("Welcome page.HTM", b"<p>Hi</p>", None).unwrap().name,
        "Welcome page"
    );
    assert_eq!(done.files, Files::new());
}
