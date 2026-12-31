//! Where a scenario still names the company it was made for: what somebody looks at before others
//! get it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use siphon_db::scenarios::StageRow;
use uuid::Uuid;

use crate::companies::Company;
use crate::page_files::{self, Owner};
use crate::pages::mentions::{Found, Names};
use crate::pages::{File, Files};
use crate::scenarios::{Scenario, aside};
use crate::services::KINDS;
use crate::{ApiError, AppContext, attachments, engagements};

/// What names a company: its name, its domains and addresses, who approves the tests and helps, from
/// where its emails come, and its services.
pub(crate) async fn names(ctx: &AppContext, company: &Company) -> Result<Names, ApiError> {
    let (pool, id) = (&ctx.db.pool, company.id);
    let mut domains = Vec::new();
    let mut addresses = siphon_db::web_addresses::hosts(pool, id).await?;
    addresses.push(company.fields.support_address.clone());
    for row in siphon_db::engagements::list(pool, &[id]).await? {
        let e = engagements::open_row(ctx, row)?;
        domains.extend(e.scope.domains);
        for person in [e.approver, e.emergency_contact] {
            // One word alone can be any word.
            let name = Some(person.name).filter(|name| name.trim().contains(char::is_whitespace));
            addresses.extend(name);
            let ways = person.contact.split([',', ';']);
            addresses.extend(
                ways.filter(|way| is_contact(way))
                    .map(|way| way.trim().into()),
            );
        }
    }
    for sender in siphon_db::senders::list(pool, id).await? {
        let sender = sender.fields;
        // The names of senders are words such as "Benefits".
        addresses.extend(Some(sender.host).filter(|host| host.contains('.')));
        domains.extend(sender.from_address.rsplit_once('@').map(|(_, d)| d.into()));
        addresses.push(sender.from_address);
    }
    let services = siphon_db::services::list(pool, id).await?.into_iter();
    // Every company has something called "VPN".
    let plain = |name: &String| !KINDS.contains(&name.trim().to_lowercase().as_str());
    let services: Vec<String> = services.map(|s| s.fields.name).filter(plain).collect();
    Ok(Names::new(company.name(), &domains, &addresses, &services))
}

/// An email address or a phone number.
fn is_contact(text: &str) -> bool {
    text.contains('@') || text.chars().filter(char::is_ascii_digit).count() >= 6
}

/// What was found, by its place, in the order of the scenario.
#[derive(Default)]
struct List {
    mentions: Vec<Value>,
    unread: Vec<Value>,
}

impl List {
    fn add(&mut self, stage: Option<Uuid>, part: &str, path: Option<&str>, found: Vec<Found>) {
        let mut counts = BTreeMap::<(bool, String, bool), usize>::new();
        for f in found {
            let what = (f.style, f.what, !f.replaceable);
            *counts.entry(what).or_default() += 1;
        }
        for ((style, what, stays), count) in counts {
            let part = if style && path.is_none() {
                "style"
            } else {
                part
            };
            self.mentions.push(json!({
                "stage": stage, "part": part, "path": path, "what": what, "count": count,
                "replaceable": !stays,
            }));
        }
    }

    /// For parts in which a placeholder means nothing.
    fn plain(&mut self, names: &Names, stage: Option<Uuid>, part: &str, texts: &[&str]) {
        let found = texts.iter().flat_map(|text| names.in_text(text));
        let found = found.map(|f| Found {
            replaceable: false,
            ..f
        });
        self.add(stage, part, None, found.collect());
    }

    fn html(&mut self, names: &Names, stage: Option<Uuid>, html: &str) {
        self.add(stage, "page", None, names.in_html(html));
    }

    fn files(&mut self, names: &Names, stage: Option<Uuid>, html: &str, files: &Files) {
        self.unread(stage, None, embedded(html));
        for (path, file) in files {
            let mut found = names.in_text(path);
            let content = read(file);
            if let Some(text) = &content {
                found.extend(match file.content_type.as_str() {
                    SVG => names.in_html(text),
                    _ => names.in_code(text),
                });
            }
            for f in &mut found {
                (f.replaceable, f.style) = (false, false);
            }
            self.add(stage, "file", Some(path), found);
            let files = match content {
                Some(text) if file.content_type != SVG => embedded(&text),
                Some(_) => 1,
                None => usize::from(!is_font(&file.content_type)),
            };
            self.unread(stage, Some(path), files);
        }
    }

    fn unread(&mut self, stage: Option<Uuid>, path: Option<&str>, count: usize) {
        if count > 0 {
            let entry = json!({"stage": stage, "path": path, "count": count});
            self.unread.push(entry);
        }
    }
}

const SVG: &str = "image/svg+xml";

fn is_font(content_type: &str) -> bool {
    content_type.starts_with("font/") || content_type == "application/vnd.ms-fontobject"
}

/// The content of a file that is text.
fn read(file: &File) -> Option<String> {
    let text = [SVG, "text/css", "text/javascript", "application/json"];
    text.contains(&file.content_type.as_str())
        .then(|| String::from_utf8_lossy(&file.data).into_owned())
}

/// The longest description of a file that stands in a text.
const KIND_MAX: usize = 200;

/// Files and drawings that stand in the text itself. What a font looks like says nothing.
fn embedded(text: &str) -> usize {
    let text = text.to_ascii_lowercase();
    let starts = text.match_indices("data:").map(|(at, _)| &text[at + 5..]);
    let files = starts.filter(|rest| {
        // What it is stands before the comma. `{data:a,b}` in a script is something else.
        let end = rest.bytes().take(KIND_MAX).position(|b| b == b',');
        let Some(kind) = end.map(|end| &rest[..end]) else {
            return false;
        };
        let fits = |c: char| c.is_ascii_alphanumeric() || "/;=.+-_%".contains(c);
        let named = kind.is_empty() || kind.starts_with(';') || kind.contains('/');
        let file = named && kind.chars().all(fits) && !kind.contains("font");
        file || kind.starts_with("image/")
    });
    files.count() + text.matches("<svg").count()
}

/// Every text in a rule.
fn texts<'a>(value: &'a Value, all: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => all.push(text),
        Value::Array(list) => list.iter().for_each(|v| texts(v, all)),
        Value::Object(fields) => fields.values().for_each(|v| texts(v, all)),
        _ => {}
    }
}

fn of_page(names: &Names, row: &StageRow, files: &Files, list: &mut List) {
    let (id, page) = (Some(row.id), &row.content);
    list.plain(names, id, "name", &[&page.name]);
    list.plain(names, id, "address", &[&page.slug]);
    list.html(names, id, &page.html);
    let fields = page.fields.as_array().into_iter().flatten();
    let labels: Vec<&str> = fields.filter_map(|f| f["label"].as_str()).collect();
    list.plain(names, id, "field", &labels);
    let mut rules = Vec::new();
    texts(&page.rules, &mut rules);
    list.plain(names, id, "rule", &rules);
    list.files(names, id, &page.html, files);
}

/// Where the scenario names its company, what of it nobody but a person can look at, and as `seen`
/// when it had last changed.
pub async fn list(
    ctx: &AppContext,
    s: &Scenario,
    company: Option<&Company>,
) -> Result<Value, ApiError> {
    let mut list = List::default();
    if let Some(company) = company {
        let pool = &ctx.db.pool;
        let names = Arc::new(names(ctx, company).await?);
        let about = &s.about;
        list.plain(&names, None, "name", &[&about.name, &about.description]);
        let tags: Vec<&str> = about.tags.iter().map(String::as_str).collect();
        list.plain(&names, None, "tag", &tags);
        let end = about.redirect_url.as_deref().unwrap_or_default();
        list.plain(&names, None, "end", &[end]);
        if let Some(email) = siphon_db::emails::of(pool, s.id).await? {
            let mut files = page_files::read_all(ctx, Owner::Email(email.id)).await?;
            attachments::drop_unused(&email.content.attachments, &mut files);
            let names = names.clone();
            let work = move || {
                let email = &email.content;
                list.add(None, "subject", None, names.in_text(&email.subject));
                list.html(&names, None, &email.html);
                list.add(None, "text", None, names.in_text(&email.text));
                for a in &email.attachments {
                    let parts = [&a.name, &a.title, &a.text, &a.button].into_iter();
                    let found = parts.flat_map(|part| names.in_text(part));
                    let found = found.chain(names.in_html(&a.html)).collect();
                    list.add(None, "attachment", Some(&a.name), found);
                    // The only name of it that people know.
                    if let Some(file) = files.remove(&a.file) {
                        files.insert(a.name.clone(), file);
                    }
                }
                list.files(&names, None, &email.html, &files);
                list
            };
            list = aside(work).await?;
        }
        for row in siphon_db::scenarios::stages(pool, &[s.id]).await? {
            let files = page_files::read_all(ctx, Owner::Stage(row.id)).await?;
            let names = names.clone();
            let work = move || {
                of_page(&names, &row, &files, &mut list);
                list
            };
            list = aside(work).await?;
        }
    }
    Ok(json!({"seen": s.updated, "mentions": list.mentions, "unread": list.unread}))
}

#[cfg(test)]
mod tests {
    use super::embedded;

    #[test]
    fn files_in_the_text_are_counted() {
        for (text, count) in [
            ("<img src='data:image/png;base64,AA'><svg></svg>", 2),
            ("url(\"data:image/svg+xml; charset='utf-8',%3Csvg%3E\")", 1),
            ("<a href='DATA:text/html,<b>x</b>'>", 1),
            ("<a href='data:,Hello'><a href='data:;base64,SGk='>", 2),
            ("url(data:font/woff2;base64,AA)", 0),
            ("f({data:a,b:1}); x = {data: b/c, d}; metadata: 1, 2", 0),
        ] {
            assert_eq!(embedded(text), count, "{text}");
        }
        // Without a limit it would read to the end of the text each time: that takes minutes.
        let before = std::time::Instant::now();
        assert_eq!(embedded(&"data:".repeat(200_000)), 0);
        assert!(before.elapsed().as_secs() < 10, "{:?}", before.elapsed());
    }
}
