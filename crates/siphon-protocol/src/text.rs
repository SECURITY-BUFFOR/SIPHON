//! Placeholders in pages and emails: `{{ first_name }}` becomes the first name of the person.
//! They only put text in, never a part of the page itself.

use std::ops::Range;

/// What is known of a person.
pub const PERSON: [&str; 6] = [
    "first_name",
    "last_name",
    "full_name",
    "email",
    "department",
    "position",
];
/// What is known of the company.
pub const COMPANY: [&str; 4] = [
    "company.name",
    "company.support_address",
    "company.logo",
    "company.colour",
];
/// The address of the first page. Only emails have it.
pub const LINK: &str = "link";
/// A picture with a QR code that leads there as well. In a text it is the address itself. Only
/// emails and the files that come with them have it.
pub const QR_CODE: &str = "qrcode";
/// Before the name of another column of a list, as in `extra.office`. Only for emails.
pub const EXTRA: &str = "extra.";
/// Where the message of a rule goes when a page asks again.
pub const MESSAGE: &str = "message";

/// What two spellings of a department or a position have in common: "Sales", "sales " and "SALES"
/// are the same.
pub fn same_name(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// Everything between double braces, with its place in the text. The name can be one that does not
/// exist.
pub fn placeholders(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find("{{") {
        let open = from + open;
        let Some(close) = text[open + 2..].find("}}") else {
            break;
        };
        let close = open + 2 + close;
        // Braces before that were never closed.
        let open = text[open..close].rfind("{{").map_or(open, |at| open + at);
        found.push((open..close + 2, text[open + 2..close].trim()));
        from = close + 2;
    }
    found
}

/// Text that can stand in a page and in the value of an attribute, and holds no placeholder.
pub fn escaped(text: &str) -> String {
    let mut to = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => to.push_str("&amp;"),
            '<' => to.push_str("&lt;"),
            '>' => to.push_str("&gt;"),
            '"' => to.push_str("&quot;"),
            '\'' => to.push_str("&#39;"),
            '{' => to.push_str("&#123;"),
            '}' => to.push_str("&#125;"),
            c => to.push(c),
        }
    }
    to
}

/// Puts the values into a page, as text. A placeholder without a value stays as it is.
pub fn fill(text: &str, value: impl Fn(&str) -> Option<String>) -> String {
    fill_plain(text, |name| value(name).map(|value| escaped(&value)))
}

/// The same for a text that is no HTML.
pub fn fill_plain(text: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut filled = String::with_capacity(text.len());
    let mut from = 0;
    for (place, name) in placeholders(text) {
        let Some(value) = value(name) else { continue };
        filled.push_str(&text[from..place.start]);
        filled.push_str(&value);
        from = place.end;
    }
    filled.push_str(&text[from..]);
    filled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_text_and_nothing_else() {
        let value = |name: &str| (name == "first_name").then(|| "<b> & \"x\" '{{ email }}'".into());
        let page = "<p title=\"{{first_name}}\">Ż {{ first_name }}</p>";
        let filled = fill(page, value);
        let safe = "&lt;b&gt; &amp; &quot;x&quot; &#39;&#123;&#123; email &#125;&#125;&#39;";
        assert_eq!(filled, format!("<p title=\"{safe}\">Ż {safe}</p>"));
        assert_eq!(fill(&filled, |_| Some("again".into())), filled);
        assert_eq!(
            fill_plain("Hi {{first_name}}!", value),
            "Hi <b> & \"x\" '{{ email }}'!"
        );
    }

    #[test]
    fn unknown_names_are_found_and_stay() {
        let page = "{{ nope }}{{}} {{ a b }} { x } a{b{c}} {{ open {{\n email }} }} {{";
        let found: Vec<&str> = placeholders(page).into_iter().map(|(_, n)| n).collect();
        assert_eq!(found, ["nope", "", "a b", "email"]);
        for (place, name) in placeholders(page) {
            assert!(page[place.clone()].starts_with("{{") && page[place.clone()].ends_with("}}"));
            assert!(page[place].contains(name));
        }
        assert_eq!(fill(page, |_| None), page);
    }
}
