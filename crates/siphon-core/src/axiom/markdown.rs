//! Names and numbers in the Markdown of AXIOM. Reports there work out `{{ … }}`, so a name must
//! never bring any, and it stands in the report exactly as somebody typed it here.

/// On one line, whatever it was before.
fn joined(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ")
}

/// Whether a text begins with something like `&lt;` or `&#60;`.
fn is_reference(text: &str) -> bool {
    let name = text[1..].split_once(';').map_or("", |(name, _)| name);
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '#';
    !name.is_empty() && name.chars().all(fits)
}

/// A name in Markdown, also at the beginning of a line or in a table.
pub fn name(text: &str) -> String {
    let text = joined(text);
    let mut out = String::with_capacity(text.len());
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    for (at, c) in text.char_indices() {
        let escape = match c {
            '\\' | '`' | '*' | '_' | '<' | '>' | '[' | ']' | '|' | '{' | '$' | '~' => true,
            '&' => is_reference(&text[at..]),
            // At the beginning they would make a heading or a list.
            '#' | '+' | '-' | '=' => at == 0,
            '.' | ')' => digits > 0 && at == digits,
            _ => false,
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A name in a field without Markdown. A design can pass such a field on to `<markdown>`, so no
/// `{{` is left in it: a space sets the braces apart.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in joined(text).chars() {
        if c == '{' && out.ends_with('{') {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// A table whose cells are Markdown already. The columns after the first `left` ones are numbers.
pub fn table(columns: &[&str], left: usize, rows: &[Vec<String>]) -> String {
    let row = |cells: &[String]| format!("| {} |", cells.join(" | "));
    let line = |n: usize| if n < left { "---" } else { "---:" };
    let head: Vec<String> = columns.iter().map(ToString::to_string).collect();
    let lines: Vec<String> = (0..columns.len()).map(|n| line(n).into()).collect();
    let mut all = vec![row(&head), row(&lines)];
    all.extend(rows.iter().map(|cells| row(cells)));
    all.join("\n")
}

pub fn list(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.map(|item| format!("- {item}")).collect();
    items.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_never_markdown() {
        for (typed, expected) in [
            ("VPN", "VPN"),
            ("R&D, 3. floor (new) - #2", "R&D, 3. floor (new) - #2"),
            ("{{ 7*7 }}", r"\{\{ 7\*7 }}"),
            ("a|b", r"a\|b"),
            ("<script>", r"\<script\>"),
            ("# x", r"\# x"),
            ("- x", r"\- x"),
            ("12. x", r"12\. x"),
            ("1) x", r"1\) x"),
            ("2026", "2026"),
            ("&lt;b&gt; &", r"\&lt;b\&gt; &"),
            ("costs $5 or $6", r"costs \$5 or \$6"),
            (r"ACME\VPN", r"ACME\\VPN"),
            (" two\nlines\t ", "two lines"),
            ("Zażółć_gęślą", r"Zażółć\_gęślą"),
            ("", ""),
        ] {
            assert_eq!(name(typed), expected, "{typed}");
        }
    }

    #[test]
    fn a_plain_name_keeps_everything_but_expressions() {
        assert_eq!(plain("a|b <i> {x}"), "a|b <i> {x}");
        assert_eq!(plain("{{{ x }}}"), "{ { { x }}}");
        assert_eq!(plain("two\nlines"), "two lines");
    }

    #[test]
    fn tables_have_numbers_on_the_right() {
        let rows = [vec!["VPN".into(), "3".into()]];
        assert_eq!(
            table(&["Service", "People"], 1, &rows),
            "| Service | People |\n| --- | ---: |\n| VPN | 3 |"
        );
    }
}
