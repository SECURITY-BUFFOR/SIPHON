//! Shapes with text, as PowerPoint and Excel have them.

use siphon_protocol::text::escaped;

use super::design::Filled;
use super::design::model::{Align, Image, Look};
use super::design::style::{Colour, Edge, LINK, Line};
use super::draw::{Dash, Shape, across, dash, edges};
use super::fonts::{font, name};
use super::layout::{Item, Lines, Place, What};
use super::office::{Package, Relations, Source, content, units};
use crate::code;

/// Puts every picture into a file once.
#[derive(Default)]
pub struct Media {
    known: Vec<(Image, Colour, String)>,
}

impl Media {
    /// The name of a picture in the folder for them. `None` when there is no such picture.
    pub fn name(
        &mut self,
        package: &mut Package,
        folder: &str,
        filled: &Filled<'_>,
        image: &Image,
        colour: Colour,
    ) -> Option<String> {
        let known = self.known.iter();
        let mut known = known.filter(|(i, c, _)| i == image && (*c == colour || *i != Image::Code));
        if let Some((_, _, name)) = known.next() {
            return Some(name.clone());
        }
        let number = self.known.len() + 1;
        let name = match (image, filled.pictures().get(image)) {
            (Image::Code, _) => {
                let data = code::picture(&filled.code, colour.bytes());
                package.picture(folder, &format!("code{number}"), &data, true)
            }
            (_, Some(p)) => package.picture(folder, &format!("image{number}"), &p.data, p.is_png),
            (_, None) => return None,
        };
        self.known.push((image.clone(), colour, name.clone()));
        Some(name)
    }
}

pub struct Shapes<'a, 'f> {
    /// In front of the names, and the folder of the pictures.
    pub p: &'static str,
    pub folder: &'static str,
    pub filled: &'a Filled<'f>,
    pub package: &'a mut Package,
    pub needs: &'a mut Relations,
    pub media: &'a mut Media,
    /// Of the shape before.
    pub number: u32,
}

fn fill(colour: Option<Colour>) -> String {
    colour.map_or("<a:noFill/>".into(), |colour| {
        let colour = colour.hex();
        format!("<a:solidFill><a:srgbClr val=\"{colour}\"/></a:solidFill>")
    })
}

fn line(width: f64, dash: Dash, colour: Colour) -> String {
    let dash = match dash {
        Dash::None => "solid",
        Dash::Dashes => "dash",
        Dash::Dots => "sysDot",
    };
    format!(
        "<a:ln w=\"{}\">{}<a:prstDash val=\"{dash}\"/></a:ln>",
        units(width).max(1),
        fill(Some(colour))
    )
}

fn around(edge: &Edge) -> String {
    match edge.is_seen() {
        true => {
            let one = line(edge.width, dash(edge.kind), edge.colour);
            match edge.kind {
                Line::Double => one.replacen("\">", "\" cmpd=\"dbl\">", 1),
                _ => one,
            }
        }
        false => "<a:ln><a:noFill/></a:ln>".into(),
    }
}

fn place(place: &Place) -> String {
    format!(
        "<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        units(place.x),
        units(place.y),
        units(place.width),
        units(place.height)
    )
}

/// Without it, PowerPoint gives every link the same colour.
const OWN_COLOUR: &str = "<a:extLst><a:ext uri=\"{A12FA001-AC4F-418D-AE19-62706E023703}\">\
                          <ahyp:hlinkClr xmlns:ahyp=\"http://schemas.microsoft.com/office/drawing/\
                          2018/hyperlinkcolor\" val=\"tx\"/></a:ext></a:extLst>";

impl Shapes<'_, '_> {
    /// What an item is made of, with the place of each shape.
    pub fn item(&mut self, item: &Item<'_>) -> Vec<(Place, String)> {
        let place = item.place;
        match &item.what {
            What::Shape {
                frame,
                joined,
                link,
            } => {
                if !frame.is_seen() && link.is_none() {
                    return Vec::new();
                }
                if frame.is_even() {
                    let half = if *joined {
                        0.0
                    } else {
                        frame.edges[0].width / 2.0
                    };
                    let inner = Place {
                        x: place.x + half,
                        y: place.y + half,
                        width: (place.width - 2.0 * half).max(0.1),
                        height: (place.height - 2.0 * half).max(0.1),
                    };
                    let look = fill(frame.fill) + &around(&frame.edges[0]);
                    let shape = self.shape(&inner, frame.radius, &look, *link, None);
                    return vec![(inner, shape)];
                }
                let look = fill(frame.fill) + "<a:ln><a:noFill/></a:ln>";
                let mut all = vec![(place, self.shape(&place, 0.0, &look, *link, None))];
                let mut lines = Vec::new();
                edges(&place, &frame.edges, *joined, &mut lines);
                all.extend(lines.iter().filter_map(|shape| self.line(shape)));
                all
            }
            What::Rule(edge) => {
                let lines: Vec<Shape<'_>> = across(&place, edge).collect();
                lines.iter().filter_map(|shape| self.line(shape)).collect()
            }
            What::Picture(p) => {
                let (package, media) = (&mut *self.package, &mut *self.media);
                let name = media.name(package, self.folder, self.filled, &p.image, p.colour);
                let Some(name) = name else { return Vec::new() };
                let id = self.needs.part("image", &format!("../media/{name}"));
                let alt = if p.image == Image::Code && p.alt.is_empty() {
                    "QR code"
                } else {
                    &p.alt
                };
                let shape = self.picture(&place, &id, alt, p.link.as_deref());
                vec![(place, shape)]
            }
            What::Text(lines) => {
                let mut all = Vec::new();
                all.extend(self.mark(lines));
                all.push((place, self.text(&place, lines)));
                all
            }
        }
    }

    fn next(&mut self) -> u32 {
        self.number += 1;
        self.number
    }

    /// The number and the name of a shape, and where it leads.
    fn about(&mut self, kind: &str, alt: &str, link: Option<&str>) -> String {
        let number = self.next();
        let link = link.map(|address| {
            let id = self.needs.link(address);
            format!("<a:hlinkClick r:id=\"{id}\"/>")
        });
        let alt = match alt {
            "" => String::new(),
            alt => format!(" descr=\"{}\"", escaped(alt)),
        };
        format!(
            "<{0}:cNvPr id=\"{number}\" name=\"{kind} {number}\"{alt}>{1}</{0}:cNvPr>",
            self.p,
            link.unwrap_or_default()
        )
    }

    /// PowerPoint wants to know more about each shape, and Excel about its macro.
    fn extra(&self, macros: &'static str) -> (&'static str, &'static str) {
        if self.p == "p" {
            ("", "<p:nvPr/>")
        } else {
            (macros, "")
        }
    }

    /// `look`: how it is filled and what is around it. `text`: what stands in it.
    fn shape(
        &mut self,
        at: &Place,
        radius: f64,
        look: &str,
        link: Option<&str>,
        text: Option<&str>,
    ) -> String {
        let about = self.about(if text.is_some() { "Text" } else { "Shape" }, "", link);
        let (macros, more) = self.extra(" macro=\"\" textlink=\"\"");
        let kind = if radius > 0.0 {
            let part = radius / at.width.min(at.height).max(0.1);
            let part = (part * 100_000.0).clamp(0.0, 50_000.0).round();
            format!(
                "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {part}\"/>\
                 </a:avLst></a:prstGeom>"
            )
        } else {
            "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".into()
        };
        let is_text = if text.is_some() { " txBox=\"1\"" } else { "" };
        let text =
            text.unwrap_or("<a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\"/></a:p>");
        let (p, at) = (self.p, place(at));
        format!(
            "<{p}:sp{macros}><{p}:nvSpPr>{about}<{p}:cNvSpPr{is_text}/>{more}</{p}:nvSpPr>\
             <{p}:spPr>{at}{kind}{look}</{p}:spPr><{p}:txBody>{text}</{p}:txBody></{p}:sp>"
        )
    }

    fn line(&mut self, shape: &Shape<'_>) -> Option<(Place, String)> {
        let Shape::Line {
            from,
            to,
            width,
            dash,
            colour,
        } = shape
        else {
            return None;
        };
        let at = Place {
            x: from.0,
            y: from.1,
            width: to.0 - from.0,
            height: to.1 - from.1,
        };
        let about = self.about("Line", "", None);
        let (macros, more) = self.extra(" macro=\"\"");
        let (p, look) = (self.p, line(*width, *dash, *colour));
        let placed = place(&at);
        let shape = format!(
            "<{p}:cxnSp{macros}><{p}:nvCxnSpPr>{about}<{p}:cNvCxnSpPr/>{more}</{p}:nvCxnSpPr>\
             <{p}:spPr>{placed}<a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom>{look}</{p}:spPr>\
             </{p}:cxnSp>"
        );
        Some((at, shape))
    }

    fn picture(&mut self, at: &Place, id: &str, alt: &str, link: Option<&str>) -> String {
        let about = self.about("Picture", alt, link);
        let (_, more) = self.extra("");
        let (x, y) = (units(at.x), units(at.y));
        let (width, height) = (units(at.width).max(1), units(at.height).max(1));
        let content = content(self.p, &Source::Inside(id.into()), x, y, width, height);
        let p = self.p;
        format!(
            "<{p}:pic><{p}:nvPicPr>{about}<{p}:cNvPicPr/>{more}</{p}:nvPicPr>{content}</{p}:pic>"
        )
    }

    // ---- text ----

    fn run(&mut self, text: &str, look: &Look, link: Option<&str>) -> String {
        let mut more = String::new();
        for (is, attribute) in [
            (look.bold, " b=\"1\""),
            (look.italic, " i=\"1\""),
            (look.underline, " u=\"sng\""),
            (look.strike, " strike=\"sngStrike\""),
        ] {
            more += if is { attribute } else { "" };
        }
        let marked = look.marked.map(|colour| {
            let colour = colour.hex();
            format!("<a:highlight><a:srgbClr val=\"{colour}\"/></a:highlight>")
        });
        let link = link.map(|address| {
            let id = self.needs.link(address);
            let own = if look.colour == LINK { "" } else { OWN_COLOUR };
            format!("<a:hlinkClick r:id=\"{id}\">{own}</a:hlinkClick>")
        });
        let (size, font) = ((look.size * 100.0).round(), name(look.font));
        let (fill, marked) = (fill(Some(look.colour)), marked.unwrap_or_default());
        let (link, text) = (link.unwrap_or_default(), escaped(text));
        format!(
            "<a:r><a:rPr lang=\"en-US\" sz=\"{size}\"{more}>{fill}{marked}\
             <a:latin typeface=\"{font}\"/><a:cs typeface=\"{font}\"/>{link}</a:rPr>\
             <a:t>{text}</a:t></a:r>"
        )
    }

    /// Lines end where they were laid out to end, whatever font there is.
    fn text(&mut self, at: &Place, lines: &Lines<'_>) -> String {
        // Excel knows no links in a text, so all of it leads there.
        let of_words = |lines: &Lines<'_>| {
            let pieces = lines.list.iter().flat_map(|line| &line.pieces);
            pieces.into_iter().find_map(|piece| piece.look.link.clone())
        };
        let is_excel = self.p != "p";
        let whole = lines.link.map(str::to_string);
        let whole = whole.or_else(|| of_words(lines).filter(|_| is_excel));
        let align = match lines.text.align {
            Align::Left | Align::Both => "l",
            Align::Centre => "ctr",
            Align::Right => "r",
        };
        let high = lines.list.first().map_or(12.0, |line| line.height);
        let mut runs = String::new();
        let count = lines.list.len();
        for (n, line) in lines.list.iter().enumerate() {
            let last = line.pieces.iter().rposition(|p| !p.text.trim().is_empty());
            for (n, piece) in line.pieces.iter().enumerate() {
                let text = match last {
                    Some(last) if n < last => piece.text.as_str(),
                    Some(last) if n == last => piece.text.trim_end(),
                    _ => continue,
                };
                let link = piece.look.link.as_deref().filter(|_| !is_excel);
                runs += &self.run(text, piece.look, link);
            }
            if n + 1 < count {
                let size = (lines.text.look.size * 100.0).round();
                runs += &format!("<a:br><a:rPr lang=\"en-US\" sz=\"{size}\"/></a:br>");
            }
        }
        let size = (lines.text.look.size * 100.0).round();
        let body = format!(
            "<a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"t\">\
             <a:noAutofit/></a:bodyPr><a:lstStyle/><a:p><a:pPr algn=\"{align}\"><a:lnSpc>\
             <a:spcPts val=\"{}\"/></a:lnSpc><a:spcBef><a:spcPts val=\"0\"/></a:spcBef>\
             <a:buNone/></a:pPr>{runs}<a:endParaRPr lang=\"en-US\" sz=\"{size}\"/></a:p>",
            (high * 100.0).round()
        );
        let look = "<a:noFill/><a:ln><a:noFill/></a:ln>";
        self.shape(at, 0.0, look, whole.as_deref(), Some(&body))
    }

    /// The point or the number in front of a text.
    fn mark(&mut self, lines: &Lines<'_>) -> Option<(Place, String)> {
        let mark = lines.text.mark.as_ref().filter(|_| lines.begins)?;
        let (first, look) = (lines.list.first()?, &lines.text.look);
        let width = font(look.font, look.bold, look.italic).width(&mark.text, look.size);
        let at = Place {
            x: lines.room.0 - width - 0.5 * look.size,
            y: first.top,
            width,
            height: first.height,
        };
        let run = self.run(&mark.text, look, None);
        let body = format!(
            "<a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"t\">\
             <a:noAutofit/></a:bodyPr><a:lstStyle/><a:p><a:pPr><a:lnSpc><a:spcPts \
             val=\"{}\"/></a:lnSpc><a:buNone/></a:pPr>{run}</a:p>",
            (first.height * 100.0).round()
        );
        let look = "<a:noFill/><a:ln><a:noFill/></a:ln>";
        Some((at, self.shape(&at, 0.0, look, lines.link, Some(&body))))
    }
}
