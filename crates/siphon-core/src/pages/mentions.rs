//! Where a page or a text still names a company, and the same without its name.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use html_escape::decode_html_entities;
use lol_html::html_content::{Element, TextType};
use lol_html::{RewriteStrSettings, doc_comments, doc_text, element, end_tag, rewrite_str};
use siphon_protocol::text;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use super::address;
use super::email::COMMENT;
use super::inspect::attribute;
use super::render::NESTED_MAX;

/// Legal forms as they stand at the end of a name, without dots and spaces.
const FORMS: [&str; 57] = [
    "ab",
    "ag",
    "aps",
    "as",
    "a/s",
    "bv",
    "co",
    "company",
    "corp",
    "corporation",
    "doo",
    "ev",
    "gmbh",
    "gmbh&co",
    "gmbh&cokg",
    "&co",
    "&cokg",
    "inc",
    "incorporated",
    "kft",
    "kg",
    "kgaa",
    "limited",
    "llc",
    "llp",
    "lp",
    "ltd",
    "nv",
    "ohg",
    "oy",
    "oyj",
    "plc",
    "psa",
    "pte",
    "pty",
    "sa",
    "sarl",
    "sas",
    "sc",
    "se",
    "sl",
    "spa",
    "spj",
    "spk",
    "spp",
    "spzoo",
    "spzook",
    "srl",
    "sro",
    "ug",
    "zrt",
    "spolkaakcyjna",
    "spolkacywilna",
    "spolkajawna",
    "spolkakomandytowa",
    "spolkazoo",
    "spolkazograniczonaodpowiedzialnoscia",
];
/// What stands before the country in the ending of a domain. With it the ending has two parts.
const ENDINGS: [&str; 44] = [
    "ac",
    "biz",
    "co",
    "com",
    "ed",
    "edu",
    "go",
    "gob",
    "gouv",
    "gov",
    "gv",
    "info",
    "ltd",
    "mil",
    "ne",
    "net",
    "nom",
    "or",
    "org",
    "plc",
    "sch", // Regions of Poland.
    "bialystok",
    "bielsko",
    "bydgoszcz",
    "czest",
    "gda",
    "gdansk",
    "gdynia",
    "katowice",
    "krakow",
    "lodz",
    "lublin",
    "malopolska",
    "mazowsze",
    "olsztyn",
    "opole",
    "poznan",
    "radom",
    "rzeszow",
    "slask",
    "szczecin",
    "torun",
    "waw",
    "wroclaw",
];
/// Most words of a legal form.
const FORM_WORDS: usize = 5;
/// Elements that do not end a word.
const INLINE: [&str; 21] = [
    "a", "abbr", "acronym", "b", "bdi", "bdo", "big", "em", "font", "i", "ins", "mark", "nobr",
    "s", "small", "span", "strong", "sub", "sup", "u", "wbr",
];
/// Attributes that people read.
const READ: [&str; 12] = [
    "alt",
    "aria-description",
    "aria-label",
    "aria-placeholder",
    "aria-roledescription",
    "aria-valuetext",
    "content",
    "label",
    "placeholder",
    "summary",
    "title",
    "value",
];
/// How far around a name to look for the rest of an address, in characters.
const AROUND: usize = 200;
/// Stands between texts that have nothing to do with each other.
const APART: char = '\0';

/// A place that names the company.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The name, domain or service as the company has it.
    pub what: String,
    pub place: Range<usize>,
    /// Whether `{{ company.name }}` can stand there instead.
    pub replaceable: bool,
    /// In a style or a script.
    pub style: bool,
}

struct Term {
    /// As the company has it.
    what: String,
    /// As it is looked for.
    folded: String,
    /// Whether it is the name of the company.
    name: bool,
}

/// What names a company. Longer terms come first.
#[derive(Default)]
pub struct Names {
    /// The name, and the part of each domain that says whose it is.
    own: Vec<Term>,
    /// Domains and addresses.
    hosts: Vec<Term>,
    /// Names of services.
    others: Vec<Term>,
}

fn terms(all: impl IntoIterator<Item = String>) -> Vec<Term> {
    let mut terms = Vec::<Term>::new();
    for what in all {
        let folded = Text::plain(&what).folded.trim().to_string();
        let new = terms.iter().all(|t| t.folded != folded);
        if new && folded.contains(char::is_alphanumeric) {
            terms.push(Term {
                what,
                folded,
                name: false,
            });
        }
    }
    terms.sort_by_key(|t| std::cmp::Reverse(t.folded.len()));
    terms
}

/// A name without the legal form at its end.
fn without_form(name: &str) -> &str {
    let mut name = name.trim();
    'again: loop {
        let mut start = name.len();
        for _ in 0..FORM_WORDS {
            let Some(space) = name[..start].trim_end().rfind(char::is_whitespace) else {
                return name;
            };
            start = space;
            let form = Text::plain(&name[space..]).folded;
            let form = form.replace([' ', '.', ','], "");
            let rest = name[..space].trim_end().trim_end_matches(',');
            if FORMS.contains(&form.as_str()) && rest.contains(char::is_alphanumeric) {
                name = rest;
                continue 'again;
            }
        }
        return name;
    }
}

/// The part of a domain that says whose it is: the last one before the ending.
fn owner(domain: &str) -> Option<&str> {
    let mut parts = domain.trim_end_matches('.').rsplit('.');
    let country = parts.next()?;
    let part = parts.next()?;
    if country.len() == 2 && ENDINGS.contains(&part.to_lowercase().as_str()) {
        return parts.next();
    }
    Some(part)
}

impl Names {
    /// `addresses` are those of websites and of people, and the names of these people.
    pub fn new(name: &str, domains: &[String], addresses: &[String], services: &[String]) -> Self {
        let mut own = terms([name.trim().to_string(), without_form(name).to_string()]);
        own.iter_mut().for_each(|t| t.name = true);
        let mut hosts = terms(domains.iter().chain(addresses).cloned());
        let mut others = terms(services.iter().cloned());
        let owners = domains.iter().filter_map(|domain| owner(domain));
        let mut owners = terms(owners.map(String::from));
        // The same as the name can be replaced.
        let new = |t: &Term| own.iter().all(|name| name.folded != t.folded);
        owners.retain(new);
        hosts.retain(new);
        others.retain(new);
        own.extend(owners);
        own.sort_by_key(|t| std::cmp::Reverse(t.folded.len()));
        Self { own, hosts, others }
    }

    /// In a text without HTML.
    pub fn in_text(&self, text: &str) -> Vec<Found> {
        let mut found = Vec::new();
        self.look(&Text::plain(text), true, false, &mut found);
        finished(text, found)
    }

    /// In a style, a script or something like it.
    pub fn in_code(&self, text: &str) -> Vec<Found> {
        let mut found = Vec::new();
        self.look(&Text::plain(text), false, true, &mut found);
        finished(text, found)
    }

    pub fn in_html(&self, html: &str) -> Vec<Found> {
        let mut found = Vec::new();
        self.look_in(html, 0..html.len(), 0, &mut found);
        finished(html, found)
    }

    /// In HTML that stands in other HTML so many times.
    fn look_in(&self, html: &str, part: Range<usize>, depth: usize, found: &mut Vec<Found>) {
        let parts = Parts::of(html, part);
        self.look(&parts.text, true, false, found);
        self.look(&parts.read, true, false, found);
        self.look(&parts.other, false, false, found);
        self.look(&parts.code, false, true, found);
        for nested in parts.nested {
            if depth < NESTED_MAX {
                self.look_in(html, nested, depth + 1, found);
            } else {
                let mut text = Text::default();
                text.push(html, nested, false);
                self.look(&text, false, false, found);
            }
        }
    }

    fn look(&self, text: &Text, replaceable: bool, style: bool, found: &mut Vec<Found>) {
        let mut add = |term: &Term, place: &Range<usize>, replaceable: bool| {
            let (place, whole) = text.source(place);
            found.push(Found {
                what: term.what.clone(),
                place,
                replaceable: replaceable && whole,
                style,
            });
        };
        let mut taken = vec![false; text.folded.len()];
        for (term, place) in text.find(&self.hosts, &mut taken) {
            add(term, &place, false);
        }
        // A name in one of them is not mentioned once more.
        for (term, place) in text.find(&self.own, &mut taken) {
            let replaceable = term.name && replaceable && !text.in_address(&place);
            add(term, &place, replaceable);
        }
        let mut taken = vec![false; text.folded.len()];
        for (term, place) in text.find(&self.others, &mut taken) {
            add(term, &place, false);
        }
    }
}

/// In the order of the text, without the names of placeholders.
fn finished(source: &str, mut found: Vec<Found>) -> Vec<Found> {
    let placeholders = text::placeholders(source);
    found.retain(|f| {
        let next = placeholders.partition_point(|(p, _)| p.end <= f.place.start);
        placeholders
            .get(next)
            .is_none_or(|(p, _)| p.start >= f.place.end)
    });
    found.sort_by_key(|f| (f.place.start, f.place.end));
    found
}

/// The text with a placeholder where the name can be replaced.
pub fn without(text: &str, found: &[Found]) -> String {
    let places = found.iter().filter(|f| f.replaceable);
    let places = places.map(|f| (f.place.clone(), "{{ company.name }}".to_string()));
    address::replaced(text, places.collect()).unwrap_or_else(|| text.into())
}

/// A text as names are looked for in it: small letters without accents, one space between words.
/// It knows where everything stands in the source.
#[derive(Default)]
struct Text {
    folded: String,
    /// For each character where it begins in `folded`, and its place in the source.
    places: Vec<(usize, Range<usize>)>,
}

impl Text {
    fn plain(text: &str) -> Self {
        let mut new = Self::default();
        new.push(text, 0..text.len(), false);
        new
    }

    fn put(&mut self, c: char, place: Range<usize>) {
        self.places.push((self.folded.len(), place));
        self.folded.push(c);
    }

    fn add(&mut self, c: char, place: Range<usize>) {
        if c.is_whitespace() {
            match self.places.last_mut() {
                Some((_, last)) if self.folded.ends_with(' ') && last.end == place.start => {
                    last.end = place.end;
                }
                _ => self.put(' ', place),
            }
            return;
        }
        for c in c.to_lowercase().nfkd() {
            // An accent of the letter before, or something that nobody sees.
            let unseen = matches!(
                c,
                '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
            );
            if unseen || is_combining_mark(c) {
                if let Some((_, last)) = self.places.last_mut()
                    && last.end == place.start
                {
                    last.end = place.end;
                }
                continue;
            }
            let c = match c {
                'ł' => 'l',
                // It has a meaning here.
                APART => ' ',
                c => c,
            };
            self.put(c, place.clone());
        }
    }

    /// Adds a part of the source, in which characters can be written as `&amp;`.
    fn push(&mut self, source: &str, part: Range<usize>, html: bool) {
        let mut at = part.start;
        while let Some(c) = source[at..part.end].chars().next() {
            let mut end = at + c.len_utf8();
            if c == '&' && html {
                let rest = &source.as_bytes()[at..part.end.min(at + 40)];
                if let Some(length) = rest.iter().position(|b| *b == b';') {
                    let written = &source[at..=at + length];
                    let meant = decode_html_entities(written);
                    if meant != written {
                        end = at + length + 1;
                        for c in meant.chars() {
                            self.add(c, at..end);
                        }
                        at = end;
                        continue;
                    }
                }
            }
            self.add(c, at..end);
            at = end;
        }
    }

    /// Something ends here, at this place of the source.
    fn end(&mut self, with: char, at: usize) {
        if !self.folded.is_empty() && !self.folded.ends_with(with) {
            self.put(with, at..at);
        }
    }

    /// Where a part of `folded` stands in the source, and whether nothing else is in between.
    fn source(&self, place: &Range<usize>) -> (Range<usize>, bool) {
        let from = self.places.partition_point(|(at, _)| *at < place.start);
        let to = self.places.partition_point(|(at, _)| *at < place.end);
        let places = &self.places[from..to];
        let whole = places.windows(2).all(|two| two[1].1.start <= two[0].1.end);
        let start = places.first().map_or(0, |(_, p)| p.start);
        let end = places.last().map_or(start, |(_, p)| p.end);
        (start..end, whole)
    }

    /// Every place of these terms as whole words. Longer terms come first and take theirs.
    fn find<'a>(&self, terms: &'a [Term], taken: &mut [bool]) -> Vec<(&'a Term, Range<usize>)> {
        let mut found = Vec::new();
        let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        for term in terms {
            let word = &term.folded;
            let (first, last) = (word.chars().next(), word.chars().next_back());
            let mut from = 0;
            while let Some(at) = self.folded[from..].find(word) {
                let start = from + at;
                let end = start + word.len();
                let before = self.folded[..start].chars().next_back();
                let after = self.folded[end..].chars().next();
                let part = letter(first) && letter(before) || letter(last) && letter(after);
                if part || taken[start] || taken[end - 1] {
                    from = start + first.map_or(1, char::len_utf8);
                    continue;
                }
                taken[start..end].fill(true);
                found.push((term, start..end));
                from = end;
            }
        }
        found
    }

    /// Whether this is part of an address, a path or the name of a file.
    fn in_address(&self, place: &Range<usize>) -> bool {
        let part = |c: &char| c.is_alphanumeric() || ".@/\\_:~%?=&#+-".contains(*c);
        let before = self.folded[..place.start].chars().rev();
        let before: Vec<char> = before.take_while(part).take(AROUND).collect();
        let after = self.folded[place.end..].chars();
        let mut around: String = before.into_iter().rev().collect();
        around.push('x');
        around.extend(after.take_while(part).take(AROUND));
        let around = around.trim_end_matches(['.', ':', '?', '-']);
        let chars: Vec<char> = around.chars().collect();
        around.starts_with('/')
            || around.contains(['@', '_', '=', '\\'])
            || around.contains("://")
            || chars.windows(3).any(|three| {
                three[1] == '.' && three[0].is_alphanumeric() && three[2].is_alphanumeric()
            })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// What people read, in one piece.
    Text,
    /// Something around it ends here.
    End,
    /// An attribute that people read.
    Read,
    /// Another attribute.
    Hidden,
    /// A style or a script in an attribute.
    Written,
    /// A style or a script.
    Code,
    Comment,
    /// HTML that is read by itself.
    Nested,
}

/// The parts of a page by what can be done with a name in them.
#[derive(Default)]
struct Parts {
    text: Text,
    read: Text,
    other: Text,
    code: Text,
    nested: Vec<Range<usize>>,
}

impl Parts {
    /// Reads this part of the source. All places are in the whole source.
    fn of(source: &str, part: Range<usize>) -> Self {
        let mut parts = Self::default();
        let Some(steps) = steps(&source[part.clone()], part.start) else {
            // Better too much than nothing.
            parts.other.push(source, part, true);
            return parts;
        };
        let mut steps = steps.into_iter().peekable();
        while let Some((kind, mut place)) = steps.next() {
            // A text can come in pieces, also in the middle of `&amp;`.
            while let Some((_, more)) =
                steps.next_if(|(next, more)| *next == kind && more.start == place.end)
            {
                place.end = more.end;
            }
            let (to, html) = match kind {
                Kind::Text => {
                    parts.text.push(source, place, true);
                    continue;
                }
                Kind::End => {
                    parts.text.end(' ', place.start);
                    continue;
                }
                Kind::Nested => {
                    parts.nested.push(place);
                    continue;
                }
                Kind::Read => (&mut parts.read, true),
                Kind::Hidden => (&mut parts.other, true),
                Kind::Comment => (&mut parts.other, false),
                Kind::Written => (&mut parts.code, true),
                Kind::Code => (&mut parts.code, false),
            };
            to.push(source, place.clone(), html);
            to.end(APART, place.end);
        }
        parts
    }
}

type Steps = Vec<(Kind, Range<usize>)>;

/// What stands in this HTML, one after the other, with places that count from `from`.
fn steps(html: &str, from: usize) -> Option<Steps> {
    let steps: Rc<RefCell<Steps>> = Rc::default();
    // Whether the text here is HTML again.
    let hides = Rc::new(Cell::new(false));
    let within = move |place: Range<usize>| from + place.start..from + place.end;
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            let tag = e.tag_name();
            for a in e.attributes() {
                let Some(place) = a.value_source_location().map(|l| l.bytes()) else {
                    continue;
                };
                let kind = attribute_kind(html, e, &tag, &a.name(), place.start);
                steps.borrow_mut().push((kind, within(place)));
            }
            if INLINE.contains(&tag.as_str()) {
                return Ok(());
            }
            let at = within(e.source_location().bytes()).start;
            steps.borrow_mut().push((Kind::End, at..at));
            hides.set(["noscript", "noembed", "noframes"].contains(&tag.as_str()));
            if e.can_have_content() {
                let (steps, hides) = (steps.clone(), hides.clone());
                e.on_end_tag(end_tag!(move |end| {
                    let at = within(end.source_location().bytes()).start;
                    steps.borrow_mut().push((Kind::End, at..at));
                    hides.set(false);
                    Ok(())
                }))?;
            }
            Ok(())
        }))
        .append_document_content_handler(doc_text!(|t| {
            let kind = match t.text_type() {
                TextType::RawText if hides.get() => Kind::Nested,
                TextType::RawText | TextType::ScriptData => Kind::Code,
                _ => Kind::Text,
            };
            let place = within(t.source_location().bytes());
            if !place.is_empty() {
                steps.borrow_mut().push((kind, place));
            }
            Ok(())
        }))
        .append_document_content_handler(doc_comments!(|c| {
            let place = within(c.source_location().bytes());
            let step = match address::for_outlook(&c.text()) {
                Some(html) => {
                    let from = place.start + COMMENT.len();
                    (Kind::Nested, from + html.start..from + html.end)
                }
                None => (Kind::Comment, place),
            };
            steps.borrow_mut().push(step);
            Ok(())
        }));
    rewrite_str(html, settings).ok()?;
    Some(steps.take())
}

fn attribute_kind(html: &str, e: &Element<'_, '_>, tag: &str, name: &str, at: usize) -> Kind {
    if name == "style" || name.starts_with("on") {
        return Kind::Written;
    }
    let before = at.checked_sub(1).map(|at| html.as_bytes()[at]);
    let quoted = matches!(before, Some(b'"' | b'\''));
    // Most values are only sent.
    let button =
        |kind: String| ["submit", "button", "reset"].contains(&kind.trim().to_lowercase().as_str());
    let shown = name != "value" || tag == "input" && attribute(e, "type").is_some_and(button);
    if quoted && shown && READ.contains(&name) {
        Kind::Read
    } else {
        Kind::Hidden
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acme() -> Names {
        let of = |text: &str| [text.to_string()];
        let (domain, help) = (of("acme.com"), of("help@acme.com"));
        Names::new("Acme Sp. z o.o.", &domain, &help, &of("Acme Berlin"))
    }

    /// What was found, and whether it can be replaced.
    fn all(found: Vec<Found>) -> Vec<(String, bool)> {
        let all = found.into_iter().map(|f| (f.what, f.replaceable));
        all.collect()
    }

    fn html(names: &Names, html: &str) -> Vec<(String, bool)> {
        all(names.in_html(html))
    }

    fn name(replaceable: bool) -> (String, bool) {
        ("Acme".into(), replaceable)
    }

    #[test]
    fn a_name_is_found_however_it_is_written() {
        let names = acme();
        for text in [
            "Sign in to ACME now",
            "acme's staff",
            "(Acme)",
            "<b>Acme</b>",
            "Acme-wide",
            "<p>Welcome</p>Acme<p>",
            "Ac\u{ad}me",
            "&#65;cme",
            "<p title=\"Acme\">",
            "<img alt='To Acme'>",
        ] {
            assert_eq!(html(&names, text), [name(true)], "{text}");
        }
        let long = [("Acme Sp. z o.o.".to_string(), true)];
        for text in [
            "Acme Sp. z o.o.",
            "ACME SP. Z O.O. is",
            "Acme&nbsp;Sp.\n z  o.o.",
        ] {
            assert_eq!(html(&names, text), long, "{text}");
        }
        // Parts of the name in different elements cannot be replaced at once.
        for text in ["<span>Ac</span><span>me</span>", "<p>A<b>cme</b></p>"] {
            assert_eq!(html(&names, text), [name(false)], "{text}");
        }
        let polish = Names::new("Żółć i Syn S.A.", &[], &[], &[]);
        let found = [("Żółć i Syn".to_string(), true)];
        for text in [
            "żółć i syn",
            "Zolc i Syn",
            "Z\u{307}o\u{301}łc\u{301} i Syn",
            "&#379;&oacute;łć i Syn",
        ] {
            assert_eq!(html(&polish, text), found, "{text}");
        }
        let sons = Names::new("Smith & Sons Ltd", &[], &[], &[]);
        assert_eq!(html(&sons, "Smith &amp; Sons")[0].0, "Smith & Sons");
        assert_eq!(all(sons.in_text("Smith & Sons"))[0].0, "Smith & Sons");
    }

    #[test]
    fn only_whole_words_count() {
        let post = Names::new("Post", &[], &[], &[]);
        for text in [
            "Postpone",
            "Composter",
            "a posting",
            "imposta",
            "Pöstchen",
            "{{ post }}",
        ] {
            assert_eq!(html(&post, text), [], "{text}");
        }
        assert_eq!(html(&post, "by post.").len(), 1);
        // Something without a letter would be everywhere.
        assert_eq!(
            html(&Names::new(" ", &[], &[], &[String::new()]), "a - b"),
            []
        );
        // The legal form alone is no name.
        assert_eq!(html(&Names::new("GmbH", &[], &[], &[]), "a GmbH").len(), 1);
        assert_eq!(html(&acme(), "Other Sp. z o.o."), []);
    }

    #[test]
    fn domains_addresses_and_services_are_found() {
        let names = acme();
        let host = ("acme.com".to_string(), false);
        for text in [
            "Go to www.acme.com!",
            "<a href=\"https://mail.acme.com/x\">Go</a>",
            "<img src=https://acme.com/a.png>",
            "bob@acme.com",
            "<script>go('https://acme.com')</script>",
            "<style>a{background:url(//acme.com/a.png)}</style>",
            "<!-- saved from https://ACME.com -->",
            "<form action=\"https://acme.com\">",
        ] {
            assert_eq!(html(&names, text), std::slice::from_ref(&host), "{text}");
        }
        let help = [("help@acme.com".to_string(), false)];
        assert_eq!(html(&names, "Write to help@acme.com."), help);
        assert_eq!(all(names.in_text("Write to help@acme.com.")), help);
        // A service keeps the rest of its name.
        let service = [name(true), ("Acme Berlin".to_string(), false)];
        assert_eq!(html(&names, "Sign in to Acme Berlin"), service);
        // The middle of a domain often is the short name of a company.
        let long = Names::new(
            "First Bank of Acme",
            &["it.acmebank.co.uk".into()],
            &[],
            &[],
        );
        assert_eq!(
            html(&long, "Your Acmebank card"),
            [("acmebank".to_string(), false)]
        );
        // It takes nothing away from a longer name, nor a shorter name from it.
        let of = |name: &str, domain: &str| Names::new(name, &[domain.into()], &[], &[]);
        let group = of("Acme Group", "acme.com");
        assert_eq!(
            html(&group, "Acme Group, acme and www.acme.com"),
            [
                ("Acme Group".to_string(), true),
                ("acme".to_string(), false),
                host.clone()
            ]
        );
        let short = of("Acme", "acme-group.com");
        assert_eq!(
            html(&short, "Acme, acme-group, acme-group.com"),
            [
                name(true),
                ("acme-group".to_string(), false),
                ("acme-group.com".to_string(), false)
            ]
        );
    }

    #[test]
    fn the_short_name_stands_before_the_ending_of_a_domain() {
        for (name, domain, text, short) in [
            (
                "PKO Bank Polski S.A.",
                "pko.com.pl",
                "Welcome to PKO",
                "pko",
            ),
            ("ABC Holding", "intranet.abc.pl", "Welcome to ABC", "abc"),
            ("Uniwersytet Warszawski", "uw.edu.pl", "Log in to UW", "uw"),
            (
                "Poczta",
                "poczta-polska.pl",
                "Poczta-Polska",
                "poczta-polska",
            ),
            ("First Bank", "mail.first.co.uk", "First card", "first"),
            ("Verein", "Verein-Nord.DE", "verein-nord", "Verein-Nord"),
        ] {
            let names = Names::new(name, &[domain.into()], &[], &[]);
            assert_eq!(all(names.in_text(text)), [(short.to_string(), false)]);
            // What every address has says nothing about the client.
            for other in [
                "https://www.example.com/",
                "https://www.example.edu/",
                "Open the intranet, or your mail",
                "co, com and org",
            ] {
                assert_eq!(all(names.in_text(other)), [], "{domain}: {other}");
            }
        }
        // Without a name in it only the whole domain is looked for.
        for domain in ["com.pl", "pl", "localhost", "co.uk"] {
            let names = Names::new("Acme", &[domain.into()], &[], &[]);
            assert_eq!(all(names.in_text("com, co and uk")), [], "{domain}");
        }
    }

    #[test]
    fn a_name_in_an_address_or_a_script_stays() {
        let names = acme();
        for text in [
            "See acme.org",
            "it@acme.org",
            "/acme/login",
            "https://portal.example/acme",
            "the file acme_logo",
            "<a href=\"/acme\">Go</a>",
            "<p class=\"acme\">",
            "<p title=Acme>",
            "<input type=hidden name=org value=\"Acme\">",
            "<!-- Acme -->",
            "<style>.acme{}</style>",
            "<script>let acme = 1</script>",
            "<p onclick=\"acme()\">",
        ] {
            let found = names.in_html(text);
            assert_eq!(all(found.clone()), [name(false)], "{text}");
            assert_eq!(without(text, &found), text);
        }
        let style = |text: &str| names.in_html(text)[0].style;
        assert!(style("<style>.acme{}</style>") && style("<p style=\"--acme:1\">"));
        assert!(!style("Acme"));
    }

    #[test]
    fn the_name_is_replaced_and_nothing_else_changes() {
        let names = acme();
        let page = "<!DOCTYPE html>\n<TITLE>Acme sp. z o.o.</title><style>.acme{}</style>\
            <p  Title='To ACME' class=acme>Hi &amp; {{ first_name }}, <b>Acme</b>: acme.com \u{17c}\
            <input type=submit value=\"Go to Acme\"><!--[if mso]><i>Acme</i><![endif]-->\
            <noscript><p>Acme</noscript><script>acme()</script>";
        let new = "<!DOCTYPE html>\n<TITLE>{{ company.name }}</title><style>.acme{}</style>\
            <p  Title='To {{ company.name }}' class=acme>Hi &amp; {{ first_name }}, \
            <b>{{ company.name }}</b>: acme.com \u{17c}\
            <input type=submit value=\"Go to {{ company.name }}\">\
            <!--[if mso]><i>{{ company.name }}</i><![endif]-->\
            <noscript><p>{{ company.name }}</noscript><script>acme()</script>";
        assert_eq!(without(page, &names.in_html(page)), new);
        let text = "Dear staff of Acme,\nsee https://acme.com/acme";
        let new = "Dear staff of {{ company.name }},\nsee https://acme.com/acme";
        assert_eq!(without(text, &names.in_text(text)), new);
        // What stands for another value is none of its names.
        let odd = Names::new("Company", &[], &[], &[]);
        assert_eq!(
            html(&odd, "<p title=\"{{ company.name }}\">{{ company.name }}"),
            []
        );
    }

    #[test]
    fn large_pages_take_no_long_time() {
        let hosts: Vec<String> = (0..50).map(|n| format!("site{n}.acme.com")).collect();
        let names = Names::new("Acme Sp. z o.o.", &hosts, &hosts, &hosts);
        let begun = std::time::Instant::now();
        for part in [
            "Acme",
            "<p title=\"Acme\">",
            "a.",
            "acme.",
            "&amp;",
            "{{",
            "<!--[if x]>",
        ] {
            names.in_html(&part.repeat(256 * 1024 / part.len()));
        }
        let took = begun.elapsed();
        assert!(took.as_secs() < 10, "{took:?}");
    }
}
