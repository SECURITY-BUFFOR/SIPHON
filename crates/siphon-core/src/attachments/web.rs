//! A web page and a drawing. Browsers open both, and load the picture as soon as they do.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use siphon_protocol::text::escaped;

use super::design::model::{Image, Look, Picture};
use super::design::tree::Node;
use super::design::view::{Use, View, base};
use super::design::{Filled, size};
use super::draw::{Dash, Shape, shapes};
use super::fonts::for_browsers;
use super::layout::{Place, Sheet, lay};
use crate::code::{FRAME, Squares};

pub fn page(filled: &Filled<'_>) -> String {
    let view = View {
        paper: filled.paper,
        pictures: filled.pictures(),
        colour: filled.filling.colour,
        company: filled.filling.company,
        using: Use::Page(filled.filling, &filled.code),
    };
    let look = base(filled.paper);
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" \
         content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\n{look}\
         body {{ margin: 0; padding: 24px 8px; background: #f0f2f5; }}\n\
         section {{ max-width: 100%; margin: 0 auto 24px; box-shadow: 0 1px 6px \
         rgba(0, 0, 0, 0.15); }}\n\
         @media print {{ body {{ padding: 0; background: none; }} \
         section {{ margin: 0; box-shadow: none; }} }}\n\
         </style>\n</head>\n<body>\n{}{}\n</body>\n</html>\n",
        escaped(&filled.title),
        view.write(filled.tree),
        teller(&filled.teller),
    )
}

/// Word and the others set letters beside each other as they are.
const AS_IN_OFFICE: &str = "font-kerning: none; font-variant-ligatures: none;";

/// The pages for their editor. A line shows where the next sheet of paper begins, unless they are
/// `endless`.
pub fn editor(view: &View<'_>, tree: &Node, endless: bool) -> String {
    let (width, height) = size(view.paper);
    let ends = match endless {
        true => String::new(),
        false => format!(
            "section {{ background-image: repeating-linear-gradient(to bottom, transparent 0 \
             {:.2}pt, #b9a5e6 {0:.2}pt {height:.2}pt); }}\n",
            height - 0.75
        ),
    };
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<style>\n{}\
         body {{ box-sizing: border-box; width: fit-content; min-width: 100%; margin: 0; \
         padding: 24px; background: #e4e7eb; }}\n\
         section {{ width: {width:.2}pt; margin: 0 auto 24px; {AS_IN_OFFICE} \
         box-shadow: 0 1px 6px rgba(0, 0, 0, 0.2); }}\n{ends}\
         </style>\n</head>\n<body>\n{}</body>\n</html>\n",
        base(view.paper),
        view.write(tree)
    )
}

/// The picture that tells when somebody opens a page.
pub fn teller(address: &str) -> String {
    let address = escaped(address);
    format!("<img src=\"{address}\" alt=\"\" width=\"1\" height=\"1\">")
}

/// The same in a drawing. It brings the name along that it uses.
pub fn teller_of_drawing(address: &str) -> String {
    let address = escaped(address);
    format!(
        "<image xmlns=\"http://www.w3.org/2000/svg\" href=\"{address}\" x=\"0\" y=\"0\" \
         width=\"1\" height=\"1\"/>"
    )
}

// ---- drawings ----

fn stroke(width: f64, dash: Dash, colour: &str) -> String {
    let dashes = match dash {
        Dash::None => String::new(),
        Dash::Dashes => format!(" stroke-dasharray=\"{0:.2} {0:.2}\"", width * 3.0),
        Dash::Dots => format!(
            " stroke-dasharray=\"0 {:.2}\" stroke-linecap=\"round\"",
            width * 2.0
        ),
    };
    format!("stroke=\"#{colour}\" stroke-width=\"{width:.2}\"{dashes}")
}

fn at(place: &Place) -> String {
    format!(
        "x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\"",
        place.x, place.y, place.width, place.height
    )
}

fn letters(look: &Look) -> String {
    let mut more = String::new();
    if look.bold {
        more += " font-weight=\"bold\"";
    }
    if look.italic {
        more += " font-style=\"italic\"";
    }
    let font = for_browsers(look.font);
    format!(
        "font-family=\"{font}\" font-size=\"{:.2}\" fill=\"#{}\"{more}",
        look.size,
        look.colour.hex()
    )
}

fn picture(filled: &Filled<'_>, place: &Place, picture: &Picture) -> String {
    if picture.image == Image::Code {
        let squares = Squares::of(&filled.code);
        let each = place.width / (squares.count() + 2 * FRAME) as f64;
        let lines = squares.lines().into_iter();
        let lines = lines.map(|(x, y, length)| {
            let (x, y) = (x + FRAME, y + FRAME);
            format!("M{x} {y}h{length}v1h-{length}z")
        });
        return format!(
            "<rect {} fill=\"#fff\"/><path transform=\"translate({:.2} {:.2}) \
             scale({each:.4})\" fill=\"#{}\" shape-rendering=\"crispEdges\" d=\"{}\"/>\n",
            at(place),
            place.x,
            place.y,
            picture.colour.hex(),
            lines.collect::<String>()
        );
    }
    let Some(stored) = filled.pictures().get(&picture.image) else {
        return String::new();
    };
    let kind = if stored.is_png { "png" } else { "jpeg" };
    let data = STANDARD.encode(&stored.data);
    format!(
        "<image {} preserveAspectRatio=\"none\" href=\"data:image/{kind};base64,{data}\"/>\n",
        at(place)
    )
}

fn drawn(filled: &Filled<'_>, shape: &Shape<'_>) -> String {
    match shape {
        Shape::Fill {
            place,
            radius,
            colour,
        } => format!(
            "<rect {} rx=\"{radius:.2}\" fill=\"#{}\"/>\n",
            at(place),
            colour.hex()
        ),
        Shape::Outline {
            place,
            radius,
            width,
            dash,
            colour,
        } => format!(
            "<rect {} rx=\"{radius:.2}\" fill=\"none\" {}/>\n",
            at(place),
            stroke(*width, *dash, &colour.hex())
        ),
        Shape::Line {
            from,
            to,
            width,
            dash,
            colour,
        } => format!(
            "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" {}/>\n",
            from.0,
            from.1,
            to.0,
            to.1,
            stroke(*width, *dash, &colour.hex())
        ),
        // Whatever font there is, the text is as wide as it was laid out.
        Shape::Text {
            x,
            y,
            width,
            text,
            look,
        } => format!(
            "<text x=\"{x:.2}\" y=\"{y:.2}\" textLength=\"{width:.2}\" \
             lengthAdjust=\"spacingAndGlyphs\" xml:space=\"preserve\" {}>{}</text>\n",
            letters(look),
            escaped(text)
        ),
        Shape::Picture { place, picture: p } => picture(filled, place, p),
        Shape::Link { place, address } => format!(
            "<a href=\"{}\" target=\"_blank\"><rect {} fill=\"transparent\"/></a>\n",
            escaped(address),
            at(place)
        ),
    }
}

/// One page of a drawing, so far down.
fn sheet(filled: &Filled<'_>, sheet: &Sheet<'_>, down: f64) -> String {
    let (width, height) = (size(filled.paper).0, sheet.height);
    let shapes = shapes(sheet).into_iter();
    let shapes: String = shapes.map(|shape| drawn(filled, &shape)).collect();
    // What stands beyond the edge is cut off there.
    format!(
        "<svg x=\"0\" y=\"{down:.2}\" width=\"{width:.2}\" height=\"{height:.2}\">\n\
         <rect width=\"100%\" height=\"100%\" fill=\"#{}\"/>\n{shapes}</svg>\n",
        filled.background().hex()
    )
}

/// The space between two pages, in points.
const APART: f64 = 12.0;

pub fn drawing(filled: &Filled<'_>) -> String {
    let (mut pages, mut down) = (String::new(), 0.0);
    for page in &lay(&filled.pages, filled.paper, false) {
        pages += &sheet(filled, page, down);
        down += page.height + APART;
    }
    let (width, height) = (size(filled.paper).0, down - APART);
    let pixels = |points: f64| (points / super::design::style::PX).round();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
         viewBox=\"0 0 {width:.2} {height:.2}\" width=\"{}\" height=\"{}\">\n<title>{}</title>\n\
         <rect width=\"100%\" height=\"100%\" fill=\"#e4e7eb\"/>\n{pages}{}\n</svg>\n",
        pixels(width),
        pixels(height),
        escaped(&filled.title),
        teller_of_drawing(&filled.teller)
    )
}

/// The pages of any design as people will see them, for the editor. Nothing in it tells anybody
/// that it was opened. `endless`: each page is as long as what stands on it.
pub fn preview(filled: &Filled<'_>, endless: bool) -> String {
    let width = size(filled.paper).0;
    let pages = lay(&filled.pages, filled.paper, endless);
    let pages = pages.iter().map(|page| {
        let height = page.height;
        format!(
            "<svg class=\"page\" xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width:.2} \
             {height:.2}\" style=\"width: {width:.2}pt\">\n{}</svg>\n",
            sheet(filled, page, 0.0)
        )
    });
    let pages: String = pages.collect();
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\n\
         body {{ margin: 0; padding: 24px 8px; background: #e4e7eb; }}\n\
         .page {{ {AS_IN_OFFICE} display: block; max-width: 100%; height: auto; margin: 0 auto 24px; \
         box-shadow: 0 1px 6px rgba(0, 0, 0, 0.2); }}\n\
         </style>\n</head>\n<body>\n{pages}</body>\n</html>\n",
        escaped(&filled.title)
    )
}
