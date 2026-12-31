//! Addresses in pages and styles: where they stand, and what they mean.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

/// What an address in a page leads to, for a browser that loads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Address {
    /// A file, as a path from the page.
    File(String),
    /// Another server.
    Elsewhere(String),
    /// Nothing that has to be loaded: `data:`, a place in the page, a placeholder.
    Nothing,
}

/// An address as programs understand it.
fn plain(address: &str) -> String {
    let address = address.trim().chars();
    address
        .filter(|c| !matches!(c, '\n' | '\r' | '\t'))
        .collect()
}

/// Reads an address that stands in a file in `folder`, which is empty for the page itself.
pub fn read(address: &str, folder: &str) -> Address {
    let address = plain(address);
    if address.contains("{{") {
        return Address::Nothing;
    }
    let slashes = address.replace('\\', "/");
    let scheme = address.split_once(':').map(|(scheme, _)| scheme);
    let scheme = scheme.filter(|s| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if let Some(scheme) = scheme {
        let web = ["http", "https"]
            .iter()
            .any(|w| scheme.eq_ignore_ascii_case(w));
        return if web {
            Address::Elsewhere(address)
        } else {
            Address::Nothing
        };
    }
    if slashes.starts_with("//") {
        return Address::Elsewhere(address);
    }
    let path = slashes.split(['?', '#']).next().unwrap_or_default();
    if path.is_empty() {
        return Address::Nothing;
    }
    let path = urlencoding::decode(path).map_or_else(|_| path.to_string(), |p| p.into_owned());
    let folder = if path.starts_with('/') { "" } else { folder };
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    if parts.is_empty() || path.contains('\0') {
        return Address::Nothing;
    }
    Address::File(parts.join("/"))
}

/// The only placeholders that an email loads: the logo and the QR code, which it brings along.
static ALONG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A\{\{\s*(company\.logo|qrcode)\s*\}\}\z").expect("the pattern is right")
});

/// Reads an address that an email loads. Whatever does not come along with it is elsewhere, so
/// that no server learns who opens it.
pub fn read_in_email(address: &str, folder: &str) -> Address {
    let found = read(address, folder);
    if found != Address::Nothing {
        return found;
    }
    let address = plain(address);
    let begins = |with: &str| {
        let start = address.get(..with.len());
        start.is_some_and(|s| s.eq_ignore_ascii_case(with))
    };
    let along = begins("cid:") || begins("data:") && !begins("data:text/");
    if address.is_empty() || address.starts_with('#') || along || ALONG.is_match(&address) {
        Address::Nothing
    } else {
        Address::Elsewhere(address)
    }
}

/// The path under which a page finds a file that it writes like this.
pub fn file_path(address: &str) -> Option<String> {
    match read(address, "") {
        Address::File(path) => Some(path),
        _ => None,
    }
}

/// The folder of a file.
pub fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The host of an address on another server.
pub fn host(address: &str) -> &str {
    let rest = address.split_once("//").map_or(address, |(_, rest)| rest);
    let rest = rest.trim_start_matches(['/', '\\']);
    rest.split(['/', '?', '#', '\\']).next().unwrap_or(rest)
}

/// What the value of an attribute makes a browser load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loads {
    One,
    /// Several, as in `srcset`.
    Set,
    Nothing,
}

/// All names in small letters. `rel` counts only for `link`.
pub fn loads(tag: &str, attribute: &str, rel: &str) -> Loads {
    match (tag, attribute) {
        ("img" | "source", "srcset") | ("link", "imagesrcset") => Loads::Set,
        (
            "img" | "source" | "input" | "audio" | "video" | "track" | "script" | "embed"
            | "iframe" | "frame",
            "src",
        )
        | ("video", "poster")
        | ("object", "data")
        | ("image" | "use" | "feimage", "href" | "xlink:href")
        | (_, "background") => Loads::One,
        ("link", "href") => {
            let mut words = rel.split_ascii_whitespace();
            let loaded = words.any(|word| {
                let word = word.to_ascii_lowercase();
                word.contains("icon")
                    || word.starts_with("pre")
                    || ["stylesheet", "manifest", "modulepreload", "dns-prefetch"]
                        .contains(&word.as_str())
            });
            if loaded { Loads::One } else { Loads::Nothing }
        }
        _ => Loads::Nothing,
    }
}

/// Whether the `href` of an element is a link that people follow. Those with `v:` are the
/// shapes of Outlook.
pub fn is_link(tag: &str) -> bool {
    matches!(tag, "a" | "area") || tag.starts_with("v:")
}

/// The same as [`loads`] for emails: everything that any program may load. An email shows
/// nothing but what it brings along, so one attribute too many does no harm.
pub fn loads_in_email(tag: &str, attribute: &str) -> Loads {
    let name = attribute.rsplit(':').next().unwrap_or_default();
    match name {
        "srcset" | "imagesrcset" => Loads::Set,
        "src" | "background" | "poster" | "data" | "lowsrc" | "dynsrc" => Loads::One,
        "href" if !is_link(tag) || attribute == "o:href" => Loads::One,
        _ => Loads::Nothing,
    }
}

/// The HTML in the text of a comment that only Outlook reads: `[if mso]>…<![endif]`.
pub fn for_outlook(comment: &str) -> Option<Range<usize>> {
    if !comment.trim_start().starts_with("[if") {
        return None;
    }
    let from = comment.find("]>")? + 2;
    let to = comment[from..].rfind("<![endif]");
    Some(from..to.map_or(comment.len(), |to| from + to))
}

/// Puts `with` in the places, which are in order.
pub fn replaced(text: &str, places: Vec<(Range<usize>, String)>) -> Option<String> {
    if places.is_empty() {
        return None;
    }
    let mut new = String::with_capacity(text.len());
    let mut from = 0;
    for (place, with) in places {
        new.push_str(&text[from..place.start]);
        new.push_str(&with);
        from = place.end;
    }
    new.push_str(&text[from..]);
    Some(new)
}

/// Asks for every address in the value of a `srcset`. Returns the new value if one changes.
pub fn in_set(text: &str, mut change: impl FnMut(&str) -> Option<String>) -> Option<String> {
    let mut places = Vec::new();
    let mut at = 0;
    loop {
        let rest = &text[at..];
        let skipped = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if skipped.is_empty() {
            return replaced(text, places);
        }
        at += rest.len() - skipped.len();
        let end = skipped.find(|c: char| c.is_ascii_whitespace());
        let address = &skipped[..end.unwrap_or(skipped.len())];
        let plain = address.trim_end_matches(',');
        if let Some(new) = change(plain) {
            places.push((at..at + plain.len(), new));
        }
        at += address.len();
        if plain.len() == address.len() {
            // The size follows, up to the next comma.
            at += text[at..].find(',').unwrap_or(text.len() - at);
        }
    }
}

/// Asks for every address in a style. Returns the new style if one changes.
pub fn in_style(text: &str, mut change: impl FnMut(&str) -> Option<String>) -> Option<String> {
    let bytes = text.as_bytes();
    // Where a string that begins at `at` ends, behind its quotation mark.
    let string = |at: usize| {
        let mut end = at + 1;
        while end < bytes.len() && bytes[end] != bytes[at] && bytes[end] != b'\n' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        (end + 1).min(bytes.len())
    };
    // What is in it. Browsers end the last string themselves.
    let inside = |from: usize, to: usize| {
        let ended = to > from + 1 && [bytes[from], b'\n'].contains(&bytes[to - 1]);
        let to = if ended { to - 1 } else { to };
        unescaped(text.get(from + 1..to).unwrap_or_default())
    };
    // Where a name that begins at `at` ends, with its escapes.
    let name = |at: usize| {
        let mut end = at;
        while let Some(&byte) = bytes.get(end) {
            if byte == b'\\' {
                end = escape(text, end);
            } else if byte.is_ascii_alphanumeric() || b"-_".contains(&byte) || byte >= 0x80 {
                end += 1;
            } else {
                break;
            }
        }
        end
    };
    let mut places = Vec::new();
    let mut import = false;
    // For each open bracket, whether the strings in it are addresses.
    let mut sets: Vec<bool> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'/' if text[at..].starts_with("/*") => {
                at = text[at + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| at + end + 4);
            }
            b'"' | b'\'' => {
                let end = string(at);
                if (import || sets.last() == Some(&true))
                    && let Some(new) = change(&inside(at, end))
                {
                    places.push((at..end, format!("\"{new}\"")));
                }
                at = end;
            }
            b'(' => {
                sets.push(false);
                at += 1;
            }
            b')' => {
                sets.pop();
                at += 1;
            }
            b'@' => {
                let end = name(at + 1);
                import = unescaped(&text[at + 1..end]).eq_ignore_ascii_case("import");
                at = end;
            }
            b';' | b'{' | b'}' => {
                import = false;
                sets.clear();
                at += 1;
            }
            _ => {
                let end = name(at);
                if end == at || bytes.get(end) != Some(&b'(') {
                    at = end.max(at + 1);
                    continue;
                }
                let function = unescaped(&text[at..end]).to_ascii_lowercase();
                if function != "url" {
                    sets.push(function.ends_with("image-set"));
                    at = end + 1;
                    continue;
                }
                let mut from = end + 1;
                while from < bytes.len() && bytes[from].is_ascii_whitespace() {
                    from += 1;
                }
                let quoted = matches!(bytes.get(from), Some(b'"' | b'\''));
                let behind = if quoted { string(from) } else { from };
                let mut end = behind;
                while end < bytes.len() && bytes[end] != b')' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                // Browsers end the last one themselves.
                let end = end.min(bytes.len());
                let address = if quoted {
                    inside(from, behind)
                } else {
                    unescaped(text[from..end].trim_end())
                };
                let end = (end + 1).min(bytes.len());
                if let Some(new) = change(&address) {
                    places.push((at..end, format!("url(\"{new}\")")));
                }
                at = end;
            }
        }
    }
    replaced(text, places)
}

/// Where the escape of a style ends that begins at `at`.
fn escape(text: &str, at: usize) -> usize {
    let mut chars = text[at + 1..].chars().peekable();
    let mut end = at + 1;
    let mut digits = 0;
    while digits < 6
        && let Some(digit) = chars.next_if(char::is_ascii_hexdigit)
    {
        (digits, end) = (digits + 1, end + digit.len_utf8());
    }
    let last = match digits {
        0 => chars.next(),
        _ => chars.next_if(char::is_ascii_whitespace),
    };
    end + last.map_or(0, char::len_utf8)
}

/// The text behind the escapes of a style: `\29` and `\)` are both a bracket.
fn unescaped(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            plain.push(c);
            continue;
        }
        let mut code = String::new();
        while code.len() < 6 {
            let Some(digit) = chars.next_if(char::is_ascii_hexdigit) else {
                break;
            };
            code.push(digit);
        }
        if code.is_empty() {
            plain.extend(chars.next());
            continue;
        }
        chars.next_if(char::is_ascii_whitespace);
        let code = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32);
        plain.push(code.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(of: impl Fn(&mut dyn FnMut(&str) -> Option<String>) -> Option<String>) -> Vec<String> {
        let mut found = Vec::new();
        let unchanged = of(&mut |a| {
            found.push(a.to_string());
            None
        });
        assert_eq!(unchanged, None);
        found
    }

    #[test]
    fn sets_are_read_like_in_a_browser() {
        let found = |text: &str| list(|change| in_set(text, change));
        assert_eq!(found("a.png 1x, b.png 2x"), ["a.png", "b.png"]);
        assert_eq!(found("a.png, b.png"), ["a.png", "b.png"]);
        assert_eq!(found(" a,b.png 2x,"), ["a,b.png"]);
        assert_eq!(
            found("data:image/gif;base64,AA== 1x"),
            ["data:image/gif;base64,AA=="]
        );
        assert_eq!(found(" , "), [""; 0]);
        let new = in_set("a.png 1x, b.png 2x", |a| (a == "b.png").then(|| "ż".into()));
        assert_eq!(new.unwrap(), "a.png 1x, ż 2x");
    }

    #[test]
    fn styles_are_read_like_in_a_browser() {
        let found = |text: &str| list(|change| in_style(text, change));
        assert_eq!(
            found("a{b:url(a\\).png)} c{d:url( \"b(1).png\" ),url('ż.png')}"),
            ["a).png", "b(1).png", "ż.png"]
        );
        assert_eq!(
            found("@import \"a.css\" screen; @import 'b\\2e css';"),
            ["a.css", "b.css"]
        );
        assert_eq!(
            found("a{content:\"url(x.png)\"} /* url(y.png) */ b{c:curl(z.png)}"),
            [""; 0]
        );
        // Broken ones end, too.
        for broken in [
            "url(",
            "url(\"a",
            "'",
            "/*",
            "@import \"",
            "\\",
            "url('ż",
            "a\\ż",
            "\"\\",
        ] {
            in_style(broken, |_| Some("x".into()));
        }
        assert_eq!(
            in_style("ż{a:url( x )}", |_| Some("y".into())).unwrap(),
            "ż{a:url(\"y\")}"
        );
    }
}
