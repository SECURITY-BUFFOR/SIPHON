//! A file of PowerPoint with one slide.

use siphon_protocol::text::escaped;

use super::office::{
    DRAWING, HEAD, Package, RELATED, Relations, Source, TINY, code_of, content, size_of_logo, units,
};
use super::sheet::{Line, Logo, Piece, Sheet};
use crate::ApiError;

const POWERPOINT: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const KIND: &str = "officedocument.presentationml";
/// The slide, in points.
const WIDTH: f64 = 960.0;
const HEIGHT: f64 = 540.0;
const EDGE: f64 = 54.0;

fn names() -> String {
    format!("xmlns:a=\"{DRAWING}\" xmlns:r=\"{RELATED}\" xmlns:p=\"{POWERPOINT}\"")
}

/// A place on the slide, in points.
struct Place {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn picture(source: &Source, number: u32, x: f64, y: f64, width: u32, height: u32) -> String {
    let content = content("p", source, units(x), units(y), width, height);
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"{number}\" name=\"Picture {number}\"/><p:cNvPicPr/>\
         <p:nvPr/></p:nvPicPr>{content}</p:pic>"
    )
}

/// The picture that tells when somebody opens the file. It brings the names along that it uses.
pub fn teller(id: &str) -> String {
    let picture = picture(&Source::Web(id.into()), 104_857, 0.0, 0.0, TINY, TINY);
    picture.replacen("<p:pic>", &format!("<p:pic {}>", names()), 1)
}

/// How a text looks: its size in points and its colour.
struct Looks<'a> {
    size: u32,
    is_bold: bool,
    colour: &'a str,
}

fn run(text: &str, looks: &Looks<'_>, link: Option<&str>) -> String {
    let link = link.map(|id| format!("<a:hlinkClick r:id=\"{id}\"/>"));
    let (size, colour) = (looks.size * 100, looks.colour);
    let bold = if looks.is_bold { " b=\"1\"" } else { "" };
    format!(
        "<a:r><a:rPr lang=\"en-US\" sz=\"{size}\"{bold}><a:solidFill><a:srgbClr \
         val=\"{colour}\"/></a:solidFill>{}</a:rPr><a:t>{}</a:t></a:r>",
        link.unwrap_or_default(),
        escaped(text)
    )
}

/// A box with paragraphs. `more` says how it looks, and `body` how the text stands in it.
fn text_box(number: u32, place: &Place, more: &str, body: &str, paragraphs: &str) -> String {
    let (x, y) = (units(place.x), units(place.y));
    let (width, height) = (units(place.width), units(place.height));
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{number}\" name=\"Text {number}\"/><p:cNvSpPr \
         txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext \
         cx=\"{width}\" cy=\"{height}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/>\
         </a:prstGeom>{more}</p:spPr><p:txBody><a:bodyPr wrap=\"square\" lIns=\"0\" {body}\
         <a:lstStyle/>{paragraphs}</p:txBody></p:sp>"
    )
}

fn line(line: &Line, link: &str, id: &str) -> String {
    let looks = Looks {
        size: 18,
        is_bold: false,
        colour: "1F2933",
    };
    let of_link = Looks {
        colour: "0563C1",
        ..looks
    };
    let pieces = line.iter().map(|piece| match piece {
        Piece::Text(text) => run(text, &looks, None),
        Piece::Link => run(link, &of_link, Some(id)),
    });
    let end = "<a:endParaRPr lang=\"en-US\" sz=\"1800\"/>";
    format!("<a:p>{}{end}</a:p>", pieces.collect::<String>())
}

pub fn write(sheet: &Sheet<'_>) -> Result<Vec<u8>, ApiError> {
    let mut package = Package::default();
    let mut needs = Relations::default();
    needs.part("slideLayout", "../slideLayouts/slideLayout1.xml");
    let link = needs.link(sheet);
    let teller = needs.web("image", &sheet.picture);
    let mut shapes = picture(&Source::Web(teller), 104_857, 0.0, 0.0, TINY, TINY);
    let colour = sheet.colour.hex();
    let mut top = EDGE;
    let width = WIDTH - 2.0 * EDGE;
    let grows = "tIns=\"0\"><a:normAutofit/></a:bodyPr>";

    match &sheet.logo {
        Some(Logo::Picture(logo)) => {
            let name = package.picture("ppt", "logo", logo.data, logo.is_png);
            let id = needs.part("image", &format!("../media/{name}"));
            let (width, height) = size_of_logo(logo);
            shapes += &picture(&Source::Inside(id), 2, EDGE, top - 14.0, width, height);
            top += 40.0;
        }
        Some(Logo::Name { name, .. }) if !name.is_empty() => {
            let looks = Looks {
                size: 16,
                is_bold: true,
                colour: &colour,
            };
            let place = Place {
                x: EDGE,
                y: top - 14.0,
                width,
                height: 24.0,
            };
            let text = format!("<a:p>{}</a:p>", run(name, &looks, None));
            shapes += &text_box(2, &place, "<a:noFill/>", grows, &text);
            top += 24.0;
        }
        _ => {}
    }
    if !sheet.title.is_empty() {
        let looks = Looks {
            size: 32,
            is_bold: true,
            colour: &colour,
        };
        let place = Place {
            x: EDGE,
            y: top,
            width,
            height: 48.0,
        };
        let text = format!("<a:p>{}</a:p>", run(&sheet.title, &looks, None));
        shapes += &text_box(3, &place, "<a:noFill/>", grows, &text);
        top += 64.0;
    }
    let code = code_of(sheet);
    let side = 150.0;
    let bottom = HEIGHT - EDGE;
    let foot = if sheet.button.is_empty() { 0.0 } else { 56.0 };
    let lines = sheet.lines().iter();
    let text: String = lines.map(|l| line(l, &sheet.link, &link)).collect();
    if !text.is_empty() {
        let beside = if code.is_some() { side + 30.0 } else { 0.0 };
        let place = Place {
            x: EDGE,
            y: top,
            width: width - beside,
            height: bottom - foot - top,
        };
        shapes += &text_box(4, &place, "<a:noFill/>", grows, &text);
    }
    if let Some(code) = code {
        let name = package.picture("ppt", "code", &code, true);
        let id = needs.part("image", &format!("../media/{name}"));
        let (x, side) = (WIDTH - EDGE - side, units(side));
        shapes += &picture(&Source::Inside(id), 5, x, top, side, side);
    }
    if !sheet.button.is_empty() {
        let looks = Looks {
            size: 16,
            is_bold: true,
            colour: sheet.colour.text(),
        };
        let long = super::fonts::BOLD.width(&sheet.button, 16.0);
        let place = Place {
            x: EDGE,
            y: bottom - 40.0,
            width: (long + 48.0).min(width),
            height: 40.0,
        };
        let text = run(&sheet.button, &looks, None);
        let text = format!("<a:p><a:pPr algn=\"ctr\"/>{text}</a:p>");
        let fill = format!("<a:solidFill><a:srgbClr val=\"{colour}\"/></a:solidFill>");
        let shape = text_box(6, &place, &fill, "rIns=\"0\" anchor=\"ctr\"/>", &text);
        // The whole button is the link, and not only its text.
        let named = "<p:cNvPr id=\"6\" name=\"Text 6\"/>";
        let leads =
            format!("<p:cNvPr id=\"6\" name=\"Text 6\"><a:hlinkClick r:id=\"{link}\"/></p:cNvPr>");
        shapes += &shape.replacen(named, &leads, 1);
    }

    let names = names();
    let group = "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/>\
                 </p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" \
                 cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm>\
                 </p:grpSpPr>";
    let same_colours = "<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>";
    let slide = format!(
        "{HEAD}<p:sld {names}><p:cSld><p:spTree>{group}{shapes}</p:spTree></p:cSld>\
         {same_colours}</p:sld>"
    );
    let layout = format!(
        "{HEAD}<p:sldLayout {names} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\">\
         <p:spTree>{group}</p:spTree></p:cSld>{same_colours}</p:sldLayout>"
    );
    let mut of_layout = Relations::default();
    of_layout.part("slideMaster", "../slideMasters/slideMaster1.xml");
    let mut of_master = Relations::default();
    let layout_id = of_master.part("slideLayout", "../slideLayouts/slideLayout1.xml");
    of_master.part("theme", "../theme/theme1.xml");
    let master = format!(
        "{HEAD}<p:sldMaster {names}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr \
         val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{group}</p:spTree>\
         </p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" \
         accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" \
         accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst>\
         <p:sldLayoutId id=\"2147483649\" r:id=\"{layout_id}\"/></p:sldLayoutIdLst>\
         <p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"
    );
    let mut show = Relations::default();
    let master_id = show.part("slideMaster", "slideMasters/slideMaster1.xml");
    let slide_id = show.part("slide", "slides/slide1.xml");
    show.part("theme", "theme/theme1.xml");
    let (cx, cy) = (units(WIDTH), units(HEIGHT));
    let presentation = format!(
        "{HEAD}<p:presentation {names}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" \
         r:id=\"{master_id}\"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id=\"256\" \
         r:id=\"{slide_id}\"/></p:sldIdLst><p:sldSz cx=\"{cx}\" cy=\"{cy}\"/><p:notesSz \
         cx=\"6858000\" cy=\"9144000\"/></p:presentation>"
    );
    for (name, kind, xml) in [
        ("presentation.xml", "presentation.main", presentation),
        ("slides/slide1.xml", "slide", slide),
        ("slideLayouts/slideLayout1.xml", "slideLayout", layout),
        ("slideMasters/slideMaster1.xml", "slideMaster", master),
    ] {
        package.add(&format!("ppt/{name}"), &format!("{KIND}.{kind}"), xml);
    }
    package.add(
        "ppt/theme/theme1.xml",
        "officedocument.theme",
        theme(&colour),
    );
    for (name, needs) in [
        ("_rels/presentation.xml.rels", show),
        ("slides/_rels/slide1.xml.rels", needs),
        ("slideLayouts/_rels/slideLayout1.xml.rels", of_layout),
        ("slideMasters/_rels/slideMaster1.xml.rels", of_master),
    ] {
        package.file(&format!("ppt/{name}"), needs.xml().into_bytes());
    }
    package.finish("ppt/presentation.xml", sheet)
}

/// Colours and fonts. PowerPoint opens nothing in which one of these is missing.
fn theme(colour: &str) -> String {
    let colours = [
        ("dk1", "1F2933"),
        ("lt1", "FFFFFF"),
        ("dk2", "3E4C59"),
        ("lt2", "F5F7FA"),
        ("accent1", colour),
        ("accent2", "2F80ED"),
        ("accent3", "27AE60"),
        ("accent4", "F2994A"),
        ("accent5", "EB5757"),
        ("accent6", "828282"),
        ("hlink", "0563C1"),
        ("folHlink", "954F72"),
    ];
    let colours =
        colours.map(|(name, value)| format!("<a:{name}><a:srgbClr val=\"{value}\"/></a:{name}>"));
    let font = "<a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>";
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let line = |width: u32| format!("<a:ln w=\"{width}\">{fill}<a:prstDash val=\"solid\"/></a:ln>");
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    format!(
        "{HEAD}<a:theme xmlns:a=\"{DRAWING}\" name=\"Office\"><a:themeElements><a:clrScheme \
         name=\"Office\">{}</a:clrScheme><a:fontScheme name=\"Office\"><a:majorFont>{font}\
         </a:majorFont><a:minorFont>{font}</a:minorFont></a:fontScheme><a:fmtScheme \
         name=\"Office\"><a:fillStyleLst>{}</a:fillStyleLst><a:lnStyleLst>{}{}{}</a:lnStyleLst>\
         <a:effectStyleLst>{}</a:effectStyleLst><a:bgFillStyleLst>{}</a:bgFillStyleLst>\
         </a:fmtScheme></a:themeElements></a:theme>",
        colours.concat(),
        fill.repeat(3),
        line(6350),
        line(12_700),
        line(19_050),
        effect.repeat(3),
        fill.repeat(3)
    )
}
