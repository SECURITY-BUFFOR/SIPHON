//! What stands in a file that SIPHON makes, before it is a file of some kind.

use chrono::{DateTime, Utc};
use siphon_protocol::text;

use crate::pages::Brand;

/// A part of a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// The link, which is shown as it is.
    Link,
}

pub type Line = Vec<Piece>;

pub struct Sheet<'a> {
    pub title: String,
    pub text: Vec<Line>,
    /// What the link is called. Empty: there is none.
    pub button: String,
    pub link: String,
    /// Where the QR code leads.
    pub code: Option<String>,
    /// The address of the invisible picture.
    pub picture: String,
    pub logo: Option<Logo<'a>>,
    pub colour: Colour,
    /// Who wrote it: the company.
    pub author: String,
    pub now: DateTime<Utc>,
}

impl Sheet<'_> {
    /// The text without empty lines at its end.
    pub fn lines(&self) -> &[Line] {
        let last = self.text.iter().rposition(|line| !is_empty(line));
        &self.text[..last.map_or(0, |at| at + 1)]
    }

    /// Whether anything in it leads to the link.
    pub fn has_link(&self) -> bool {
        !self.button.is_empty() || self.text.iter().any(|line| line.contains(&Piece::Link))
    }
}

pub fn is_empty(line: &Line) -> bool {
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

// ---- the company ----

/// A picture that Office programs and PDF files know.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub data: &'a [u8],
    pub is_png: bool,
    pub width: u32,
    pub height: u32,
    /// So many numbers are one dot. 0 when it does not matter.
    pub colours: u8,
}

pub enum Logo<'a> {
    Picture(Picture<'a>),
    /// There is no such picture, but there is this name.
    Name {
        name: &'a str,
        /// The logo, which browsers can show.
        picture: Option<(&'a str, &'a [u8])>,
    },
}

impl<'a> Logo<'a> {
    pub fn of(brand: &'a Brand) -> Self {
        let logo = brand.logo.as_ref();
        match logo.and_then(|file| picture(&file.data)) {
            Some(picture) => Self::Picture(picture),
            None => Self::Name {
                name: &brand.name,
                picture: logo.map(|file| (file.content_type.as_str(), file.data.as_slice())),
            },
        }
    }

    /// The picture for browsers.
    pub fn for_browsers(&self) -> Option<(&str, &[u8])> {
        match self {
            Self::Picture(p) if p.is_png => Some(("image/png", p.data)),
            Self::Picture(p) => Some(("image/jpeg", p.data)),
            Self::Name { picture, .. } => *picture,
        }
    }
}

/// What a PNG or JPEG says about its size.
pub fn picture(data: &[u8]) -> Option<Picture<'_>> {
    let (is_png, width, height, colours) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let number = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
        (true, number(16)?, number(20)?, 0)
    } else if data.starts_with(b"\xff\xd8") {
        let (width, height, colours) = size_of_jpeg(data)?;
        (false, width, height, colours)
    } else {
        return None;
    };
    (width > 0 && height > 0).then_some(Picture {
        data,
        is_png,
        width,
        height,
        colours,
    })
}

fn size_of_jpeg(data: &[u8]) -> Option<(u32, u32, u8)> {
    let mut at = 2;
    loop {
        let [mark, kind] = *data.get(at..at + 2)? else {
            return None;
        };
        if mark != 0xff {
            return None;
        }
        // Empty ones before a mark, and marks without a length.
        if kind == 0xff {
            at += 1;
            continue;
        }
        if kind == 0x01 || (0xd0..=0xd8).contains(&kind) {
            at += 2;
            continue;
        }
        let number = |at: usize| Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
        let is_size = (0xc0..=0xcf).contains(&kind) && ![0xc4, 0xc8, 0xcc].contains(&kind);
        if is_size {
            let (width, height) = (number(at + 7)?, number(at + 5)?);
            return Some((width.into(), height.into(), *data.get(at + 9)?));
        }
        at += 2 + usize::from(number(at + 2)?);
    }
}

impl Picture<'_> {
    /// Its size when it has to fit into this one.
    pub fn within(&self, width: f64, height: f64) -> (f64, f64) {
        let (own_width, own_height) = (f64::from(self.width), f64::from(self.height));
        let scale = (width / own_width).min(height / own_height).min(1.0);
        (own_width * scale, own_height * scale)
    }
}

/// The colour of the company.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour([u8; 3]);

impl Colour {
    pub fn of(text: &str) -> Self {
        let part = |at: usize| u8::from_str_radix(text.get(at..at + 2)?, 16).ok();
        let read = || Some([part(1)?, part(3)?, part(5)?]);
        Self(read().unwrap_or([0x33, 0x33, 0x33]))
    }

    /// As in `6A3FC4`.
    pub fn hex(self) -> String {
        let [r, g, b] = self.0;
        format!("{r:02X}{g:02X}{b:02X}")
    }

    /// As parts of one.
    pub fn parts(self) -> [f64; 3] {
        self.0.map(|part| f64::from(part) / 255.0)
    }

    /// Whether white can be read on it.
    pub fn is_dark(self) -> bool {
        let [r, g, b] = self.parts().map(|part| match part {
            part if part <= 0.040_45 => part / 12.92,
            part => ((part + 0.055) / 1.055).powf(2.4),
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b < 0.4
    }

    /// The colour of a text on it.
    pub fn text(self) -> &'static str {
        if self.is_dark() { "FFFFFF" } else { "1F2933" }
    }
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

    #[test]
    fn pictures_say_how_large_they_are() {
        let jpeg = b"\xff\xd8\xff\xe0\x00\x04ab\xff\xff\xc4\x00\x02\xff\xc2\x00\x08\x08\x00\x10\x01\x00\x03";
        let found = picture(jpeg).map(|p| (p.is_png, p.width, p.height));
        assert_eq!(found, Some((false, 256, 16)));
        for broken in [
            &b"\xff\xd8"[..],
            b"\xff\xd8\xff",
            b"\x89PNG\r\n\x1a\n",
            b"GIF89a",
        ] {
            assert!(picture(broken).is_none(), "{broken:?}");
        }
        let wide = picture(jpeg).map(|p| p.within(128.0, 100.0));
        assert_eq!(wide, Some((128.0, 8.0)));
    }

    #[test]
    fn text_on_a_colour_can_be_read() {
        assert_eq!(Colour::of("#6a3fc4").text(), "FFFFFF");
        assert_eq!(Colour::of("#ffe066").text(), "1F2933");
        assert_eq!(Colour::of("#6a3fc4").hex(), "6A3FC4");
        assert_eq!(Colour::of("red").hex(), "333333");
    }
}
