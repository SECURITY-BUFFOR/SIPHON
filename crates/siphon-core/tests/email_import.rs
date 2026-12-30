//! Emails of scenarios: what becomes of real ones.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use siphon_core::pages::email::{self, Imported, Part};
use siphon_core::pages::{Brand, File, Files, View, import as import_page, render};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsmall";

fn acme() -> Brand {
    Brand {
        name: "Acme".into(),
        support_address: String::new(),
        colour: "#000000".into(),
        logo: None,
    }
}

fn one_picture() -> Files {
    let png = File {
        content_type: "image/png".into(),
        data: PNG.into(),
    };
    [("a.png".to_string(), png)].into()
}

/// The email as it is sent.
fn sent(html: &str) -> String {
    render(html, &one_picture(), &acme(), View::Email).unwrap()
}

/// Lines as emails have them.
fn crlf(text: &str) -> Vec<u8> {
    text.replace('\n', "\r\n").into_bytes()
}

fn import(name: &str, data: &[u8]) -> Imported {
    email::import(name, data, None).unwrap()
}

fn html(text: &str) -> Imported {
    import("mail.html", text.as_bytes())
}

fn says(changed: &[String], parts: &[&str]) -> bool {
    changed.iter().any(|s| parts.iter().all(|p| s.contains(p)))
}

/// What is wrong, as "part line: text".
fn wrong(subject: &str, html: &str, text: &str) -> Vec<String> {
    let found = email::check(subject, html, text, false).into_iter();
    found
        .map(|p| format!("{:?} {}: {}", p.part, p.line, p.text))
        .collect()
}

#[test]
fn an_outlook_email_arrives_whole() {
    let png = STANDARD.encode(PNG);
    let eml = crlf(&format!(
        r#"From: "Dział IT" <it@example.com>
To: anna@example.com
Subject: =?windows-1250?Q?Nowe_zasady_pracy_zdalnej_=96_odpowied=9F?=
Date: Mon, 5 Oct 2026 09:12:00 +0200
MIME-Version: 1.0
Content-Type: multipart/mixed; boundary="outer"

--outer
Content-Type: multipart/related; boundary="rel"; type="multipart/alternative"

--rel
Content-Type: multipart/alternative; boundary="alt"

--alt
Content-Type: text/plain; charset="windows-1250"
Content-Transfer-Encoding: quoted-printable

Dzie=F1 dobry,
odpowied=9F prosz=EA tutaj.

--alt
Content-Type: text/html; charset="windows-1250"
Content-Transfer-Encoding: quoted-printable

<html><body><p style=3D"color:#1f3864">Dzie=F1 dobry, odpowied=9F prosz=EA <=
a href=3D"https://forms.example.com/a?b=3D1&amp;c=3D2">tutaj</a>.</p><img src=
=3D"cid:image001.png@01DB1234.5678" width=3D"120"></body></html>

--alt--

--rel
Content-Type: image/png; name="image001.png"
Content-Transfer-Encoding: base64
Content-ID: <image001.png@01DB1234.5678>

{png}
--rel--

--outer
Content-Type: application/pdf; name="zasady.pdf"
Content-Disposition: attachment; filename="zasady.pdf"
Content-Transfer-Encoding: base64

JVBERi0xLjc=
--outer--
"#
    ));
    let done = import("nowe.eml", &eml);
    assert_eq!(done.subject, "Nowe zasady pracy zdalnej – odpowiedź");
    assert_eq!(
        done.html.trim(),
        "<html><body><p style=\"color:#1f3864\">Dzień dobry, odpowiedź proszę <a \
         href=\"https://forms.example.com/a?b=1&amp;c=2\">tutaj</a>.</p><img \
         src=\"image001.png\" width=\"120\"></body></html>"
    );
    assert_eq!(done.text.trim(), "Dzień dobry,\nodpowiedź proszę tutaj.");
    assert_eq!(done.files["image001.png"].data, PNG);
    assert_eq!(done.files.len(), 1);
    assert!(says(&done.report.changed, &["zasady.pdf", "left out"]));
    assert_eq!(done.report.missing, [""; 0]);
}

#[test]
fn an_email_without_html_gets_some() {
    let eml = crlf(
        "From - Mon Oct  5 09:12:00 2026\nSubject: Hello\nContent-Type: text/plain; \
         charset=utf-8\n\nGood morning <all>,\nsee https://example.com/a?b=1&c=2 today.\n\nIT\n",
    );
    let done = import("hello.eml", &eml);
    assert_eq!(done.subject, "Hello");
    assert!(
        done.html.contains(
            "Good morning &lt;all&gt;,<br>\nsee <a \
             href=\"https://example.com/a?b=1&amp;c=2\">https://example.com/a?b=1&amp;c=2</a> today."
        ),
        "{}",
        done.html
    );
}

#[test]
fn other_programs_write_emails_differently() {
    // No multipart, base64, no name for the letters: the page says it.
    let page = "<html><head><meta charset=\"windows-1250\"></head><body>Zażółć</body></html>";
    let (bytes, _, _) = encoding_rs::WINDOWS_1250.encode(page);
    let eml = crlf(&format!(
        "Subject: =?UTF-8?B?{}?=\n =?UTF-8?Q?_dalej?=\nMIME-Version: 1.0\nContent-Type: \
         text/html\nContent-Transfer-Encoding: base64\n\n{}\n",
        STANDARD.encode("Zażółć"),
        STANDARD.encode(bytes)
    ));
    let done = import("x", &eml);
    assert_eq!(done.subject, "Zażółć dalej");
    assert!(done.html.contains("Zażółć"), "{}", done.html);
    let msg = [
        &[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1][..],
        &[0; 100],
    ]
    .concat();
    let said = email::import("a.msg", &msg, None).unwrap_err().message();
    assert!(said.contains(".msg") && said.contains(".eml"), "{said}");
}

#[test]
fn nothing_that_watches_or_runs_stays() {
    let done = html(
        "<html><head><script src=\"https://example.net/a.js\"></script><link rel=\"stylesheet\" \
         href=\"https://example.net/a.css\"></head><body onload=\"go()\"><p>Hi</p>\
         <img src=\"https://t.example.net/open?id=7\" width=\"1\" height=\"1\">\
         <img src=\"https://u.example.net/o.gif\" style=\"display: none\">\
         <img src=\"spacer.gif\" width=\"1\" height=\"1\"><img src=\"https://example.com/logo.png\">\
         <a href=\"javascript:go()\">x</a><iframe src=\"https://example.net\"></iframe></body></html>",
    );
    assert_eq!(
        done.html,
        "<html><head></head><body><p>Hi</p><img src=\"spacer.gif\" width=\"1\" height=\"1\"><img \
         src=\"https://example.com/logo.png\"><a href=\"#\">x</a></body></html>"
    );
    let changed = &done.report.changed;
    assert!(
        says(changed, &["watch", "t.example.net", "u.example.net"]),
        "{changed:?}"
    );
    assert!(says(changed, &["Scripts"]), "{changed:?}");
    assert_eq!(done.report.elsewhere, ["https://example.com/logo.png"]);
    assert_eq!(done.report.missing, ["spacer.gif"]);
}

#[test]
fn what_people_would_fill_in_is_taken_out() {
    let done = html(
        "<body><form action=\"https://example.net\"><p>Your name</p><input name=\"a\"><select>\
         <option>1</option></select><button>Send</button></form></body>",
    );
    assert_eq!(done.html, "<body><p>Your name</p></body>");
    assert!(says(&done.report.changed, &["form"]));
}

#[test]
fn placeholders_of_gophish_are_taken_over() {
    let done = html(
        "<body>{{.FirstName}} {{ .LastName }} <a href=\"{{.URL}}\">x</a> {{.Tracker}}<img \
         src=\"{{.TrackingURL}}\"> {{.RId}}</body>",
    );
    assert_eq!(
        done.html,
        "<body>{{ first_name }} {{ last_name }} <a href=\"{{ link }}\">x</a>  {{.RId}}</body>"
    );
    assert!(says(&done.report.changed, &["{{.RId}}"]));
    let eml = crlf("Subject: For {{.FirstName}}\nContent-Type: text/plain\n\nOpen {{.URL}}\n");
    let done = import("a.eml", &eml);
    assert_eq!(done.subject, "For {{ first_name }}");
    assert_eq!(done.text.trim(), "Open {{ link }}");
}

#[test]
fn styles_come_into_the_email() {
    let zip = {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in [
            (
                "m/mail.html",
                "<head><link rel=stylesheet href=a.css></head><body><p>x</p></body>",
            ),
            ("m/a.css", "p { color: red; background: url(b.png) }"),
            ("m/b.png", "png"),
        ] {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(name, options).unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    };
    let done = import("mail.zip", &zip);
    assert_eq!(
        done.html,
        "<head><style>p { color: red; background: url(b.png) }</style></head><body><p>x</p></body>"
    );
    assert_eq!(done.files.keys().collect::<Vec<_>>(), ["b.png"]);
    assert_eq!(done.subject, "");
}

const SAVED_PAGE: &str = r#"From: <Saved by Blink>
Snapshot-Content-Location: https://example.com/portal/index.html
Subject: Portal
MIME-Version: 1.0
Content-Type: multipart/related;
	type="text/html";
	boundary="----MultipartBoundary--abc----"

------MultipartBoundary--abc----
Content-Type: text/html
Content-ID: <frame-1@mhtml.blink>
Content-Transfer-Encoding: quoted-printable
Content-Location: https://example.com/portal/index.html

<!DOCTYPE html><html><head><meta http-equiv=3D"Content-Type" content=3D"text/=
html; charset=3DUTF-8"><title>Portal =C5=BB</title><link rel=3D"stylesheet" h=
ref=3D"cid:css-1@mhtml.blink"></head><body><img src=3D"https://example.com/im=
g/logo.png?v=3D2"><img src=3D"../img/a.png"><form><input name=3D"user"></form><=
/body></html>
------MultipartBoundary--abc----
Content-Type: text/css
Content-ID: <css-1@mhtml.blink>
Content-Transfer-Encoding: quoted-printable
Content-Location: cid:css-1@mhtml.blink

@charset "utf-8";
body { background: url("https://example.com/img/a.png") }
------MultipartBoundary--abc----
Content-Type: image/png
Content-Transfer-Encoding: base64
Content-Location: https://example.com/img/logo.png?v=2

iVBORw0KGgo=
------MultipartBoundary--abc----
Content-Type: image/png
Content-Transfer-Encoding: base64
Content-Location: https://example.com/img/a.png

iVBORw0KGgpB
------MultipartBoundary--abc------
"#;

#[test]
fn a_page_saved_as_one_file_brings_its_files() {
    for name in ["portal.mhtml", "portal.mht", "portal"] {
        let done = import_page(name, &crlf(SAVED_PAGE), None).unwrap();
        assert_eq!(done.name, "Portal Ż");
        assert_eq!(done.report.missing, [""; 0]);
        assert_eq!(done.report.elsewhere, [""; 0]);
        let paths: Vec<_> = done.files.keys().map(String::as_str).collect();
        assert_eq!(paths, ["a.png", "logo.png", "style.css"]);
        assert!(
            done.html
                .contains("<link rel=\"stylesheet\" href=\"style.css\">")
        );
        assert!(
            done.html
                .contains("<img src=\"logo.png\"><img src=\"a.png\">")
        );
        assert!(done.html.contains("<input name=\"user\">"));
        let style = String::from_utf8_lossy(&done.files["style.css"].data);
        assert!(style.contains("url(\"a.png\")"), "{style}");
    }
    let done = import("portal.mhtml", &crlf(SAVED_PAGE));
    assert_eq!(done.subject, "Portal");
    assert!(done.html.contains("<style>") && !done.html.contains("<input"));
}

#[test]
fn damaged_emails_are_refused_or_read_as_far_as_possible() {
    let whole = crlf(SAVED_PAGE);
    for end in (0..whole.len()).step_by(37) {
        let _ = email::import("a.eml", &whole[..end], None);
        let _ = import_page("a.mhtml", &whole[..end], None);
    }
    for data in [
        &b"Subject: x\r\nMIME-Version: 1.0\r\n\r\n"[..],
        b"",
        b"\0\0",
        b"plain text",
    ] {
        assert_eq!(email::import("a.eml", data, None).unwrap_err().status, 400);
    }
}

#[test]
fn all_links_lead_to_the_campaign_and_nothing_else_changes() {
    let before = "<HTML ><body  bgcolor=red><!--[if mso]><v:roundrect href=\"https://example.com/b\" \
        style='x'><![endif]--><A  HREF='https://example.com/a?b=1&amp;c'  class = \"b\">One</A>\n\
        <a href=http://example.com/x>Two</a><a href=\"mailto:it@example.com\">Mail</a><a \
        href=\"tel:+481\">Call</a><a href=\"#top\">Top</a><a name=\"top\"></a><a href=\"{{ link \
        }}\">Three</a><map><area href=\"//example.com\"></map><!-- https://example.com --><img \
        src=\"https://example.com/i.png\"></body>";
    let after = "<HTML ><body  bgcolor=red><!--[if mso]><v:roundrect href=\"{{ link }}\" \
        style='x'><![endif]--><A  HREF='{{ link }}'  class = \"b\">One</A>\n\
        <a href=\"{{ link }}\">Two</a><a href=\"mailto:it@example.com\">Mail</a><a \
        href=\"tel:+481\">Call</a><a href=\"#top\">Top</a><a name=\"top\"></a><a href=\"{{ link \
        }}\">Three</a><map><area href=\"{{ link }}\"></map><!-- https://example.com --><img \
        src=\"https://example.com/i.png\"></body>";
    assert_eq!(email::point_links(before), after);
    assert_eq!(email::point_links(after), after);
    let links = email::links(before);
    let links: Vec<_> = links
        .iter()
        .map(|l| (l.text.as_str(), l.address.as_str()))
        .collect();
    assert_eq!(
        links,
        [
            ("", "https://example.com/b"),
            ("One", "https://example.com/a?b=1&c"),
            ("Two", "http://example.com/x"),
            ("Mail", "mailto:it@example.com"),
            ("Call", "tel:+481"),
            ("Three", "{{ link }}"),
            ("", "//example.com"),
        ]
    );
}

#[test]
fn an_email_that_would_not_work_is_refused_with_reasons() {
    let fine = "<p>Hi {{ first_name }} from {{ extra.office }}, {{ company.name }}</p><a \
        href=\"{{ link }}\">open</a>";
    assert_eq!(wrong("For {{ department }}", fine, ""), [""; 0]);
    assert_eq!(wrong("Hi", "<p>{{ link }}</p>", "Open {{link}}"), [""; 0]);
    for (subject, html, text, expected) in [
        ("", fine, "", &["Subject 0", "subject"][..]),
        ("{{ frist_name }}", fine, "", &["Subject 0", "frist_name"]),
        ("{{ link }}", fine, "", &["Subject 0", "link"]),
        ("Hi", "<p>\n</p>", "", &["Html 0", "{{ link }}"]),
        ("Hi", fine, "No link", &["Text 0", "{{ link }}"]),
        ("Hi", fine, "{{ link }} {{ nope }}", &["Text 0", "nope"]),
        (
            "Hi",
            "<a href=\"{{ link }}\">x</a>\n{{ extra. }}",
            "",
            &["Html 2", "extra."],
        ),
        (
            "Hi",
            "<a href=\"{{ link }}\">x</a>\n<form></form>",
            "",
            &["Html 2", "form"],
        ),
        (
            "Hi",
            "<a href=\"{{ link }}\">x</a>\n\n<input name=\"a\">",
            "",
            &["Html 3", "form"],
        ),
        (
            "Hi",
            "<a href=\"{{ link }}\">x</a><script>1</script>",
            "",
            &["Html 1", "script"],
        ),
        (
            "Hi",
            "<a href=\"{{ link }}\" onclick=\"x()\">x</a>",
            "",
            &["Html 1", "onclick"],
        ),
        (
            "Hi",
            "<a href=\"{{ link }}\">x</a><iframe></iframe>",
            "",
            &["Html 1", "iframe"],
        ),
        ("Hi", "<img src=\"{{ link }}\">", "", &["Html 1", "src"]),
        (
            "Hi",
            "<a href={{ link }}>x</a>",
            "",
            &["Html 1", "quotation marks"],
        ),
    ] {
        let found = wrong(subject, html, text);
        assert_eq!(found.len(), 1, "{subject} {html} {text}: {found:?}");
        assert!(expected.iter().all(|e| found[0].contains(e)), "{found:?}");
    }
}

#[test]
fn an_email_can_be_read_without_its_html() {
    let page = "<html><head><title>No</title><style>p { color: red }</style></head><body>\n\
        <h1>New   rules</h1><p>Dear {{ first_name }},<br>please &amp; <b>soon</b>\n read:</p>\
        <ul><li>one</li><li>two</li></ul><table><tr><td>a</td><td>b</td></tr></table>\
        <a href=\"{{ link }}\">Open the form</a> or <a href=\"mailto:it@example.com\">\
        it@example.com</a><img src=\"a.png\" alt=\"Logo\"><!-- no --></body></html>";
    assert_eq!(
        email::as_text(page),
        "New rules\n\nDear {{ first_name }},\nplease & soon read:\n\n- one\n- two\n\na b\n\n\
         Open the form: {{ link }} or it@example.com"
    );
    for (html, text) in [
        (
            "<a href=\"{{ link }}\"><img src=\"a.png\"></a>",
            "{{ link }}",
        ),
        (
            "<a href=\"{{ link }}\"><img src=\"a.png\" alt=\"Open\"></a>",
            "Open: {{ link }}",
        ),
        ("<a href=\"{{ link }}\">{{ link }}</a>", "{{ link }}"),
        ("a<br><br><br>b", "a\n\nb"),
        ("<ul><li><p>one</p></li></ul>", "- one"),
        ("<td>1</td><td>2</td>", "1 2"),
    ] {
        assert_eq!(email::as_text(html), text, "{html}");
    }
}

#[test]
fn a_finished_email_asks_no_server() {
    let html = "<head><link rel=stylesheet href=\"https://a.example/a.css\"><style>p { background: \
        url(https://b.example/b.png) } h1 { background: url(a.png) }</style></head><body \
        background=\"https://c.example/c.png\"><img src=\"gone.png\" alt=\"a < b\"><img \
        src=\"https://d.example/d.png\"><img src=\"a.png\" srcset=\"//e.example/e.png 2x\"><p \
        style=\"background: url('https://f.example/f.png')\">{{ company.name }}</p><a \
        href=\"https://g.example\">g</a></body>";
    let done = sent(html);
    for host in ["a", "b", "c", "d", "e", "f"] {
        assert!(!done.contains(&format!("{host}.example")), "{host}: {done}");
    }
    // A link asks nobody until somebody follows it.
    assert!(
        done.contains("https://g.example") && done.contains("<p style"),
        "{done}"
    );
    assert!(
        done.contains(">Acme</p>") && done.contains("a &lt; b"),
        "{done}"
    );
    assert_eq!(done.matches("data:image/png").count(), 2, "{done}");
    let bare = email::without_pictures(&done).unwrap();
    assert!(!bare.contains("data:") && !bare.contains("<img"), "{bare}");
}

#[test]
fn part_names_are_as_in_the_api() {
    for (part, name) in [
        (Part::Subject, "subject"),
        (Part::Html, "html"),
        (Part::Text, "text"),
    ] {
        assert_eq!(serde_json::to_value(part).unwrap(), name);
    }
}

#[test]
fn large_and_strange_emails_do_not_take_long() {
    let start = std::time::Instant::now();
    let many = "<a href=\"https://example.com\"><td><b>x</b> ".repeat(20_000);
    let _ = email::point_links(&many);
    let _ = email::as_text(&many);
    let _ = email::links(&many);
    let _ = email::check("Hi", &many, &"{{".repeat(200_000), false);
    let deep = format!(
        "Subject: x\r\nContent-Type: multipart/mixed; boundary=\"a\"\r\n\r\n{}",
        "--a\r\nContent-Type: multipart/mixed; boundary=\"a\"\r\n\r\n".repeat(20_000)
    );
    let _ = email::import("a.eml", deep.as_bytes(), None);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn linked_styles_are_named_because_no_mail_program_reads_them() {
    let problems = |head: &str| {
        let html = format!("{head}\n<a href=\"{{{{ link }}}}\">Open</a>");
        email::check("Rules", &html, "", false)
    };
    let found = problems("<p>x</p>\n<link rel=\"StyleSheet\" href=\"a.css\">");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].line, 2);
    assert!(found[0].text.contains("<style>"), "{found:?}");
    assert_eq!(problems("<style>p { color: red }</style>"), []);
}

#[test]
fn nothing_in_an_email_is_loaded_from_elsewhere() {
    for html in [
        // With something about the person in it.
        "<table background=\"https://t.example/{{ email }}.png\"><tr><td>x</td></tr></table>",
        "<img src=\"https://t.example/{{ company.name }}.png\">",
        "<img src=\"//t.example/{{ company.name }}.png\">",
        "<style>p { background: url(https://t.example/{{ company.name }}.png) }</style>",
        // In elements and attributes that only some programs know.
        "<bgsound src=\"https://t.example/a.wav\">",
        "<img src=\"a.png\" lowsrc=\"https://t.example/a.png\">",
        "<img src=\"a.png\" dynsrc=\"https://t.example/a.avi\">",
        "<v:fill src=\"https://t.example/a.png\"/>",
        "<v:imagedata src=\"a.png\" o:href=\"https://t.example/a.png\"/>",
        "<svg><image xlink:href=\"https://t.example/a.svg\"/></svg>",
        "<link rel=\"icon\" href=\"https://t.example/a.ico\">",
        "<link rel=\"preconnect\" href=\"https://t.example\">",
        "<base href=\"https://t.example/\">",
        "<meta http-equiv=\"refresh\" content=\"0;url=https://t.example/\">",
        // Not only from the web.
        "<img src=\"file://t.example/share/a.png\">",
        "<img src=\"\\\\t.example\\share\\a.png\">",
        "<img src=\"ftp://t.example/a.png\">",
        // In styles.
        "<p style=\"background: image-set('https://t.example/a.png' 1x)\">x</p>",
        "<style>p { background: -webkit-image-set(\"https://t.example/a.png\" 1x) }</style>",
        "<style>p { background: u\\72l(https://t.example/a.png) }</style>",
        "<style>@\\69mport \"https://t.example/a.css\";</style>",
        "<p style=\"background: url(https://t.example/a.png\">x</p>",
        "<p style=\"background: url('https://t.example/a.png\">x</p>",
        // Where a reader of HTML sees only a text.
        "<noscript><img src=\"https://t.example/a.gif\" width=\"1\" height=\"1\"></noscript>",
        "<noembed><img src=\"https://t.example/a.gif\"></noembed>",
        "<noframes><img src=\"https://t.example/a.gif\"></noframes>",
        "<!--[if mso]><v:fill src=\"https://t.example/a.png\" color=\"#fff\"/><![endif]-->",
        "<!--[if gte mso 9]><td background='https://t.example/a.png'><![endif]-->",
        "<!--[if mso]><style>p { background: url(https://t.example/a.png) }</style><![endif]-->",
        "<!--[if mso]><link href=\"https://t.example/a.css\" rel=\"stylesheet\"><![endif]-->",
        "<!--[if mso]><noscript><img src=\"https://t.example/a.png\"></noscript><![endif]-->",
        "<noscript><!--[if mso]><img src=\"https://t.example/a.png\"><![endif]--></noscript>",
    ] {
        let done = sent(&format!("<p>before</p>{html}<p>after</p>"));
        assert!(!done.contains("t.example"), "{html}\n{done}");
        assert!(done.contains("<p>before</p>"), "{html}\n{done}");
        assert!(done.ends_with("<p>after</p>"), "{html}\n{done}");
    }
}

#[test]
fn what_an_email_brings_along_stays() {
    let done = sent(
        "<!--[if mso]><noscript><xml><o:PixelsPerInch>96</o:PixelsPerInch></xml></noscript>\
         <v:rect href=\"{{ link }}\" fill=\"true\"><v:fill src=\"a.png\" color=\"#fff\"/>\
         <![endif]--><!-- url(a.png) --><a href=\"{{ link }}\"><img src=\"{{ company.logo }}\">\
         <img src=\"data:image/png;base64,AA==\"></a><a href=\"#top\">up</a>\
         <style>@font-face { src: url(data:font/woff2;base64,AA==) }</style>",
    );
    for part in [
        "<noscript><xml><o:PixelsPerInch>96</o:PixelsPerInch></xml></noscript>",
        "<v:rect href=\"{{ link }}\" fill=\"true\"><v:fill src=\"data:image/png;base64,",
        "<![endif]--><!-- url(a.png) --><a href=\"{{ link }}\"><img src=\"data:image/gif;base64,",
        "<img src=\"data:image/png;base64,AA==\"></a><a href=\"#top\">up</a>",
        "url(data:font/woff2;base64,AA==)",
    ] {
        assert!(done.contains(part), "{part}\n{done}");
    }
    // What stands in a comment does not end it.
    let done =
        sent("<!--[if mso]><v:fill src=\"a.png\" title=\"--&gt;\"/> a -- b<![endif]--><p>x</p>");
    assert_eq!(done.matches("-->").count(), 1, "{done}");
    assert!(done.contains(" a -- b<![endif]--><p>x</p>"), "{done}");
    let done =
        sent("<!--[if mso]><p style=\"background: url(a.png)\" title='x'>--&gt;</p><![endif]-->");
    assert_eq!(done.matches("-->").count(), 1, "{done}");
    // Only people without scripts see it, and nobody who reads an email has any.
    assert_eq!(sent("<noscript><p>x</p></noscript>"), "<p>x</p>");
}

#[test]
fn the_report_names_what_an_email_would_load() {
    let png = STANDARD.encode(PNG);
    let eml = crlf(&format!(
        "Subject: Rules\nMIME-Version: 1.0\nContent-Type: multipart/related; boundary=b\n\n\
         --b\nContent-Type: text/html\n\n\
         <noscript><img src=\"https://open.example/a.gif\" width=\"1\" height=\"1\"></noscript>\n\
         <img src=\"https://see.example/{{{{.Email}}}}.gif\" width=\"1\" height=\"1\">\n\
         <!--[if mso]><v:fill src=\"cid:back\"/><v:fill src=\"https://pics.example/b.png\"/>\n\
         <![endif]--><p>x</p>\n\
         --b\nContent-Type: image/png; name=back.png\nContent-ID: <back>\n\
         Content-Transfer-Encoding: base64\n\n{png}\n--b--\n"
    ));
    let found = import("rules.eml", &eml);
    let changed = &found.report.changed;
    let watching = ["watch", "open.example", "see.example"];
    assert!(says(changed, &watching), "{changed:?}");
    assert_eq!(found.report.elsewhere, ["https://pics.example/b.png"]);
    // The picture for Outlook came along.
    assert_eq!(found.files.keys().collect::<Vec<_>>(), ["back.png"]);
    assert!(
        found.html.contains("<v:fill src=\"back.png\""),
        "{}",
        found.html
    );
    assert!(!says(changed, &["Attachments"]), "{changed:?}");
}

#[test]
fn a_link_stands_only_where_somebody_follows_it() {
    let link = "<a href=\"{{ link }}\">Open</a>\n";
    for html in [
        "<table background=\"{{ link }}\"></table>",
        "<video poster=\"{{ link }}\"></video>",
        "<svg><image href=\"{{ link }}\"/></svg>",
        "<svg><image xlink:href=\"{{ link }}\"/></svg>",
        "<link rel=\"icon\" href=\"{{ link }}\">",
        "<img src=\"a.png\" lowsrc=\"{{ link }}\">",
        "<p title=\"{{ link }}\">x</p>",
        "<!--[if mso]><v:fill src=\"{{ link }}\"/><![endif]-->",
    ] {
        let found = wrong("Rules", &format!("{link}{html}"), "");
        assert_eq!(found.len(), 1, "{html}: {found:?}");
        assert!(
            found[0].starts_with("Html 2: “link” cannot stand in"),
            "{found:?}"
        );
        let done = sent(html);
        assert!(!done.contains("{{") || html.contains("title"), "{done}");
    }
    // Nobody gets to the pages with something in front of it.
    for before in ["https://www.acme.com/", "{{ company.name }}"] {
        let html = format!("<a href=\"{before}{{{{ link }}}}\">Open</a>");
        let found = wrong("Rules", &html, "");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("at the beginning"), "{found:?}");
    }
    let button = "<!--[if mso]><v:roundrect href=\"{{ link }}\"><![endif]-->";
    for html in [
        "<area href=\"{{ link }}\">",
        "<a href=\" {{ link }}#rules\">x</a>",
        button,
    ] {
        assert_eq!(
            wrong("Rules", &format!("{link}{html}"), ""),
            [""; 0],
            "{html}"
        );
    }
    // What only one person has cannot stand in what is loaded.
    let found = wrong(
        "Rules",
        &format!("{link}<td background=\"{{{{ email }}}}.png\">"),
        "",
    );
    assert!(
        found[0].contains("“email” cannot stand in “background”"),
        "{found:?}"
    );
}

#[test]
fn what_only_outlook_reads_is_checked_too() {
    let html = "<a href=\"{{ link }}\">Open</a>\n<!--[if mso]>\n<p>Hello {{ frist_name }}</p>\n\
        <script>x()</script><![endif]-->\n<!-- {{ nothing }} -->\n<noscript>{{ nobody }}</noscript>";
    let found = wrong("Rules", html, "");
    let lines: Vec<&str> = found.iter().map(|p| p.split(':').next().unwrap()).collect();
    assert_eq!(lines, ["Html 3", "Html 4", "Html 6"], "{found:?}");
    assert!(found[0].contains("“frist_name” is not known"), "{found:?}");
    assert!(found[1].contains("Scripts do not run"), "{found:?}");
}

#[test]
fn a_style_for_outlook_is_no_link() {
    let html = "<!--[if mso]><link href=\"https://a.example/a.css\" rel=\"stylesheet\"><a \
        href=\"https://b.example\">Open</a><v:rect href='https://c.example'><![endif]-->";
    let links = email::links(html);
    let links: Vec<&str> = links.iter().map(|l| l.address.as_str()).collect();
    assert_eq!(links, ["https://b.example", "https://c.example"]);
    let pointed = email::point_links(html);
    assert!(pointed.contains("https://a.example/a.css"), "{pointed}");
    assert_eq!(pointed.matches("{{ link }}").count(), 2, "{pointed}");
}

#[test]
fn an_email_in_an_email_in_an_email_is_no_problem() {
    let deep = "Content-Type: message/rfc822\r\n\r\n".repeat(100_000);
    let eml = format!("Subject: x\r\nMIME-Version: 1.0\r\n{deep}Subject: y\r\n\r\nHello");
    // Whatever comes of it, the program goes on.
    let _ = email::import("a.eml", eml.as_bytes(), None);
    let _ = import_page("a.mhtml", eml.as_bytes(), None);
}

#[test]
fn comments_in_comments_do_not_take_long() {
    let start = std::time::Instant::now();
    let open = "<!--[if mso]>".repeat(50_000);
    let many = "<!--[if mso]><b title=\"x\">x</b><![endif]-->".repeat(20_000);
    let mixed = "<!--[if mso]><noscript>".repeat(20_000);
    for html in [format!("{open}x-->"), open, many, mixed] {
        let _ = email::check("Hi", &html, "", false);
        let _ = email::links(&html);
        let _ = sent(&html);
    }
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}
