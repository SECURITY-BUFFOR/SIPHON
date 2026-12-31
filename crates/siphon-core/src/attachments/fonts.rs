//! How wide a text is. The letters are as wide as those of Arial, Calibri, Times New Roman and
//! Courier New, which nobody may pass on.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use siphon_db::emails::PaperFont;
use ttf_parser::Face;

pub struct Font {
    pub data: &'static [u8],
    pub face: Face<'static>,
    /// In a PDF.
    pub name: &'static str,
    /// Among all fonts.
    pub number: usize,
}

macro_rules! fonts {
    ($($name:literal),*) => {
        [$((include_bytes!(concat!("fonts/", $name, ".ttf")).as_slice(), $name)),*]
    };
}

/// For each family: as it is, bold, italic, and both.
static ALL: LazyLock<Vec<Font>> = LazyLock::new(|| {
    let all = fonts!(
        "LiberationSans-Regular",
        "LiberationSans-Bold",
        "LiberationSans-Italic",
        "LiberationSans-BoldItalic",
        "Carlito-Regular",
        "Carlito-Bold",
        "Carlito-Italic",
        "Carlito-BoldItalic",
        "LiberationSerif-Regular",
        "LiberationSerif-Bold",
        "LiberationSerif-Italic",
        "LiberationSerif-BoldItalic",
        "LiberationMono-Regular",
        "LiberationMono-Bold",
        "LiberationMono-Italic",
        "LiberationMono-BoldItalic"
    );
    let fonts = all.into_iter().enumerate();
    let fonts = fonts.map(|(number, (data, name))| Font {
        data,
        face: Face::parse(data, 0).expect("the font is part of SIPHON"),
        name,
        number,
    });
    fonts.collect()
});

pub fn font(family: PaperFont, bold: bool, italic: bool) -> &'static Font {
    let family = match family {
        PaperFont::Arial => 0,
        PaperFont::Calibri => 1,
        PaperFont::Times => 2,
        PaperFont::Courier => 3,
    };
    &ALL[family * 4 + usize::from(bold) + 2 * usize::from(italic)]
}

/// The file of a font, for browsers on computers without it.
pub fn file(name: &str) -> Option<&'static [u8]> {
    ALL.iter().find(|f| f.name == name).map(|f| f.data)
}

/// As people know it, and as their programs find it.
pub fn name(family: PaperFont) -> &'static str {
    match family {
        PaperFont::Arial => "Arial",
        PaperFont::Calibri => "Calibri",
        PaperFont::Times => "Times New Roman",
        PaperFont::Courier => "Courier New",
    }
}

/// The font and those that can stand for it, for browsers.
pub fn for_browsers(family: PaperFont) -> &'static str {
    match family {
        PaperFont::Arial => "Arial, 'Liberation Sans', Helvetica, sans-serif",
        PaperFont::Calibri => "Calibri, Carlito, sans-serif",
        PaperFont::Times => "'Times New Roman', 'Liberation Serif', Times, serif",
        PaperFont::Courier => "'Courier New', 'Liberation Mono', Courier, monospace",
    }
}

/// The one that a list of fonts means, if it is one of these.
pub fn family(list: &str) -> Option<PaperFont> {
    let first = list.split(',').next()?.trim().trim_matches(['"', '\'']);
    let all = [
        PaperFont::Arial,
        PaperFont::Calibri,
        PaperFont::Times,
        PaperFont::Courier,
    ];
    let is = |family: &PaperFont| name(*family).eq_ignore_ascii_case(first);
    all.into_iter().find(is)
}

impl Font {
    pub fn has(&self, c: char) -> bool {
        self.face.glyph_index(c).is_some()
    }

    fn of_letter(&self, c: char) -> f64 {
        // What this font does not have stands there in another one.
        let font = if self.has(c) { self } else { self.other() };
        let letter = font.face.glyph_index(c).unwrap_or_default();
        let width = font.face.glyph_hor_advance(letter).unwrap_or_default();
        f64::from(width) / f64::from(font.face.units_per_em())
    }

    /// The one that has the most letters, for those that this one lacks.
    pub fn other(&self) -> &'static Font {
        &ALL[self.number % 4]
    }

    pub fn width(&self, text: &str, size: f64) -> f64 {
        text.chars().map(|c| self.of_letter(c)).sum::<f64>() * size
    }

    /// How high Office programs make a line of it, at the size 1.
    pub fn line(&self) -> f64 {
        let units = f64::from(self.face.units_per_em());
        let (up, down) = self.heights();
        up + down + f64::from(self.face.line_gap()) / units
    }

    /// How far the letters go up from their line, and down, at the size 1.
    pub fn heights(&self) -> (f64, f64) {
        let units = f64::from(self.face.units_per_em());
        let (up, down) = (self.face.ascender(), self.face.descender());
        (f64::from(up) / units, -f64::from(down) / units)
    }
}

/// The letters that no PDF from here can show, for people to read.
pub fn missing(text: &str) -> String {
    let font = &ALL[0];
    let letters = text.chars();
    let letters = letters.filter(|c| !c.is_control() && !font.has(*c));
    let letters: BTreeSet<char> = letters.collect();
    let shown: Vec<String> = letters.iter().take(10).map(char::to_string).collect();
    shown.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_as_wide_as_those_of_the_real_fonts() {
        // From the tables of Arial, Calibri, Times New Roman and Courier New.
        for (family, bold, width) in [
            (PaperFont::Arial, false, 0.556),
            (PaperFont::Calibri, false, 0.507),
            (PaperFont::Times, true, 0.5),
            (PaperFont::Courier, false, 0.6),
        ] {
            let found = font(family, bold, false).width("0", 1.0);
            assert!((found - width).abs() < 0.001, "{family:?}: {found}");
        }
        for (family, line) in [(PaperFont::Arial, 1.149), (PaperFont::Calibri, 1.221)] {
            let found = font(family, false, false).line();
            assert!((found - line).abs() < 0.002, "{family:?}: {found}");
        }
        assert_eq!(family("\"Times New Roman\", Times"), Some(PaperFont::Times));
        assert_eq!(family("Papyrus"), None);
        assert_eq!(missing("zażółć 你"), "你");
    }
}
