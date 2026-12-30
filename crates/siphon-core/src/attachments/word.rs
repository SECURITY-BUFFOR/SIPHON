//! A file of Word.

use siphon_protocol::text::escaped;

use super::office::{
    DRAWING, HEAD, Package, RELATED, Relations, Source, TINY, code_of, content, size_of_logo, units,
};
use super::sheet::{Line, Logo, Piece, Sheet};
use crate::ApiError;

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const KIND: &str = "officedocument.wordprocessingml";

/// A picture in a line of text.
pub fn picture(source: &Source, number: u32, about: &str, width: u32, height: u32) -> String {
    let about = escaped(about);
    let content = content("pic", source, 0, 0, width, height);
    format!(
        "<w:r><w:drawing><wp:inline xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/\
         wordprocessingDrawing\" xmlns:r=\"{RELATED}\" distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
         <wp:extent cx=\"{width}\" cy=\"{height}\"/>\
         <wp:docPr id=\"{number}\" name=\"Picture {number}\" descr=\"{about}\"/>\
         <wp:cNvGraphicFramePr/><a:graphic xmlns:a=\"{DRAWING}\"><a:graphicData \
         uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:nvPicPr><pic:cNvPr id=\"{number}\" name=\"Picture {number}\"/><pic:cNvPicPr/>\
         </pic:nvPicPr>{content}</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>\
         </w:r>"
    )
}

/// A line so low that nobody sees it, with the picture that tells when somebody opens the file.
/// It can stand in any document: it brings the names along that it uses.
pub fn teller(id: &str) -> String {
    let picture = picture(&Source::Web(id.into()), 104_857, "", TINY, TINY);
    format!(
        "<w:p xmlns:w=\"{WORD}\" xmlns:r=\"{RELATED}\"><w:pPr><w:spacing w:before=\"0\" \
         w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/></w:pPr>{picture}</w:p>"
    )
}

fn run(text: &str, looks: &str) -> String {
    let text = escaped(text);
    format!("<w:r><w:rPr>{looks}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn paragraph(looks: &str, content: &str) -> String {
    format!("<w:p><w:pPr>{looks}</w:pPr>{content}</w:p>")
}

fn line(line: &Line, link: &str, id: &str) -> String {
    let pieces = line.iter().map(|piece| match piece {
        Piece::Text(text) => run(text, ""),
        Piece::Link => {
            let run = run(link, "<w:rStyle w:val=\"Hyperlink\"/>");
            format!("<w:hyperlink r:id=\"{id}\">{run}</w:hyperlink>")
        }
    });
    paragraph("", &pieces.collect::<String>())
}

pub fn write(sheet: &Sheet<'_>) -> Result<Vec<u8>, ApiError> {
    let mut package = Package::default();
    let mut needs = Relations::default();
    needs.part("styles", "styles.xml");
    let link = needs.link(sheet);
    let mut body = teller(&needs.web("image", &sheet.picture));
    let apart = "<w:spacing w:before=\"240\" w:after=\"120\"/>";

    match &sheet.logo {
        Some(Logo::Picture(logo)) => {
            let name = package.picture("word", "logo", logo.data, logo.is_png);
            let id = needs.part("image", &format!("media/{name}"));
            let (width, height) = size_of_logo(logo);
            let picture = picture(&Source::Inside(id), 2, &sheet.author, width, height);
            body += &paragraph(apart, &picture);
        }
        Some(Logo::Name { name, .. }) => {
            let looks = format!("<w:b/><w:color w:val=\"{}\"/>", sheet.colour.hex());
            body += &paragraph(apart, &run(name, &looks));
        }
        None => {}
    }
    if !sheet.title.is_empty() {
        body += &paragraph("<w:pStyle w:val=\"Title\"/>", &run(&sheet.title, ""));
    }
    for text in sheet.lines() {
        body += &line(text, &sheet.link, &link);
    }
    if !sheet.button.is_empty() {
        let looks = format!(
            "<w:b/><w:color w:val=\"{}\"/><w:shd w:val=\"clear\" w:color=\"auto\" \
             w:fill=\"{}\"/>",
            sheet.colour.text(),
            sheet.colour.hex()
        );
        // Blanks that do not end a line are the frame of the button.
        let blank = run("\u{a0}\u{a0}", &looks);
        let name = run(&sheet.button, &looks);
        let button = format!("<w:hyperlink r:id=\"{link}\">{blank}{name}{blank}</w:hyperlink>");
        body += &paragraph("<w:spacing w:before=\"240\" w:after=\"240\"/>", &button);
    }
    if let Some(code) = code_of(sheet) {
        let name = package.picture("word", "code", &code, true);
        let id = needs.part("image", &format!("media/{name}"));
        let side = units(110.0);
        let picture = picture(&Source::Inside(id), 3, "QR code", side, side);
        body += &paragraph(apart, &picture);
    }

    let document = format!(
        "{HEAD}<w:document xmlns:w=\"{WORD}\" xmlns:r=\"{RELATED}\"><w:body>{body}<w:sectPr>\
         <w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"1134\" \
         w:bottom=\"1134\" w:left=\"1134\" w:header=\"709\" w:footer=\"709\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>"
    );
    package.add(
        "word/document.xml",
        &format!("{KIND}.document.main"),
        document,
    );
    package.file("word/_rels/document.xml.rels", needs.xml().into_bytes());
    package.add(
        "word/styles.xml",
        &format!("{KIND}.styles"),
        styles(&sheet.colour.hex()),
    );
    package.finish("word/document.xml", sheet)
}

fn styles(colour: &str) -> String {
    let fonts = "<w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"Calibri\" \
                 w:cs=\"Calibri\"/>";
    format!(
        "{HEAD}<w:styles xmlns:w=\"{WORD}\"><w:docDefaults><w:rPrDefault><w:rPr>{fonts}\
         <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr>\
         <w:spacing w:after=\"0\" w:line=\"276\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>\
         </w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
         <w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\">\
         <w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/>\
         <w:semiHidden/></w:style>\
         <w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/>\
         <w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr>\
         <w:spacing w:before=\"120\" w:after=\"240\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>\
         <w:rPr><w:b/><w:color w:val=\"{colour}\"/><w:sz w:val=\"40\"/><w:szCs w:val=\"40\"/>\
         </w:rPr></w:style><w:style w:type=\"character\" w:styleId=\"Hyperlink\">\
         <w:name w:val=\"Hyperlink\"/><w:basedOn w:val=\"DefaultParagraphFont\"/><w:rPr>\
         <w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/></w:rPr></w:style></w:styles>"
    )
}
