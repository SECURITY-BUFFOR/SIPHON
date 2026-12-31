//! A page as filled places, lines, letters and pictures, for PDF files and drawings.

use super::design::model::{Look, Picture};
use super::design::style::{Colour, Edge, Line as Kind};
use super::fonts::font;
use super::layout::{Place, Sheet, What};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dash {
    None,
    Dashes,
    Dots,
}

pub enum Shape<'d> {
    Fill {
        place: Place,
        radius: f64,
        colour: Colour,
    },
    /// The outline of a place with round corners.
    Outline {
        place: Place,
        radius: f64,
        width: f64,
        dash: Dash,
        colour: Colour,
    },
    Line {
        from: (f64, f64),
        to: (f64, f64),
        width: f64,
        dash: Dash,
        colour: Colour,
    },
    /// The letters stand on the line `y`.
    Text {
        x: f64,
        y: f64,
        width: f64,
        text: String,
        look: &'d Look,
    },
    Picture {
        place: Place,
        picture: &'d Picture,
    },
    /// All of this place leads there.
    Link {
        place: Place,
        address: &'d str,
    },
}

pub fn dash(kind: Kind) -> Dash {
    match kind {
        Kind::Dashed => Dash::Dashes,
        Kind::Dotted => Dash::Dots,
        Kind::Solid | Kind::Double => Dash::None,
    }
}

/// The parts of a line across its width, as how far each is from its middle and how wide it is.
fn parts(edge: &Edge) -> Vec<(f64, f64)> {
    if edge.kind == Kind::Double && edge.width >= 1.5 {
        let third = edge.width / 3.0;
        return vec![(-third, third), (third, third)];
    }
    vec![(0.0, edge.width)]
}

pub fn across<'d>(place: &Place, edge: &Edge) -> impl Iterator<Item = Shape<'d>> {
    let (left, right) = (place.x, place.right());
    let middle = place.y + edge.width / 2.0;
    let edge = *edge;
    parts(&edge)
        .into_iter()
        .map(move |(off, width)| Shape::Line {
            from: (left, middle + off),
            to: (right, middle + off),
            width,
            dash: dash(edge.kind),
            colour: edge.colour,
        })
}

/// The lines around a place that has others at each side.
pub fn edges<'d>(place: &Place, edges: &[Edge; 4], joined: bool, shapes: &mut Vec<Shape<'d>>) {
    for (n, edge) in edges.iter().enumerate().filter(|(_, edge)| edge.is_seen()) {
        // Where two cells meet, the line stands in the middle between them.
        let inside = if joined { 0.0 } else { edge.width / 2.0 };
        let more = if joined { edge.width / 2.0 } else { 0.0 };
        let (left, right) = (place.x - more, place.right() + more);
        let (top, bottom) = (place.y - more, place.bottom() + more);
        for (off, width) in parts(edge) {
            let (from, to) = match n {
                0 => {
                    let y = place.y + inside + off;
                    ((left, y), (right, y))
                }
                1 => {
                    let x = place.right() - inside + off;
                    ((x, top), (x, bottom))
                }
                2 => {
                    let y = place.bottom() - inside + off;
                    ((left, y), (right, y))
                }
                _ => {
                    let x = place.x + inside + off;
                    ((x, top), (x, bottom))
                }
            };
            shapes.push(Shape::Line {
                from,
                to,
                width,
                dash: dash(edge.kind),
                colour: edge.colour,
            });
        }
    }
}

/// How far below the letters a line under them stands, and how thick it is, for their size.
const UNDER: (f64, f64) = (0.11, 0.06);

pub fn shapes<'d>(sheet: &Sheet<'d>) -> Vec<Shape<'d>> {
    let mut shapes = Vec::new();
    for item in &sheet.items {
        let place = item.place;
        match &item.what {
            What::Shape {
                frame,
                joined,
                link,
            } => {
                let radius = frame.radius.min(place.width / 2.0).min(place.height / 2.0);
                if let Some(colour) = frame.fill {
                    shapes.push(Shape::Fill {
                        place,
                        radius,
                        colour,
                    });
                }
                let edge = &frame.edges[0];
                if radius > 0.0 && frame.is_even() && edge.is_seen() {
                    let half = edge.width / 2.0;
                    shapes.push(Shape::Outline {
                        place: Place {
                            x: place.x + half,
                            y: place.y + half,
                            width: (place.width - edge.width).max(0.0),
                            height: (place.height - edge.width).max(0.0),
                        },
                        radius: (radius - half).max(0.0),
                        width: edge.width,
                        dash: dash(edge.kind),
                        colour: edge.colour,
                    });
                } else {
                    edges(&place, &frame.edges, *joined, &mut shapes);
                }
                if let Some(address) = *link {
                    shapes.push(Shape::Link { place, address });
                }
            }
            What::Rule(edge) => shapes.extend(across(&place, edge)),
            What::Picture(picture) => {
                let picture = *picture;
                shapes.push(Shape::Picture { place, picture });
                if let Some(address) = &picture.link {
                    shapes.push(Shape::Link { place, address });
                }
            }
            What::Text(lines) => {
                if let (true, Some(mark)) = (lines.begins, &lines.text.mark)
                    && let Some(first) = lines.list.first()
                {
                    let look = &lines.text.look;
                    let letters = font(look.font, look.bold, look.italic);
                    let width = letters.width(&mark.text, look.size);
                    shapes.push(Shape::Text {
                        x: lines.room.0 - width - 0.5 * look.size,
                        y: first.base,
                        width,
                        text: mark.text.clone(),
                        look,
                    });
                }
                for line in &lines.list {
                    for piece in &line.pieces {
                        text(
                            piece.x,
                            piece.width,
                            line,
                            &piece.text,
                            piece.look,
                            &mut shapes,
                        );
                    }
                }
            }
        }
    }
    shapes
}

fn text<'d>(
    x: f64,
    width: f64,
    line: &super::layout::Line<'d>,
    text: &str,
    look: &'d Look,
    shapes: &mut Vec<Shape<'d>>,
) {
    if width <= 0.0 {
        return;
    }
    let letters = font(look.font, look.bold, look.italic);
    let (up, down) = letters.heights();
    if let Some(colour) = look.marked {
        shapes.push(Shape::Fill {
            place: Place {
                x,
                y: line.base - up * look.size,
                width,
                height: (up + down) * look.size,
            },
            radius: 0.0,
            colour,
        });
    }
    shapes.push(Shape::Text {
        x,
        y: line.base,
        width,
        text: text.into(),
        look,
    });
    let mut stroke = |off: f64| {
        let y = line.base + off * look.size;
        shapes.push(Shape::Line {
            from: (x, y),
            to: (x + width, y),
            width: UNDER.1 * look.size,
            dash: Dash::None,
            colour: look.colour,
        });
    };
    if look.underline {
        stroke(UNDER.0);
    }
    if look.strike {
        stroke(-0.28);
    }
    if let Some(address) = &look.link {
        shapes.push(Shape::Link {
            place: Place {
                x,
                y: line.top,
                width,
                height: line.height,
            },
            address,
        });
    }
}
