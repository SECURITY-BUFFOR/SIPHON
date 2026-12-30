//! A PDF. It brings the letters along that it uses, so that every name looks right.

use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat, dictionary};
use subsetter::GlyphRemapper;

use super::fonts::{BOLD, Font, REGULAR, Word};
use super::sheet::{Logo, Sheet, picture};
use crate::ApiError;
use crate::code::{FRAME, Squares};
use crate::pages::Brand;

/// A4, in points.
const WIDTH: f64 = 595.28;
const HEIGHT: f64 = 841.89;
const EDGE: f64 = 56.7;
const TEXT: [f64; 3] = [0.12, 0.16, 0.2];
const LINK: [f64; 3] = [0.02, 0.39, 0.76];

// ---- the logo ----

/// A logo as a PDF has it. It is read once for everybody.
pub struct Dots {
    width: u32,
    height: u32,
    kind: &'static str,
    is_jpeg: bool,
    data: Vec<u8>,
    /// How much of each dot can be seen.
    alpha: Option<Vec<u8>>,
}

impl Dots {
    /// `None` when there is no logo that a PDF can have.
    pub fn of(brand: &Brand) -> Option<Self> {
        let data = &brand.logo.as_ref()?.data;
        let found = picture(data)?;
        if found.is_png {
            return Self::of_png(data);
        }
        let kind = match found.colours {
            1 => "DeviceGray",
            3 => "DeviceRGB",
            // Those for printers are stored in several ways.
            _ => return None,
        };
        Some(Self {
            width: found.width,
            height: found.height,
            kind,
            is_jpeg: true,
            data: data.clone(),
            alpha: None,
        })
    }

    fn of_png(data: &[u8]) -> Option<Self> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().ok()?;
        let mut dots = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut dots).ok()?;
        dots.truncate(info.buffer_size());
        let (kind, colours, has_alpha) = match info.color_type {
            png::ColorType::Grayscale => ("DeviceGray", 1, false),
            png::ColorType::GrayscaleAlpha => ("DeviceGray", 1, true),
            png::ColorType::Rgb => ("DeviceRGB", 3, false),
            png::ColorType::Rgba => ("DeviceRGB", 3, true),
            png::ColorType::Indexed => return None,
        };
        let (data, alpha) = if has_alpha {
            let each = dots.chunks_exact(colours + 1);
            let alpha = each.clone().map(|dot| dot[colours]).collect();
            let data = each.flat_map(|dot| &dot[..colours]).copied().collect();
            (data, Some(alpha))
        } else {
            (dots, None)
        };
        Some(Self {
            width: info.width,
            height: info.height,
            kind,
            is_jpeg: false,
            data,
            alpha,
        })
    }

    fn put(&self, pdf: &mut Document) -> ObjectId {
        let about = |kind: &str| {
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => i64::from(self.width),
                "Height" => i64::from(self.height),
                "ColorSpace" => kind,
                "BitsPerComponent" => 8,
            }
        };
        let mut main = about(self.kind);
        if self.is_jpeg {
            main.set("Filter", "DCTDecode");
        }
        if let Some(alpha) = &self.alpha {
            let id = pdf.add_object(Stream::new(about("DeviceGray"), alpha.clone()));
            main.set("SMask", id);
        }
        pdf.add_object(Stream::new(main, self.data.clone()))
    }

    fn within(&self, width: f64, height: f64) -> (f64, f64) {
        let (own_width, own_height) = (f64::from(self.width), f64::from(self.height));
        let scale = (width / own_width).min(height / own_height).min(1.0);
        (own_width * scale, own_height * scale)
    }
}

// ---- the letters ----

/// The letters of a font that a file uses.
struct Letters {
    font: &'static Font,
    glyphs: GlyphRemapper,
    /// What each of them means.
    meaning: BTreeMap<u16, char>,
}

impl Letters {
    fn of(font: &'static Font) -> Self {
        Self {
            font,
            glyphs: GlyphRemapper::new(),
            meaning: BTreeMap::new(),
        }
    }

    /// A text as the file writes it.
    fn write(&mut self, text: &str) -> String {
        let mut written = String::new();
        for c in text.chars() {
            let own = self.font.face.glyph_index(c).unwrap_or_default().0;
            let id = self.glyphs.remap(own);
            self.meaning.entry(id).or_insert(c);
            written.push_str(&format!("{id:04X}"));
        }
        written
    }

    fn put(&self, pdf: &mut Document) -> Result<ObjectId, ApiError> {
        let face = &self.font.face;
        let part = subsetter::subset(self.font.data, 0, &self.glyphs);
        let part = part.map_err(ApiError::internal)?;
        let length = i64::try_from(part.len()).unwrap_or(i64::MAX);
        let part = pdf.add_object(Stream::new(dictionary! {"Length1" => length}, part));
        let scale = 1000.0 / f64::from(face.units_per_em());
        let unit = |value: i16| Object::Integer((f64::from(value) * scale).round() as i64);
        let edges = face.global_bounding_box();
        let edges = [edges.x_min, edges.y_min, edges.x_max, edges.y_max];
        // Six letters say that this is only a part of the font.
        let name = format!("SPHNAA+{}", self.font.name);
        let about = pdf.add_object(dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => name.as_str(),
            "Flags" => 32,
            "FontBBox" => edges.map(unit).to_vec(),
            "ItalicAngle" => 0,
            "Ascent" => unit(face.ascender()),
            "Descent" => unit(face.descender()),
            "CapHeight" => unit(face.capital_height().unwrap_or(face.ascender())),
            "StemV" => if self.font.name.ends_with("Bold") { 140 } else { 80 },
            "FontFile2" => part,
        });
        let widths = self.glyphs.remapped_gids().map(|own| {
            let width = face.glyph_hor_advance(ttf_parser::GlyphId(own));
            Object::Integer((f64::from(width.unwrap_or_default()) * scale).round() as i64)
        });
        let widths: Vec<Object> = widths.collect();
        let inner = pdf.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "CIDFontType2",
            "BaseFont" => name.as_str(),
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"),
                "Supplement" => 0,
            },
            "FontDescriptor" => about,
            "DW" => 1000,
            "W" => vec![Object::Integer(0), Object::Array(widths)],
            "CIDToGIDMap" => "Identity",
        });
        let meaning = pdf.add_object(Stream::new(Dictionary::new(), self.map().into_bytes()));
        Ok(pdf.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type0",
            "BaseFont" => name.as_str(),
            "Encoding" => "Identity-H",
            "DescendantFonts" => vec![Object::Reference(inner)],
            "ToUnicode" => meaning,
        }))
    }

    /// With this, people can search and copy the text.
    fn map(&self) -> String {
        let mut map = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo \
             << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName \
             /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\n\
             endcodespacerange\n",
        );
        let all: Vec<(&u16, &char)> = self.meaning.iter().collect();
        for some in all.chunks(100) {
            map.push_str(&format!("{} beginbfchar\n", some.len()));
            for (id, letter) in some {
                let mut units = [0; 2];
                let units = letter.encode_utf16(&mut units).iter();
                let units: String = units.map(|unit| format!("{unit:04X}")).collect();
                map.push_str(&format!("<{id:04X}> <{units}>\n"));
            }
            map.push_str("endbfchar\n");
        }
        map + "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
    }
}

// ---- the pages ----

struct Page {
    content: String,
    /// The places that lead to the link.
    links: Vec<[f64; 4]>,
}

struct Pages {
    list: Vec<Page>,
    /// How far down the last page is full.
    top: f64,
    regular: Letters,
    bold: Letters,
}

fn colour([r, g, b]: [f64; 3]) -> String {
    format!("{r:.3} {g:.3} {b:.3} rg\n")
}

impl Pages {
    fn new() -> Self {
        let mut pages = Self {
            list: Vec::new(),
            top: 0.0,
            regular: Letters::of(&REGULAR),
            bold: Letters::of(&BOLD),
        };
        pages.turn();
        pages
    }

    fn turn(&mut self) {
        self.list.push(Page {
            content: String::new(),
            links: Vec::new(),
        });
        self.top = EDGE;
    }

    /// Goes on to the next page when there is not so much room any more.
    fn need(&mut self, height: f64) {
        if self.top + height > HEIGHT - EDGE {
            self.turn();
        }
    }

    fn draw(&mut self, what: &str) {
        if let Some(page) = self.list.last_mut() {
            page.content.push_str(what);
        }
    }

    /// A filled place. `y` is its upper edge, from the top of the page.
    fn fill(&mut self, x: f64, y: f64, width: f64, height: f64, with: [f64; 3]) {
        let colour = colour(with);
        let y = HEIGHT - y - height;
        self.draw(&format!(
            "{colour}{x:.2} {y:.2} {width:.2} {height:.2} re f\n"
        ));
    }

    fn lead(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if let Some(page) = self.list.last_mut() {
            let lower = HEIGHT - y - height;
            page.links.push([x, lower, x + width, lower + height]);
        }
    }

    /// A text whose letters stand on the line `y`, from the top of the page.
    fn text(&mut self, text: &str, x: f64, y: f64, size: f64, is_bold: bool, with: [f64; 3]) {
        let letters = if is_bold {
            &mut self.bold
        } else {
            &mut self.regular
        };
        let written = letters.write(text);
        let font = if is_bold { "B" } else { "R" };
        let y = HEIGHT - y;
        let colour = colour(with);
        let shown =
            format!("BT\n/{font} {size} Tf\n{colour}{x:.2} {y:.2} Td\n<{written}> Tj\nET\n");
        self.draw(&shown);
    }

    /// A row of words, with links where they are.
    fn row(&mut self, row: &[Word], size: f64, high: f64, is_bold: bool, with: [f64; 3]) {
        self.need(high);
        let font: &Font = if is_bold { &BOLD } else { &REGULAR };
        let (mut x, line) = (EDGE, self.top + size);
        for word in row {
            let width = font.width(&word.text, size);
            let with = if word.is_link { LINK } else { with };
            self.text(&word.text, x, line, size, is_bold, with);
            if word.is_link {
                self.fill(x, line + size * 0.12, width, size * 0.06, LINK);
                self.lead(x, self.top, width, high);
            }
            x += width;
        }
        self.top += high;
    }

    fn heading(&mut self, text: &str, size: f64, with: [f64; 3]) {
        let line = vec![super::sheet::Piece::Text(text.into())];
        for row in BOLD.wrap(&line, "", size, WIDTH - 2.0 * EDGE) {
            self.row(&row, size, size * 1.3, true, with);
        }
    }

    fn code(&mut self, address: &str) {
        let squares = Squares::of(address);
        let side = 120.0;
        self.need(side + 16.0);
        self.top += 16.0;
        let each = side / (squares.count() + 2 * FRAME) as f64;
        // The paper is white, so the frame is there already.
        let mut shown = colour([0.0; 3]);
        for (x, y, length) in squares.lines() {
            let left = EDGE + x as f64 * each;
            let upper = HEIGHT - self.top - (y + 1) as f64 * each;
            let width = length as f64 * each;
            shown += &format!("{left:.3} {upper:.3} {width:.3} {each:.3} re\n");
        }
        self.draw(&(shown + "f\n"));
        self.top += side;
    }
}

fn fill(sheet: &Sheet<'_>, logo: Option<&Dots>) -> Pages {
    let mut pages = Pages::new();
    match (&sheet.logo, logo) {
        (Some(_), Some(logo)) => {
            let (width, height) = logo.within(150.0, 42.0);
            let y = HEIGHT - pages.top - height;
            pages.draw(&format!(
                "q {width:.2} 0 0 {height:.2} {EDGE} {y:.2} cm /Logo Do Q\n"
            ));
            pages.top += height + 22.0;
        }
        (Some(Logo::Name { .. } | Logo::Picture(_)), None) => {
            pages.heading(&sheet.author, 13.0, sheet.colour.parts());
            pages.top += 14.0;
        }
        (None, _) => {}
    }
    if !sheet.title.is_empty() {
        pages.heading(&sheet.title, 20.0, TEXT);
        pages.top += 12.0;
    }
    for line in sheet.lines() {
        for row in REGULAR.wrap(line, &sheet.link, 11.0, WIDTH - 2.0 * EDGE) {
            pages.row(&row, 11.0, 16.0, false, TEXT);
        }
    }
    if !sheet.button.is_empty() {
        pages.need(54.0);
        pages.top += 20.0;
        let (size, height, frame) = (12.0, 34.0, 18.0);
        let widest = WIDTH - 2.0 * EDGE - 2.0 * frame;
        let long = BOLD.width(&sheet.button, size);
        // A name that is too long is written smaller.
        let size = if long > widest {
            size * widest / long
        } else {
            size
        };
        let width = long.min(widest) + 2.0 * frame;
        let top = pages.top;
        pages.fill(EDGE, top, width, height, sheet.colour.parts());
        let on = if sheet.colour.is_dark() {
            [1.0; 3]
        } else {
            TEXT
        };
        let line = top + height / 2.0 + size * 0.35;
        pages.text(&sheet.button, EDGE + frame, line, size, true, on);
        pages.lead(EDGE, top, width, height);
        pages.top += height;
    }
    if let Some(code) = &sheet.code {
        pages.code(code);
    }
    pages
}

pub fn write(sheet: &Sheet<'_>, logo: Option<&Dots>) -> Result<Vec<u8>, ApiError> {
    let pages = fill(sheet, logo);
    let mut pdf = Document::with_version("1.7");
    let mut fonts = Dictionary::new();
    for (name, letters) in [("R", &pages.regular), ("B", &pages.bold)] {
        if !letters.meaning.is_empty() {
            fonts.set(name, letters.put(&mut pdf)?);
        }
    }
    let mut needs = dictionary! {"Font" => fonts};
    if let Some(logo) = logo.filter(|_| sheet.logo.is_some()) {
        let id = logo.put(&mut pdf);
        needs.set("XObject", dictionary! {"Logo" => id});
    }
    let needs = pdf.add_object(needs);
    let all = pdf.new_object_id();
    let number = Object::Real;
    let mut kids = Vec::new();
    for page in pages.list {
        let links = page.links.into_iter().map(|place| {
            let link = pdf.add_object(dictionary! {
                "Type" => "Annot",
                "Subtype" => "Link",
                "Rect" => place.map(number).to_vec(),
                "Border" => vec![0.into(), 0.into(), 0.into()],
                "A" => dictionary! {
                    "S" => "URI",
                    "URI" => Object::string_literal(sheet.link.as_str()),
                },
            });
            Object::Reference(link)
        });
        let links: Vec<Object> = links.collect();
        let content = Stream::new(Dictionary::new(), page.content.into_bytes());
        let content = pdf.add_object(content);
        let page = pdf.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => all,
            "MediaBox" => [0.0, 0.0, WIDTH, HEIGHT].map(number).to_vec(),
            "Resources" => needs,
            "Contents" => content,
            "Annots" => links,
        });
        kids.push(Object::Reference(page));
    }
    let count = i64::try_from(kids.len()).unwrap_or(i64::MAX);
    let tree = dictionary! {"Type" => "Pages", "Kids" => kids, "Count" => count};
    pdf.objects.insert(all, tree.into());
    let root = pdf.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => all,
        "ViewerPreferences" => dictionary! {"DisplayDocTitle" => true},
    });
    let time = sheet.now.format("D:%Y%m%d%H%M%SZ").to_string();
    let about = pdf.add_object(dictionary! {
        "Title" => unicode(&sheet.title),
        "Author" => unicode(&sheet.author),
        "CreationDate" => Object::string_literal(time.as_str()),
        "ModDate" => Object::string_literal(time.as_str()),
    });
    pdf.trailer.set("Root", root);
    pdf.trailer.set("Info", about);
    pdf.compress();
    save(&mut pdf)
}

pub fn save(pdf: &mut Document) -> Result<Vec<u8>, ApiError> {
    let mut data = Vec::new();
    pdf.save_to(&mut data).map_err(ApiError::internal)?;
    Ok(data)
}

/// Text with any letters, outside of the pages.
fn unicode(text: &str) -> Object {
    let mut data = vec![0xfe, 0xff];
    data.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(data, StringFormat::Hexadecimal)
}
