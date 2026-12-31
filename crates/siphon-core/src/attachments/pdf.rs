//! A PDF. It brings the letters along that it uses, so that every name looks right.

use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat, dictionary};
use subsetter::GlyphRemapper;

use super::design::Filled;
use super::design::model::{Image, Look};
use super::design::style::{Colour, WHITE};
use super::draw::{Dash, Shape, shapes};
use super::fonts::{Font, font};
use super::layout::{Place, lay};
use super::picture;
use crate::ApiError;
use crate::code::{FRAME, Squares};

// ---- pictures ----

/// A picture as a PDF has it. It is read once for everybody.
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
    /// `None` when a PDF cannot have this picture.
    pub fn of(data: &[u8]) -> Option<Self> {
        let found = picture::read(data)?;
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
            data: data.to_vec(),
            alpha: None,
        })
    }

    fn of_png(data: &[u8]) -> Option<Self> {
        let mut reader = png_reader(data)?;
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
        let size = (info.width, info.height);
        let mut alpha = None;
        if has_alpha {
            let seen: Vec<u8> = dots.chunks_exact(colours + 1).map(|d| d[colours]).collect();
            // Most pictures only could have parts that nobody sees.
            if seen.iter().any(|seen| *seen != u8::MAX) {
                alpha = Some(packed(size, 1, &seen)?);
            }
            // The rest moves together where it is: a second copy could be large.
            let count = seen.len();
            for n in 0..count {
                let from = n * (colours + 1);
                dots.copy_within(from..from + colours, n * colours);
            }
            dots.truncate(count * colours);
        }
        Some(Self {
            width: info.width,
            height: info.height,
            kind,
            is_jpeg: false,
            data: packed(size, colours, &dots)?,
            alpha,
        })
    }

    fn put(&self, pdf: &mut Document) -> ObjectId {
        let about = |kind: &str, is_jpeg: bool| {
            let mut about = dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => i64::from(self.width),
                "Height" => i64::from(self.height),
                "ColorSpace" => kind,
                "BitsPerComponent" => 8,
            };
            if is_jpeg {
                about.set("Filter", "DCTDecode");
                return about;
            }
            about.set("Filter", "FlateDecode");
            let way = dictionary! {
                // As in a PNG: each line says how it follows from the one before.
                "Predictor" => 15,
                "Colors" => if kind == "DeviceRGB" { 3 } else { 1 },
                "BitsPerComponent" => 8,
                "Columns" => i64::from(self.width),
            };
            about.set("DecodeParms", way);
            about
        };
        let mut main = about(self.kind, self.is_jpeg);
        if let Some(alpha) = &self.alpha {
            let alpha = Stream::new(about("DeviceGray", false), alpha.clone());
            main.set("SMask", pdf.add_object(alpha));
        }
        pdf.add_object(Stream::new(main, self.data.clone()))
    }
}

/// Reads the dots of a PNG, eight bits for each colour.
fn png_reader(data: &[u8]) -> Option<png::Reader<std::io::Cursor<&[u8]>>> {
    if picture::read(data)?.is_too_large() {
        return None;
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.read_info().ok()
}

/// Whether a PDF can have this picture. It takes no more memory than one line of it.
pub fn can_show(data: &[u8]) -> bool {
    let Some(found) = picture::read(data) else {
        return false;
    };
    if !found.is_png {
        return [1, 3].contains(&found.colours);
    }
    let Some(mut reader) = png_reader(data) else {
        return false;
    };
    loop {
        match reader.next_row() {
            Ok(Some(_)) => {}
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

/// Dots as a PDF has them, packed. A PNG has them in the same way.
fn packed((width, height): (u32, u32), colours: usize, dots: &[u8]) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(match colours {
        3 => png::ColorType::Rgb,
        _ => png::ColorType::Grayscale,
    });
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(dots).ok()?;
    writer.finish().ok()?;
    let mut done = Vec::with_capacity(file.len());
    // Behind the first eight bytes, each part has its size, its kind, its data and a sum.
    let mut rest = file.get(8..)?;
    while let Some((size, more)) = rest.split_first_chunk::<4>() {
        let size = usize::try_from(u32::from_be_bytes(*size)).ok()?;
        if more.starts_with(b"IDAT") {
            done.extend_from_slice(more.get(4..4 + size)?);
        }
        rest = more.get(size + 8..)?;
    }
    Some(done)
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
        let is_slanted = self.font.name.ends_with("Italic");
        // Six letters say that this is only a part of the font.
        let name = format!("SPHNAA+{}", self.font.name);
        let about = pdf.add_object(dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => name.as_str(),
            "Flags" => 32 + if is_slanted { 64 } else { 0 },
            "FontBBox" => edges.map(unit).to_vec(),
            "ItalicAngle" => if is_slanted { -12 } else { 0 },
            "Ascent" => unit(face.ascender()),
            "Descent" => unit(face.descender()),
            "CapHeight" => unit(face.capital_height().unwrap_or(face.ascender())),
            "StemV" => if self.font.name.contains("Bold") { 140 } else { 80 },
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

/// What stands on a page, and the places on it that lead somewhere.
struct Page {
    content: String,
    links: Vec<([f64; 4], String)>,
}

/// All pages, from the top to the bottom. A PDF counts from the bottom.
struct Pages<'a> {
    list: Vec<Page>,
    height: f64,
    letters: BTreeMap<usize, Letters>,
    dots: &'a BTreeMap<Image, Dots>,
    /// The pictures on the pages.
    used: Vec<&'a Image>,
    code: Squares,
}

fn colour(colour: Colour, what: &str) -> String {
    let [r, g, b] = colour.parts();
    format!("{r:.3} {g:.3} {b:.3} {what}\n")
}

fn dashes(dash: Dash, width: f64) -> String {
    match dash {
        Dash::None => "[] 0 d 0 J".into(),
        Dash::Dashes => format!("[{0:.2} {0:.2}] 0 d 0 J", width * 3.0),
        Dash::Dots => format!("[0 {:.2}] 0 d 1 J", width * 2.0),
    }
}

impl<'a> Pages<'a> {
    fn draw(&mut self, what: &str) {
        if let Some(page) = self.list.last_mut() {
            page.content.push_str(what);
        }
    }

    /// The outline of a place, with round corners if it has any.
    fn outline(&self, place: &Place, radius: f64) -> String {
        let (x, width, height) = (place.x, place.width, place.height);
        let y = self.height - place.bottom();
        if radius <= 0.0 {
            return format!("{x:.2} {y:.2} {width:.2} {height:.2} re\n");
        }
        // This is how a quarter of a circle is written as a curve.
        let k = radius * (1.0 - 0.552_285);
        let (r, right, top) = (radius, x + width, y + height);
        let point = |x: f64, y: f64| format!("{x:.2} {y:.2} ");
        let curve = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
            point(a.0, a.1) + &point(b.0, b.1) + &point(c.0, c.1) + "c\n"
        };
        [
            point(x + r, y) + "m\n",
            point(right - r, y) + "l\n",
            curve((right - k, y), (right, y + k), (right, y + r)),
            point(right, top - r) + "l\n",
            curve((right, top - k), (right - k, top), (right - r, top)),
            point(x + r, top) + "l\n",
            curve((x + k, top), (x, top - k), (x, top - r)),
            point(x, y + r) + "l\n",
            curve((x, y + k), (x + k, y), (x + r, y)),
            "h\n".into(),
        ]
        .concat()
    }

    fn text(&mut self, text: &str, x: f64, y: f64, look: &Look) {
        let main = font(look.font, look.bold, look.italic);
        let mut x = x;
        let mut shown = String::from("BT\n") + &colour(look.colour, "rg");
        let mut rest = text;
        // Letters that this font does not have come from another one.
        while let Some(first) = rest.chars().next() {
            let own = main.has(first);
            let end = rest.find(|c| main.has(c) != own).unwrap_or(rest.len());
            let (part, more) = rest.split_at(end);
            let font = if own { main } else { main.other() };
            let letters = self.letters.entry(font.number);
            let written = letters.or_insert_with(|| Letters::of(font)).write(part);
            shown.push_str(&format!(
                "/F{} {:.2} Tf\n1 0 0 1 {x:.2} {:.2} Tm\n<{written}> Tj\n",
                font.number,
                look.size,
                self.height - y
            ));
            x += main.width(part, look.size);
            rest = more;
        }
        self.draw(&(shown + "ET\n"));
    }

    fn picture(&mut self, place: &Place, picture: &super::design::model::Picture) {
        if picture.image == Image::Code {
            let each = place.width / (self.code.count() + 2 * FRAME) as f64;
            let mut shown = colour(WHITE, "rg") + &self.outline(place, 0.0) + "f\n";
            shown += &colour(picture.colour, "rg");
            for (x, y, length) in self.code.lines() {
                let left = place.x + (x + FRAME) as f64 * each;
                let lower = self.height - place.y - (y + FRAME + 1) as f64 * each;
                let width = length as f64 * each;
                shown += &format!("{left:.3} {lower:.3} {width:.3} {each:.3} re\n");
            }
            return self.draw(&(shown + "f\n"));
        }
        let Some((image, _)) = self.dots.get_key_value(&picture.image) else {
            return;
        };
        let number = self.used.iter().position(|used| *used == image);
        let number = number.unwrap_or_else(|| {
            self.used.push(image);
            self.used.len() - 1
        });
        let (x, y) = (place.x, self.height - place.bottom());
        self.draw(&format!(
            "q {:.2} 0 0 {:.2} {x:.2} {y:.2} cm /P{number} Do Q\n",
            place.width, place.height
        ));
    }

    fn shape(&mut self, shape: &Shape<'_>) {
        match shape {
            Shape::Fill {
                place,
                radius,
                colour: with,
            } => {
                let shown = colour(*with, "rg") + &self.outline(place, *radius) + "f\n";
                self.draw(&shown);
            }
            Shape::Outline {
                place,
                radius,
                width,
                dash,
                colour: with,
            } => {
                let about = format!("{width:.2} w {}\n", dashes(*dash, *width));
                let outline = self.outline(place, *radius);
                self.draw(&(colour(*with, "RG") + &about + &outline + "S\n"));
            }
            Shape::Line {
                from,
                to,
                width,
                dash,
                colour: with,
            } => {
                let (y1, y2) = (self.height - from.1, self.height - to.1);
                self.draw(&format!(
                    "{}{width:.2} w {}\n{:.2} {y1:.2} m {:.2} {y2:.2} l S\n",
                    colour(*with, "RG"),
                    dashes(*dash, *width),
                    from.0,
                    to.0
                ));
            }
            Shape::Text {
                x, y, text, look, ..
            } => self.text(text, *x, *y, look),
            Shape::Picture { place, picture } => self.picture(place, picture),
            Shape::Link { place, address } => {
                let (lower, upper) = (self.height - place.bottom(), self.height - place.y);
                let place = [place.x, lower, place.right(), upper];
                if let Some(page) = self.list.last_mut() {
                    page.links.push((place, address.to_string()));
                }
            }
        }
    }
}

/// `dots` are the pictures of the design.
pub fn write(filled: &Filled<'_>, dots: &BTreeMap<Image, Dots>) -> Result<Vec<u8>, ApiError> {
    let (width, height) = super::design::size(filled.paper);
    let mut pages = Pages {
        list: Vec::new(),
        height,
        letters: BTreeMap::new(),
        dots,
        used: Vec::new(),
        code: Squares::of(&filled.code),
    };
    let paper = filled.background();
    for sheet in lay(&filled.pages, filled.paper, false) {
        pages.list.push(Page {
            content: String::new(),
            links: Vec::new(),
        });
        if paper != WHITE {
            pages.shape(&Shape::Fill {
                place: Place {
                    x: 0.0,
                    y: 0.0,
                    width,
                    height,
                },
                radius: 0.0,
                colour: paper,
            });
        }
        for shape in shapes(&sheet) {
            pages.shape(&shape);
        }
    }

    let mut pdf = Document::with_version("1.7");
    let mut fonts = Dictionary::new();
    for (number, letters) in &pages.letters {
        fonts.set(format!("F{number}"), letters.put(&mut pdf)?);
    }
    let mut pictures = Dictionary::new();
    for (number, image) in pages.used.iter().enumerate() {
        if let Some(dots) = dots.get(*image) {
            pictures.set(format!("P{number}"), dots.put(&mut pdf));
        }
    }
    let needs = pdf.add_object(dictionary! {"Font" => fonts, "XObject" => pictures});
    let all = pdf.new_object_id();
    let number = Object::Real;
    let mut kids = Vec::new();
    for page in pages.list {
        let links = page.links.into_iter().map(|(place, address)| {
            let link = pdf.add_object(dictionary! {
                "Type" => "Annot",
                "Subtype" => "Link",
                "Rect" => place.map(number).to_vec(),
                "Border" => vec![0.into(), 0.into(), 0.into()],
                "A" => dictionary! {
                    "S" => "URI",
                    "URI" => Object::string_literal(address),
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
            "MediaBox" => [0.0, 0.0, width, height].map(number).to_vec(),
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
    let time = filled.now.format("D:%Y%m%d%H%M%SZ").to_string();
    let about = pdf.add_object(dictionary! {
        "Title" => unicode(&filled.title),
        "Author" => unicode(&filled.author),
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
