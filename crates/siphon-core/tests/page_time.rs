//! Pages made to cost time. Any member of a company can send one.

use std::collections::BTreeSet;
use std::num::NonZero;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread::{available_parallelism, spawn};
use std::time::{Duration, Instant};

use siphon_core::pages::{self, Brand, Files, HTML_MAX, StageField, View};
use siphon_protocol::rules::Handling;

/// Far more than any of them takes. Without optimization the slowest needs about 10 seconds, and
/// four times as long on a slow machine that compiles something beside the tests.
const LIMIT: Duration = Duration::from_secs(90);

fn filled(begin: &str, part: impl Fn(usize) -> String, end: &str) -> String {
    let mut html = begin.to_string();
    for number in 0.. {
        let part = part(number);
        if html.len() + part.len() + end.len() > HTML_MAX {
            break;
        }
        html.push_str(&part);
    }
    html + end
}

fn repeated(part: &str) -> String {
    filled("", |_| part.into(), "")
}

fn half(first: &str, second: &str) -> String {
    let n = HTML_MAX / 2;
    first.repeat(n / first.len()) + &second.repeat(n / second.len())
}

fn cases() -> Vec<(&'static str, String)> {
    vec![
        (
            "open messages, then forms",
            half("<b data-message>", "<form>"),
        ),
        (
            "open messages with forms",
            repeated("<b data-message><form></form>"),
        ),
        (
            "messages in paragraphs",
            repeated("<p data-message><form></form>"),
        ),
        (
            "forms with buttons",
            repeated("<form><input><a>x</a></form>"),
        ),
        (
            "forms, then inputs and links",
            filled(
                &("<form id=f></form>".repeat(20_000) + &"<input form=f>".repeat(2000)),
                |_| "<a>x</a>".into(),
                "",
            ),
        ),
        (
            "forms with ids",
            filled(
                "",
                |n| format!("<form id=f{n}></form><button form=f{n}>x</button><input form=f{n}>"),
                "",
            ),
        ),
        ("pictures", filled("", |n| format!("<img src={n}>"), "")),
        (
            "pictures elsewhere",
            filled("", |n| format!("<img src=//a/{n}>"), ""),
        ),
        (
            "labels for one input",
            filled(
                &"<input id=a name=a>".repeat(2000),
                |_| "<label for=a>".into(),
                "",
            ),
        ),
        (
            "labels with text",
            filled(
                &"<input id=a name=a>".repeat(2000),
                |_| "<label for=b>x".into(),
                "",
            ),
        ),
        ("inputs with one id", repeated("<input id=a>")),
        ("open elements, then ends of others", half("<b>", "</i>")),
        ("open elements", repeated("<b>")),
        (
            "open elements of many names",
            filled("", |n| format!("<x{n}>"), ""),
        ),
        ("ends that do not follow", repeated("<b><i></b></i>")),
        ("attributes", filled("<p ", |n| format!("a{n} "), ">x</p>")),
        (
            "attributes with scripts",
            filled("<p ", |n| format!("on{n}=a "), ">x</p>"),
        ),
        (
            "the same attribute",
            filled(
                &format!("<img {}", "a ".repeat(200_000)),
                |_| "src=x ".into(),
                ">",
            ),
        ),
        (
            "unknown placeholders",
            filled("", |n| format!("{{{{{n}}}}}"), ""),
        ),
        ("open placeholders", repeated("{{")),
        (
            "placeholders of Gophish",
            filled("", |n| format!("{{{{.a{n}}}}}"), ""),
        ),
        (
            "groups of rules",
            format!("<style>{}", half("@a{", "body{}")),
        ),
        (
            "rules that hide",
            filled(
                "<body class=a><style>",
                |n| format!(".a{n}{{opacity:0}}"),
                "</style>x",
            ),
        ),
        (
            "boxes and rules that hide",
            filled(
                &("<div>".repeat(50_000) + "<style>"),
                |n| format!(".a{n}{{opacity:0}}"),
                "</style>x",
            ),
        ),
        (
            "files in styles",
            filled("<style>", |n| format!("a{{b:url({n})}}"), "</style>"),
        ),
        (
            "open strings in styles",
            format!("<style>{}", half("url(\"", "'")),
        ),
        (
            "sets of pictures",
            filled("<img srcset=\"", |n| format!("{n},,"), "\">"),
        ),
        (
            "a long list to choose from",
            filled("<form><select name=a>", |n| format!("<option>{n}"), ""),
        ),
        ("comments", repeated("<!---->")),
        (
            "legends",
            filled(
                "",
                |_| "<fieldset><legend>x<input name=a type=radio>".into(),
                "",
            ),
        ),
    ]
}

type Work = fn(&str);

const WORKS: [(&str, Work); 4] = [
    ("inspect", |html| drop(pages::inspect(html))),
    ("check", |html| {
        let field = |n: usize| StageField {
            name: format!("f{n}"),
            label: String::new(),
            handling: Handling::Keep,
        };
        let fields: Vec<StageField> = (0..50_000).map(field).collect();
        drop(pages::check(html, &fields));
    }),
    ("import", |html| {
        drop(pages::import("page.html", html.as_bytes(), None))
    }),
    ("render", |html| {
        let brand = Brand {
            name: "Acme".into(),
            support_address: String::new(),
            colour: "#123456".into(),
            logo: None,
        };
        for view in [View::Page, View::Again, View::Design] {
            drop(pages::render(html, &Files::new(), &brand, view));
        }
    }),
];

#[test]
fn no_page_costs_much_time() {
    let mut open = BTreeSet::new();
    let mut queue = Vec::new();
    for (name, mut html) in cases() {
        html.truncate(HTML_MAX);
        for (work, run) in WORKS {
            let name = format!("{work}: {name}");
            open.insert(name.clone());
            queue.push((name, html.clone(), run));
        }
    }
    let queue = Arc::new(Mutex::new(queue));
    let (done, results) = channel();
    let processors = available_parallelism().map_or(1, NonZero::get);
    for _ in 0..processors.min(8) {
        let (queue, done) = (queue.clone(), done.clone());
        spawn(move || {
            loop {
                let next = queue.lock().unwrap().pop();
                let Some((name, html, run)) = next else { break };
                let start = Instant::now();
                run(&html);
                let _ = done.send((name, start.elapsed()));
            }
        });
    }
    drop(done);
    let mut slow = Vec::new();
    loop {
        match results.recv_timeout(LIMIT) {
            Ok((name, took)) => {
                open.remove(&name);
                if took > LIMIT {
                    slow.push(name);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            // What is still running ends with this program.
            Err(RecvTimeoutError::Timeout) => {
                slow.extend(open.iter().map(|name| format!("{name}, or it never began")));
                break;
            }
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}
