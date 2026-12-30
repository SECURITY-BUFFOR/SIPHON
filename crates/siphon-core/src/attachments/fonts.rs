//! How wide a text is, and where its lines end. The letters are as wide as those of Arial.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use ttf_parser::Face;

use super::sheet::{Line, Piece};

pub struct Font {
    pub data: &'static [u8],
    pub face: Face<'static>,
    /// In a PDF.
    pub name: &'static str,
}

fn font(data: &'static [u8], name: &'static str) -> Font {
    Font {
        data,
        face: Face::parse(data, 0).expect("the font is part of SIPHON"),
        name,
    }
}

pub static REGULAR: LazyLock<Font> = LazyLock::new(|| {
    let data = include_bytes!("fonts/LiberationSans-Regular.ttf");
    font(data, "LiberationSans")
});
pub static BOLD: LazyLock<Font> = LazyLock::new(|| {
    let data = include_bytes!("fonts/LiberationSans-Bold.ttf");
    font(data, "LiberationSans-Bold")
});

impl Font {
    fn of_letter(&self, c: char) -> f64 {
        let letter = self.face.glyph_index(c).unwrap_or_default();
        let width = self.face.glyph_hor_advance(letter).unwrap_or_default();
        f64::from(width) / f64::from(self.face.units_per_em())
    }

    pub fn width(&self, text: &str, size: f64) -> f64 {
        text.chars().map(|c| self.of_letter(c)).sum::<f64>() * size
    }

    /// Breaks a line so that nothing is wider than `width`. A word that is too long goes on in the
    /// next line.
    pub fn wrap(&self, line: &Line, link: &str, size: f64, width: f64) -> Vec<Vec<Word>> {
        let mut rows = vec![Vec::new()];
        let mut used = 0.0;
        for word in words(line, link) {
            let wide = self.width(&word.text, size);
            let blank = word.text.trim().is_empty();
            if used + wide <= width || blank {
                used += wide;
                push(&mut rows, word);
                continue;
            }
            if used > 0.0 {
                rows.push(Vec::new());
                used = 0.0;
            }
            // A blank before it has ended the last line.
            let mut part = String::new();
            for c in word.text.chars() {
                let wide = self.of_letter(c) * size;
                if used + wide > width && !part.is_empty() {
                    let text = std::mem::take(&mut part);
                    push(&mut rows, Word { text, ..word });
                    rows.push(Vec::new());
                    used = 0.0;
                }
                part.push(c);
                used += wide;
            }
            push(&mut rows, Word { text: part, ..word });
        }
        rows
    }
}

/// Words side by side, or one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub is_link: bool,
}

/// Adds a word to the last row, together with the one before it.
fn push(rows: &mut [Vec<Word>], word: Word) {
    let Some(row) = rows.last_mut() else { return };
    match row.last_mut() {
        Some(last) if last.is_link == word.is_link => last.text.push_str(&word.text),
        _ => row.push(word),
    }
}

/// The words of a line, and the blanks between them.
fn words(line: &Line, link: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    for piece in line {
        let text = match piece {
            Piece::Link => {
                words.push(Word {
                    text: link.into(),
                    is_link: true,
                });
                continue;
            }
            Piece::Text(text) => text,
        };
        let mut blank = None;
        for c in text.chars() {
            if blank != Some(c == ' ') {
                blank = Some(c == ' ');
                words.push(Word {
                    text: String::new(),
                    is_link: false,
                });
            }
            if let Some(word) = words.last_mut() {
                word.text.push(c);
            }
        }
    }
    words
}

/// The letters that no PDF from here can show, for people to read.
pub fn missing(texts: &[&str]) -> String {
    let letters = texts.iter().flat_map(|text| text.chars());
    let letters = letters.filter(|c| !c.is_control() && REGULAR.face.glyph_index(*c).is_none());
    let letters: BTreeSet<char> = letters.collect();
    let shown: Vec<String> = letters.iter().take(10).map(char::to_string).collect();
    shown.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_end_between_words() {
        let line = vec![
            Piece::Text("one two  three ".into()),
            Piece::Link,
            Piece::Text("!".into()),
        ];
        let width = REGULAR.width("one two  ", 10.0);
        let rows = REGULAR.wrap(&line, "http://a.example/", 10.0, width);
        let texts = |row: &Vec<Word>| row.iter().map(|w| w.text.clone()).collect::<Vec<_>>();
        let rows: Vec<Vec<String>> = rows.iter().map(texts).collect();
        assert_eq!(rows[..2], [["one two  "], ["three "]]);
        assert_eq!(rows[2..].concat().concat(), "http://a.example/!");
        assert!(rows.len() >= 4, "{rows:?}");
        assert_eq!(REGULAR.wrap(&Line::new(), "x", 10.0, 50.0), [[]; 1]);
    }
}
