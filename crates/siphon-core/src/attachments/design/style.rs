//! What a style says, as far as every kind of file can show it.

use siphon_db::emails::PaperFont;

use super::super::fonts;

// ---- colours ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour([u8; 3]);

pub const WHITE: Colour = Colour([0xff; 3]);
pub const BLACK: Colour = Colour([0; 3]);
/// Of a link in a text.
pub const LINK: Colour = Colour([0x05, 0x63, 0xc1]);
const DARK: Colour = Colour([0x1f, 0x29, 0x33]);

const NAMES: [(&str, u32); 24] = [
    ("black", 0x00_0000),
    ("silver", 0xc0_c0c0),
    ("gray", 0x80_8080),
    ("grey", 0x80_8080),
    ("white", 0xff_ffff),
    ("maroon", 0x80_0000),
    ("red", 0xff_0000),
    ("purple", 0x80_0080),
    ("fuchsia", 0xff_00ff),
    ("magenta", 0xff_00ff),
    ("green", 0x00_8000),
    ("lime", 0x00_ff00),
    ("olive", 0x80_8000),
    ("yellow", 0xff_ff00),
    ("navy", 0x00_0080),
    ("blue", 0x00_00ff),
    ("teal", 0x00_8080),
    ("aqua", 0x00_ffff),
    ("cyan", 0x00_ffff),
    ("orange", 0xff_a500),
    ("pink", 0xff_c0cb),
    ("brown", 0xa5_2a2a),
    ("gold", 0xff_d700),
    ("violet", 0xee_82ee),
];

impl Colour {
    /// `None` when it is no colour, or one that cannot be seen.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        if let Some(digits) = text.strip_prefix('#') {
            let digits: Vec<u8> = digits
                .chars()
                .map(|c| c.to_digit(16).and_then(|n| u8::try_from(n).ok()))
                .collect::<Option<_>>()?;
            return match digits.as_slice() {
                [r, g, b] => Some(Self([r * 17, g * 17, b * 17])),
                [.., 0, 0] if digits.len() == 8 => None,
                [a, b, c, d, e, f, ..] if [6, 8].contains(&digits.len()) => {
                    Some(Self([a * 16 + b, c * 16 + d, e * 16 + f]))
                }
                _ => None,
            };
        }
        if let Some(parts) = text.strip_prefix("rgb") {
            let parts = parts.trim_start_matches('a').trim();
            let parts = parts.strip_prefix('(')?.strip_suffix(')')?;
            let parts = parts.split([',', ' ', '/']).filter(|p| !p.is_empty());
            let parts: Vec<f64> = parts.map(|p| p.parse().ok()).collect::<Option<_>>()?;
            if parts.len() < 3 || parts.get(3).is_some_and(|alpha| *alpha <= 0.0) {
                return None;
            }
            let part = |n: usize| parts[n].clamp(0.0, 255.0).round() as u8;
            return Some(Self([part(0), part(1), part(2)]));
        }
        let (_, number) = NAMES.iter().find(|(name, _)| *name == text)?;
        let [_, r, g, b] = number.to_be_bytes();
        Some(Self([r, g, b]))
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

    pub fn bytes(self) -> [u8; 3] {
        self.0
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
    pub fn text(self) -> Self {
        if self.is_dark() { WHITE } else { DARK }
    }
}

// ---- lengths ----

/// So many points are a millimetre.
pub const MM: f64 = 72.0 / 25.4;
/// So many points are a pixel.
pub const PX: f64 = 0.75;
const LONGEST: f64 = 3000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    Points(f64),
    /// Of what is around it.
    Part(f64),
}

impl Length {
    /// `size` is that of the text around it. Nothing is shorter than nothing.
    pub fn read(text: &str, size: f64) -> Option<Self> {
        let text = text.trim();
        let end = text.find(|c: char| !(c.is_ascii_digit() || "+-.".contains(c)));
        let (number, unit) = text.split_at(end.unwrap_or(text.len()));
        let number: f64 = number.parse().ok()?;
        let points = match unit.trim().to_ascii_lowercase().as_str() {
            "pt" => number,
            "px" => number * PX,
            "mm" => number * MM,
            "cm" => number * MM * 10.0,
            "in" => number * 72.0,
            "pc" => number * 12.0,
            "em" => number * size,
            "rem" => number * 12.0,
            "%" => return Some(Self::Part((number / 100.0).clamp(0.0, 1.0))),
            "" if number == 0.0 => 0.0,
            _ => return None,
        };
        points
            .is_finite()
            .then_some(Self::Points(points.clamp(0.0, LONGEST)))
    }

    pub fn of(self, whole: f64) -> f64 {
        match self {
            Self::Points(points) => points,
            Self::Part(part) => part * whole,
        }
    }
}

/// A length that is no part of something else.
pub fn points(text: &str, size: f64) -> Option<f64> {
    match Length::read(text, size)? {
        Length::Points(points) => Some(points),
        Length::Part(_) => None,
    }
}

// ---- declarations ----

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// What an element says about its look, each side for itself.
#[derive(Clone, Debug, Default)]
pub struct Style(Vec<(String, String)>);

/// Parts between these letters that stand in no brackets and quotation marks.
fn parts(text: &str, ends: fn(char) -> bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut from, mut depth, mut quoted) = (0, 0, None);
    for (at, c) in text.char_indices() {
        match (quoted, c) {
            (Some(mark), c) if c == mark => quoted = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quoted = Some(c),
            (None, '(' | '{') => depth += 1,
            (None, ')' | '}') => depth -= 1,
            (None, c) if depth <= 0 && ends(c) => {
                parts.push(&text[from..at]);
                from = at + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[from..]);
    let parts = parts.into_iter().map(str::trim);
    parts.filter(|part| !part.is_empty()).collect()
}

fn words(text: &str) -> Vec<&str> {
    parts(text, char::is_whitespace)
}

/// The kinds of lines that every file can show.
const LINES: [&str; 5] = ["none", "solid", "dashed", "dotted", "double"];

impl Style {
    pub fn of(text: &str) -> Self {
        let mut style = Self::default();
        for declaration in parts(text, |c| c == ';') {
            if let Some((name, value)) = declaration.split_once(':') {
                let value = value.trim();
                let value = value.strip_suffix("!important").unwrap_or(value).trim();
                style.add(&name.trim().to_ascii_lowercase(), value);
            }
        }
        style
    }

    fn put(&mut self, name: String, value: &str) {
        self.0.retain(|(n, _)| *n != name);
        self.0.push((name, value.into()));
    }

    fn add(&mut self, name: &str, value: &str) {
        let some = words(value);
        let of_sides = |n: usize| match (n, some.len()) {
            (_, 0) => "",
            (3, 4) => some[3],
            (1 | 3, 2..) => some[1],
            (2, 3..) => some[2],
            _ => some[0],
        };
        let mut border = |sides: &[&str]| {
            for side in sides {
                for what in ["width", "style", "color"] {
                    self.put(format!("border-{side}-{what}"), "");
                }
                for word in &some {
                    let what = if LINES.contains(word) || *word == "hidden" {
                        "style"
                    } else if ["thin", "medium", "thick"].contains(word)
                        || Length::read(word, 12.0).is_some()
                    {
                        "width"
                    } else {
                        "color"
                    };
                    self.put(format!("border-{side}-{what}"), word);
                }
            }
        };
        match name {
            "margin" | "padding" => {
                for (n, side) in SIDES.iter().enumerate() {
                    self.put(format!("{name}-{side}"), of_sides(n));
                }
            }
            "border-width" | "border-style" | "border-color" => {
                for (n, side) in SIDES.iter().enumerate() {
                    self.put(name.replacen('-', &format!("-{side}-"), 1), of_sides(n));
                }
            }
            "border" => border(&SIDES),
            "border-top" | "border-right" | "border-bottom" | "border-left" => {
                border(&[&name["border-".len()..]]);
            }
            // One for all corners.
            "border-radius" | "border-top-left-radius" => {
                self.put("border-radius".into(), some.first().copied().unwrap_or(""));
            }
            "background" => {
                self.put(
                    "background-color".into(),
                    some.first().copied().unwrap_or(""),
                );
            }
            "text-decoration" => self.put("text-decoration-line".into(), value),
            _ => self.put(name.into(), value),
        }
    }

    pub fn get(&self, name: &str) -> &str {
        let found = self.0.iter().rfind(|(n, _)| n == name);
        found.map_or("", |(_, value)| value)
    }

    pub fn has(&self, name: &str) -> bool {
        !self.get(name).is_empty()
    }

    pub fn colour(&self, name: &str) -> Option<Colour> {
        Colour::read(self.get(name))
    }

    pub fn font(&self) -> Option<PaperFont> {
        fonts::family(self.get("font-family"))
    }

    /// Whether something stands free on its page.
    pub fn is_free(&self) -> bool {
        self.get("position") == "absolute"
    }

    /// The four sides of something, from the top around to the left.
    pub fn sides(&self, name: &str, size: f64) -> [Option<f64>; 4] {
        SIDES.map(|side| points(self.get(&format!("{name}-{side}")), size))
    }

    pub fn edges(&self, size: f64) -> [Edge; 4] {
        SIDES.map(|side| {
            let part = |what: &str| self.get(&format!("border-{side}-{what}"));
            let kind = match part("style") {
                "solid" => Line::Solid,
                "dashed" => Line::Dashed,
                "dotted" => Line::Dotted,
                "double" => Line::Double,
                _ => return Edge::NONE,
            };
            let width = match part("width") {
                "thin" => 0.75,
                "" | "medium" => 2.25,
                "thick" => 3.75,
                width => points(width, size).unwrap_or(0.0),
            };
            let colour = Colour::read(part("color")).unwrap_or(DARK);
            Edge {
                width: width.min(30.0),
                kind,
                colour,
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Solid,
    Dashed,
    Dotted,
    Double,
}

/// A line at one side of something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub width: f64,
    pub kind: Line,
    pub colour: Colour,
}

impl Edge {
    pub const NONE: Self = Self {
        width: 0.0,
        kind: Line::Solid,
        colour: BLACK,
    };

    pub fn is_seen(&self) -> bool {
        self.width > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_read_as_people_write_them() {
        for (text, hex) in [
            ("#6a3fc4", "6A3FC4"),
            (" #FC0 ", "FFCC00"),
            ("rgb(1, 2,3)", "010203"),
            ("rgba(255, 0, 0, 0.5)", "FF0000"),
            ("Navy", "000080"),
        ] {
            assert_eq!(Colour::read(text).map(Colour::hex).as_deref(), Some(hex));
        }
        for text in [
            "",
            "transparent",
            "#12",
            "rgba(1,2,3,0)",
            "#ffffff00",
            "url(x)",
        ] {
            assert_eq!(Colour::read(text), None, "{text}");
        }
        assert_eq!(Colour([0x6a, 0x3f, 0xc4]).text(), WHITE);
        assert_eq!(Colour([0xff, 0xe0, 0x66]).text(), DARK);
    }

    #[test]
    fn lengths_are_points() {
        let read = |text: &str| Length::read(text, 10.0);
        assert_eq!(read("25.4mm"), Some(Length::Points(72.0)));
        assert_eq!(read("16px"), Some(Length::Points(12.0)));
        assert_eq!(read("1.5em"), Some(Length::Points(15.0)));
        assert_eq!(read("50%"), Some(Length::Part(0.5)));
        assert_eq!(read("-3pt"), Some(Length::Points(0.0)));
        assert_eq!(read("9e9pt"), None);
        assert_eq!(read("12"), None);
        assert_eq!(read("auto"), None);
    }

    #[test]
    fn styles_say_something_about_each_side() {
        let style = Style::of(
            "margin: 1pt 2pt 3pt; PADDING:4pt;padding-left: 5pt; border: 1pt solid rgb(1, 2, 3); \
             border-bottom: none; font-family: \"Times New Roman\", serif; background: #fff",
        );
        assert_eq!(style.sides("margin", 1.0), [1.0, 2.0, 3.0, 2.0].map(Some));
        assert_eq!(style.sides("padding", 1.0), [4.0, 4.0, 4.0, 5.0].map(Some));
        let edges = style.edges(1.0);
        assert_eq!(edges.map(|e| e.width), [1.0, 1.0, 0.0, 1.0]);
        assert_eq!(edges[0].colour, Colour([1, 2, 3]));
        assert_eq!(style.font(), Some(PaperFont::Times));
        assert_eq!(style.colour("background-color"), Some(WHITE));
    }
}
