//! A file of PowerPoint. Each page of a design is a slide.

use super::design::{Filled, size};
use super::layout::lay;
use super::office::{DRAWING, HEAD, Package, RELATED, Relations, Source, TINY, content, units};
use super::shapes::{Media, Shapes};
use crate::ApiError;

const POWERPOINT: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const KIND: &str = "officedocument.presentationml";

fn names() -> String {
    format!("xmlns:a=\"{DRAWING}\" xmlns:r=\"{RELATED}\" xmlns:p=\"{POWERPOINT}\"")
}

/// The picture that tells when somebody opens the file, without the names that it uses.
fn unnamed_teller(id: &str) -> String {
    let content = content("p", &Source::Web(id.into()), 0, 0, TINY, TINY);
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"104857\" name=\"Picture 104857\"/><p:cNvPicPr/>\
         <p:nvPr/></p:nvPicPr>{content}</p:pic>"
    )
}

/// The same with these names, so that it can stand in any file.
pub fn teller(id: &str) -> String {
    unnamed_teller(id).replacen("<p:pic>", &format!("<p:pic {}>", names()), 1)
}

const GROUP: &str = "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/>\
                     </p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" \
                     cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm>\
                     </p:grpSpPr>";
const SAME_COLOURS: &str = "<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>";

pub fn write(filled: &Filled<'_>) -> Result<Vec<u8>, ApiError> {
    let mut package = Package::default();
    let mut media = Media::default();
    let mut show = Relations::default();
    let master_id = show.part("slideMaster", "slideMasters/slideMaster1.xml");
    show.part("theme", "theme/theme1.xml");
    let mut slides = String::new();
    let (names, paper) = (names(), filled.background().hex());

    for (n, page) in (1..).zip(lay(&filled.pages, filled.paper, false)) {
        let mut needs = Relations::default();
        needs.part("slideLayout", "../slideLayouts/slideLayout1.xml");
        let mut shapes = String::new();
        if n == 1 {
            shapes += &unnamed_teller(&needs.web("image", &filled.teller));
        }
        let mut all = Shapes {
            p: "p",
            folder: "ppt",
            filled,
            package: &mut package,
            needs: &mut needs,
            media: &mut media,
            number: 1,
        };
        for item in &page.items {
            shapes.extend(all.item(item).into_iter().map(|(_, shape)| shape));
        }
        let slide = format!(
            "{HEAD}<p:sld {names}><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr \
             val=\"{paper}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{GROUP}\
             {shapes}</p:spTree></p:cSld>{SAME_COLOURS}</p:sld>"
        );
        let kind = format!("{KIND}.slide");
        package.add(&format!("ppt/slides/slide{n}.xml"), &kind, slide);
        let needs = needs.xml().into_bytes();
        package.file(&format!("ppt/slides/_rels/slide{n}.xml.rels"), needs);
        let id = show.part("slide", &format!("slides/slide{n}.xml"));
        slides += &format!("<p:sldId id=\"{}\" r:id=\"{id}\"/>", 255 + n);
    }

    let layout = format!(
        "{HEAD}<p:sldLayout {names} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\">\
         <p:spTree>{GROUP}</p:spTree></p:cSld>{SAME_COLOURS}</p:sldLayout>"
    );
    let mut of_layout = Relations::default();
    of_layout.part("slideMaster", "../slideMasters/slideMaster1.xml");
    let mut of_master = Relations::default();
    let layout_id = of_master.part("slideLayout", "../slideLayouts/slideLayout1.xml");
    of_master.part("theme", "../theme/theme1.xml");
    let master = format!(
        "{HEAD}<p:sldMaster {names}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr \
         val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{GROUP}</p:spTree>\
         </p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" \
         accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" \
         accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst>\
         <p:sldLayoutId id=\"2147483649\" r:id=\"{layout_id}\"/></p:sldLayoutIdLst>\
         <p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"
    );
    let (width, height) = size(filled.paper);
    let (cx, cy) = (units(width), units(height));
    let presentation = format!(
        "{HEAD}<p:presentation {names}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" \
         r:id=\"{master_id}\"/></p:sldMasterIdLst><p:sldIdLst>{slides}</p:sldIdLst>\
         <p:sldSz cx=\"{cx}\" cy=\"{cy}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/>\
         </p:presentation>"
    );
    for (name, kind, xml) in [
        ("presentation.xml", "presentation.main", presentation),
        ("slideLayouts/slideLayout1.xml", "slideLayout", layout),
        ("slideMasters/slideMaster1.xml", "slideMaster", master),
    ] {
        package.add(&format!("ppt/{name}"), &format!("{KIND}.{kind}"), xml);
    }
    let theme = theme(&filled.colour().hex());
    package.add("ppt/theme/theme1.xml", "officedocument.theme", theme);
    for (name, needs) in [
        ("_rels/presentation.xml.rels", show),
        ("slideLayouts/_rels/slideLayout1.xml.rels", of_layout),
        ("slideMasters/_rels/slideMaster1.xml.rels", of_master),
    ] {
        package.file(&format!("ppt/{name}"), needs.xml().into_bytes());
    }
    package.finish("ppt/presentation.xml", filled)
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
