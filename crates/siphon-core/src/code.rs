//! QR codes with a link in them.

use qrcodegen::{QrCode, QrCodeEcc};

/// The empty frame around a code, in squares. Without it many phones find nothing.
pub const FRAME: usize = 4;
/// So many dots of a picture are one square of a code.
const SCALE: usize = 8;

/// The squares of a code, line by line.
pub struct Squares {
    code: QrCode,
}

impl Squares {
    /// A link is far shorter than what a code can hold. Of a longer text only its beginning is in it.
    pub fn of(text: &str) -> Self {
        const LONGEST: usize = 2000;
        let end = (0..=text.len().min(LONGEST)).rev();
        let end = end.into_iter().find(|at| text.is_char_boundary(*at));
        let text = &text[..end.unwrap_or(0)];
        let code = QrCode::encode_text(text, QrCodeEcc::Medium)
            .or_else(|_| QrCode::encode_text("", QrCodeEcc::Medium));
        Self {
            code: code.expect("an empty text fits"),
        }
    }

    /// Without the frame.
    pub fn count(&self) -> usize {
        usize::try_from(self.code.size()).unwrap_or(0)
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        let at = |n: usize| i32::try_from(n).unwrap_or(-1);
        self.code.get_module(at(x), at(y))
    }

    /// The dark ones that stand side by side, as where they begin, their line and how many they are.
    pub fn lines(&self) -> Vec<(usize, usize, usize)> {
        let mut lines = Vec::new();
        for y in 0..self.count() {
            let mut x = 0;
            while x < self.count() {
                let length = (x..self.count())
                    .take_while(|x| self.is_dark(*x, y))
                    .count();
                if length > 0 {
                    lines.push((x, y, length));
                }
                x += length.max(1);
            }
        }
        lines
    }
}

/// A code as a picture, black on white with its frame.
pub fn png(text: &str) -> Vec<u8> {
    picture(text, [0; 3])
}

/// The same with squares of this colour.
pub fn picture(text: &str, colour: [u8; 3]) -> Vec<u8> {
    let squares = Squares::of(text);
    let width = (squares.count() + 2 * FRAME) * SCALE;
    let mut dots = vec![255u8; width * width];
    for (x, y, length) in squares.lines() {
        let from = (x + FRAME) * SCALE;
        for line in (y + FRAME) * SCALE..(y + FRAME + 1) * SCALE {
            let start = line * width + from;
            dots[start..start + length * SCALE].fill(0);
        }
    }
    let mut picture = Vec::new();
    let side = u32::try_from(width).unwrap_or(0);
    let mut encoder = png::Encoder::new(&mut picture, side, side);
    encoder.set_depth(png::BitDepth::Eight);
    if colour == [0; 3] {
        encoder.set_color(png::ColorType::Grayscale);
    } else {
        encoder.set_color(png::ColorType::Indexed);
        dots.iter_mut().for_each(|dot| *dot = u8::from(*dot > 0));
        encoder.set_palette([colour, [255; 3]].concat());
    }
    let written = encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&dots));
    // It is written to memory, and its size fits.
    written.expect("a picture of this size can be written");
    picture
}
