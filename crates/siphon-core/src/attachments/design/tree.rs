//! The HTML of a design as elements in each other.

use std::cell::RefCell;
use std::rc::Rc;

use lol_html::html_content::TextType;
use lol_html::{RewriteStrSettings, doc_text, element, end_tag, rewrite_str};

use crate::pages::inspect::attribute;

/// So many elements can stand in each other, and so many in a file.
const DEPTH_MAX: usize = 60;
const COUNT_MAX: usize = 10_000;

#[derive(Debug, Default)]
pub struct Node {
    pub tag: String,
    /// Where its tag begins in the text.
    pub at: usize,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Child>,
}

#[derive(Debug)]
pub enum Child {
    Node(Node),
    Text(String),
}

impl Node {
    pub fn attribute(&self, name: &str) -> &str {
        let mut all = self.attributes.iter();
        all.find(|(n, _)| n == name).map_or("", |(_, value)| value)
    }

    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|child| match child {
            Child::Node(node) => Some(node),
            Child::Text(_) => None,
        })
    }

    /// This one and all in it.
    pub fn each<'a>(&'a self, see: &mut impl FnMut(&'a Node)) {
        see(self);
        self.nodes().for_each(|node| node.each(see));
    }
}

/// Elements that have nothing in them.
const EMPTY: [&str; 8] = ["img", "br", "hr", "wbr", "col", "meta", "link", "input"];
/// A paragraph ends where one of these begins.
const BLOCKS: [&str; 15] = [
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "div",
    "section",
    "table",
    "hr",
    "pre",
    "blockquote",
];

/// What a new element ends, and in what it stands at most.
fn ends(tag: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match tag {
        "li" => (&["li"], &["ul", "ol"]),
        "td" | "th" => (&["td", "th"], &["tr", "table"]),
        "tr" => (&["tr"], &["table"]),
        "tbody" | "thead" | "tfoot" => (&["tbody", "thead", "tfoot"], &["table"]),
        tag if BLOCKS.contains(&tag) => (&["p"], &["td", "th", "li", "div", "section", "table"]),
        _ => (&[], &[]),
    }
}

enum Event {
    Start(Node),
    End(usize),
    Text(String),
}

/// Why a text cannot be read, and where.
pub type Unreadable = (usize, String);

/// Everything in this text, in one element without a name.
pub fn read(html: &str) -> Result<Node, Unreadable> {
    let events: Rc<RefCell<Vec<Event>>> = Rc::default();
    let text = RefCell::new(String::new());
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            let at = e.source_location().bytes().start;
            let names: Vec<String> = e.attributes().iter().map(|a| a.name()).collect();
            let attributes = names.into_iter().map(|name| {
                let value = attribute(e, &name).unwrap_or_default();
                (name, value)
            });
            let node = Node {
                tag: e.tag_name(),
                at,
                attributes: attributes.collect(),
                children: Vec::new(),
            };
            events.borrow_mut().push(Event::Start(node));
            if e.can_have_content() {
                let events = events.clone();
                e.on_end_tag(end_tag!(move |_| {
                    events.borrow_mut().push(Event::End(at));
                    Ok(())
                }))?;
            }
            Ok(())
        }))
        .append_document_content_handler(doc_text!(|t| {
            let mut text = text.borrow_mut();
            text.push_str(t.as_str());
            if t.last_in_text_node() {
                let whole = std::mem::take(&mut *text);
                if t.text_type() == TextType::Data {
                    let read = html_escape::decode_html_entities(&whole).into_owned();
                    events.borrow_mut().push(Event::Text(read));
                }
            }
            Ok(())
        }));
    rewrite_str(html, settings).map_err(|_| (0, "This HTML cannot be read.".to_string()))?;
    let events = events.take();
    if events.len() > COUNT_MAX {
        return Err((0, "This is too much for one file.".into()));
    }
    grow(events)
}

fn grow(events: Vec<Event>) -> Result<Node, Unreadable> {
    let mut open = vec![Node::default()];
    fn close(open: &mut Vec<Node>) {
        if let Some(node) = open.pop()
            && let Some(around) = open.last_mut()
        {
            around.children.push(Child::Node(node));
        }
    }
    for event in events {
        match event {
            Event::Text(text) => {
                if let Some(around) = open.last_mut() {
                    around.children.push(Child::Text(text));
                }
            }
            Event::Start(node) => {
                let (ended, home) = ends(&node.tag);
                let within = open.iter().rposition(|n| home.contains(&n.tag.as_str()));
                let from = within.map_or(1, |at| at + 1);
                let found = open[from.min(open.len())..]
                    .iter()
                    .position(|n| ended.contains(&n.tag.as_str()));
                if let Some(at) = found {
                    while open.len() > from + at {
                        close(&mut open);
                    }
                }
                if open.len() > DEPTH_MAX {
                    let text = "Too many elements stand in each other here.";
                    return Err((node.at, text.into()));
                }
                let is_empty = EMPTY.contains(&node.tag.as_str());
                open.push(node);
                if is_empty {
                    close(&mut open);
                }
            }
            Event::End(at) => {
                if let Some(place) = open.iter().skip(1).position(|n| n.at == at) {
                    while open.len() > place + 1 {
                        close(&mut open);
                    }
                }
            }
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    Ok(open.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(node: &Node) -> String {
        let inside = node.children.iter().map(|child| match child {
            Child::Text(text) => text.trim().to_string(),
            Child::Node(node) => format!("{}({})", node.tag, short(node)),
        });
        inside.collect()
    }

    #[test]
    fn elements_stand_where_browsers_put_them() {
        for (html, expected) in [
            ("<p>a<b>b</b>c", "p(ab(b)c)"),
            ("<p>a<p>b<div>c</div>", "p(a)p(b)div(c)"),
            (
                "<ul><li>a<li>b<ul><li>c</ul></ul>",
                "ul(li(a)li(bul(li(c))))",
            ),
            (
                "<table><tr><td>a<td><p>b<tr><td>c</table>d",
                "table(tr(td(a)td(p(b)))tr(td(c)))d",
            ),
            ("<p>a<img src=x>b &lt; 1</p>", "p(aimg()b < 1)"),
            ("a</p></b>c", "ac"),
        ] {
            assert_eq!(short(&read(html).unwrap()), expected, "{html}");
        }
        let node = read("ż <p title='a &amp; b'>x</p>").unwrap();
        let p = node.nodes().next().unwrap();
        assert_eq!((p.at, p.attribute("title")), (3, "a & b"));
        assert!(read(&"<div>".repeat(100)).is_err());
    }
}
