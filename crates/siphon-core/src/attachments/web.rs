//! A web page and a drawing. Browsers open both, and load the picture as soon as they do.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use siphon_protocol::text::escaped;

use super::fonts::{BOLD, REGULAR};
use super::sheet::{Logo, Piece, Sheet};
use crate::code::{self, FRAME, Squares};

fn as_address(content_type: &str, data: &[u8]) -> String {
    format!("data:{content_type};base64,{}", STANDARD.encode(data))
}

pub fn page(sheet: &Sheet<'_>) -> String {
    let link = escaped(&sheet.link);
    let colour = sheet.colour.hex();
    let mut body = String::new();
    if let Some(logo) = &sheet.logo {
        let author = escaped(&sheet.author);
        body += &match logo.for_browsers() {
            Some((kind, data)) => {
                let data = as_address(kind, data);
                format!("<img class=\"logo\" src=\"{data}\" alt=\"{author}\">\n")
            }
            None => format!("<p class=\"name\">{author}</p>\n"),
        };
    }
    if !sheet.title.is_empty() {
        body += &format!("<h1>{}</h1>\n", escaped(&sheet.title));
    }
    if !sheet.lines().is_empty() {
        let lines = sheet.lines().iter().map(|line| {
            let pieces = line.iter().map(|piece| match piece {
                Piece::Text(text) => escaped(text),
                Piece::Link => format!("<a href=\"{link}\">{link}</a>"),
            });
            pieces.collect::<String>()
        });
        let lines: Vec<String> = lines.collect();
        body += &format!("<p class=\"text\">{}</p>\n", lines.join("\n"));
    }
    if !sheet.button.is_empty() {
        let name = escaped(&sheet.button);
        body += &format!("<p><a class=\"button\" href=\"{link}\">{name}</a></p>\n");
    }
    if let Some(code) = &sheet.code {
        let data = as_address("image/png", &code::png(code));
        let more = "alt=\"QR code\" width=\"180\" height=\"180\"";
        body += &format!("<p><img src=\"{data}\" {more}></p>\n");
    }
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" \
         content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\n\
         body {{ margin: 0; background: #f0f2f5; color: #1f2933; font: 16px/1.5 Arial, \
         Helvetica, sans-serif; }}\n\
         main {{ box-sizing: border-box; max-width: 640px; margin: 48px auto; padding: 32px \
         40px; background: #fff; border-top: 4px solid #{colour}; }}\n\
         h1 {{ margin: 0 0 16px; font-size: 26px; line-height: 1.25; }}\n\
         .logo {{ display: block; max-width: 200px; max-height: 56px; margin-bottom: 24px; }}\n\
         .name {{ margin: 0 0 24px; color: #{colour}; font-weight: bold; }}\n\
         .text {{ white-space: pre-wrap; overflow-wrap: anywhere; }}\n\
         .button {{ display: inline-block; padding: 10px 20px; background: #{colour}; \
         color: #{}; font-weight: bold; text-decoration: none; }}\n\
         </style>\n</head>\n<body>\n<main>\n{body}</main>\n{}\n</body>\n</html>\n",
        escaped(&sheet.title),
        sheet.colour.text(),
        teller(&sheet.picture),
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

/// The drawing is so wide, and its text begins so far from its edge.
const WIDTH: f64 = 720.0;
const EDGE: f64 = 48.0;

struct Drawing {
    shapes: String,
    top: f64,
}

impl Drawing {
    /// A text in the next line, which is so high.
    fn text(&mut self, text: &str, size: f64, high: f64, more: &str) {
        let y = self.top + size;
        let text = escaped(text);
        self.shapes.push_str(&format!(
            "<text x=\"{EDGE}\" y=\"{y:.1}\" font-size=\"{size}\" xml:space=\"preserve\" \
             {more}>{text}</text>\n"
        ));
        self.top += high;
    }
}

pub fn drawing(sheet: &Sheet<'_>) -> String {
    let link = escaped(&sheet.link);
    let colour = sheet.colour.hex();
    let coloured = format!("font-weight=\"bold\" fill=\"#{colour}\"");
    let widest = WIDTH - 2.0 * EDGE;
    let mut d = Drawing {
        shapes: String::new(),
        top: EDGE,
    };
    if let Some(logo) = &sheet.logo {
        match logo.for_browsers() {
            Some((kind, data)) => {
                let (width, height) = match logo {
                    Logo::Picture(picture) => picture.within(200.0, 56.0),
                    Logo::Name { .. } => (200.0, 56.0),
                };
                let (data, top) = (as_address(kind, data), d.top);
                let place =
                    format!("x=\"{EDGE}\" y=\"{top}\" width=\"{width:.1}\" height=\"{height:.1}\"");
                d.shapes += &format!(
                    "<image href=\"{data}\" {place} preserveAspectRatio=\"xMinYMid meet\"/>\n"
                );
                d.top += height + 24.0;
            }
            None => d.text(&sheet.author, 16.0, 40.0, &coloured),
        }
    }
    let title = vec![Piece::Text(sheet.title.clone())];
    if !sheet.title.is_empty() {
        for row in BOLD.wrap(&title, "", 26.0, widest) {
            let text: String = row.into_iter().map(|word| word.text).collect();
            d.text(&text, 26.0, 34.0, "font-weight=\"bold\" fill=\"#1f2933\"");
        }
        d.top += 12.0;
    }
    for line in sheet.lines() {
        for row in REGULAR.wrap(line, &sheet.link, 16.0, widest) {
            let words = row.iter().map(|word| match word.is_link {
                true => format!(
                    "<a href=\"{link}\" target=\"_blank\"><tspan fill=\"#0563c1\" \
                     text-decoration=\"underline\">{}</tspan></a>",
                    escaped(&word.text)
                ),
                false => escaped(&word.text),
            });
            let y = d.top + 16.0;
            d.shapes += &format!(
                "<text x=\"{EDGE}\" y=\"{y:.1}\" font-size=\"16\" xml:space=\"preserve\" \
                 fill=\"#1f2933\">{}</text>\n",
                words.collect::<String>()
            );
            d.top += 24.0;
        }
    }
    if !sheet.button.is_empty() {
        d.top += 20.0;
        let long = BOLD.width(&sheet.button, 16.0);
        let (top, width) = (d.top, long.min(widest - 40.0) + 40.0);
        let size = 16.0 * (width - 40.0) / long.max(1.0);
        let (line, middle) = (top + 22.0 + size * 0.35, EDGE + width / 2.0);
        d.shapes += &format!(
            "<a href=\"{link}\" target=\"_blank\"><rect x=\"{EDGE}\" y=\"{top:.1}\" \
             width=\"{width:.1}\" height=\"44\" fill=\"#{colour}\"/><text x=\"{middle:.1}\" \
             y=\"{line:.1}\" font-size=\"{size:.1}\" font-weight=\"bold\" text-anchor=\"middle\" \
             fill=\"#{}\">{}</text></a>\n",
            sheet.colour.text(),
            escaped(&sheet.button)
        );
        d.top += 44.0;
    }
    if let Some(code) = &sheet.code {
        d.top += 24.0;
        let squares = Squares::of(code);
        let each = 180.0 / (squares.count() + 2 * FRAME) as f64;
        let lines = squares.lines().into_iter();
        let lines = lines.map(|(x, y, length)| format!("M{x} {y}h{length}v1h-{length}z"));
        d.shapes += &format!(
            "<path transform=\"translate({EDGE} {:.1}) scale({each:.4})\" fill=\"#000\" \
             shape-rendering=\"crispEdges\" d=\"{}\"/>\n",
            d.top,
            lines.collect::<String>()
        );
        d.top += 180.0;
    }
    let height = d.top + EDGE;
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
         viewBox=\"0 0 {WIDTH} {height:.0}\" width=\"{WIDTH}\" height=\"{height:.0}\" \
         font-family=\"Arial, 'Liberation Sans', Helvetica, sans-serif\">\n<title>{}</title>\n\
         <rect width=\"100%\" height=\"100%\" fill=\"#fff\"/>\n\
         <rect width=\"100%\" height=\"4\" fill=\"#{colour}\"/>\n{}{}\n</svg>\n",
        escaped(&sheet.title),
        d.shapes,
        teller_of_drawing(&sheet.picture)
    )
}
