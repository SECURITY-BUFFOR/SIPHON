//! What stands in an invitation: a title, lines of text and a link.

use siphon_protocol::text;

/// A part of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// The link, which is shown as it is.
    Link,
}

pub type Line = Vec<Piece>;

pub struct Sheet {
    pub title: String,
    pub text: Vec<Line>,
    /// What the link is called. Empty: there is none.
    pub button: String,
    pub link: String,
    /// Who wrote it: the company.
    pub author: String,
}

impl Sheet {
    /// The text without empty lines at its end.
    pub fn lines(&self) -> &[Line] {
        let last = self.text.iter().rposition(|line| !is_empty(line));
        &self.text[..last.map_or(0, |at| at + 1)]
    }
}

fn is_empty(line: &Line) -> bool {
    line.iter().all(|piece| match piece {
        Piece::Text(text) => text.trim().is_empty(),
        Piece::Link => false,
    })
}

/// Text without what no XML can have, in one line.
pub fn clean(text: &str) -> String {
    let letters = text
        .chars()
        .map(|c| if c == '\t' || c == '\n' { ' ' } else { c });
    let letters = letters.filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'));
    letters.collect::<String>().trim().to_string()
}

/// The lines of a text. `fill` puts in everything but the link.
pub fn lines(text: &str, fill: impl Fn(&str) -> String) -> Vec<Line> {
    // A name can stand in several lines, so it is read as a whole first.
    let mut pieces = Vec::new();
    let mut from = 0;
    for (place, name) in text::placeholders(text) {
        if name == text::LINK {
            pieces.push(Piece::Text(fill(&text[from..place.start])));
            pieces.push(Piece::Link);
            from = place.end;
        }
    }
    pieces.push(Piece::Text(fill(&text[from..])));
    let mut lines = vec![Line::new()];
    for piece in pieces {
        let Piece::Text(text) = piece else {
            lines.extend(lines.is_empty().then(Line::new));
            if let Some(line) = lines.last_mut() {
                line.push(Piece::Link);
            }
            continue;
        };
        for (number, part) in text.replace("\r\n", "\n").split(['\n', '\r']).enumerate() {
            if number > 0 {
                lines.push(Line::new());
            }
            let part = part.replace('\t', "    ");
            let part: String = part
                .chars()
                .filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'))
                .collect();
            if let Some(line) = lines.last_mut().filter(|_| !part.is_empty()) {
                line.push(Piece::Text(part));
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_becomes_lines() {
        let fill = |text: &str| text.replace("{{ x }}", "1\r\n2");
        let text = |t: &str| Piece::Text(t.into());
        assert_eq!(
            lines("a\tb {{ link }} c\n\n{{ x }}!\u{1}", fill),
            [
                vec![text("a    b "), Piece::Link, text(" c")],
                vec![],
                vec![text("1")],
                vec![text("2!")]
            ]
        );
        assert_eq!(lines("", fill), [Line::new()]);
    }
}
