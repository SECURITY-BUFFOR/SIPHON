//! What comes with an email: the QR code in it, and files that everybody gets for themselves.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use chrono::{DateTime, Utc};
use siphon_core::attachments::{self, Made, Reader, Ready};
use siphon_core::code;
use siphon_core::emails::{Links, Values};
use siphon_core::pages::email::{self, Part};
use siphon_core::pages::{Brand, File, Files, View, file, render, render_email};
use siphon_db::emails::{Attachment, AttachmentKind, Paper, PaperSize};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

fn acme() -> Brand {
    Brand {
        name: "Acme".into(),
        support_address: String::new(),
        colour: "#6a3fc4".into(),
        logo: None,
    }
}

// ---- QR codes ----

/// Reads the dark squares out of a picture, without the empty frame around them.
fn squares(png: &[u8]) -> Vec<Vec<bool>> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    assert_eq!(info.width, info.height);
    assert_eq!(info.color_type, png::ColorType::Grayscale);
    let width = info.width as usize;
    let dark = |x: usize, y: usize| data[y * width + x] < 128;
    let edge = (0..width).find(|n| dark(*n, *n)).unwrap();
    // The first corner is a dark line of seven squares.
    let line = (edge..width).take_while(|x| dark(*x, edge)).count();
    let scale = line / 7;
    assert_eq!(edge, 4 * scale, "the frame has to be four squares wide");
    let count = (width - 2 * edge) / scale;
    let square = |n: usize| edge + n * scale + scale / 2;
    (0..count)
        .map(|y| (0..count).map(|x| dark(square(x), square(y))).collect())
        .collect()
}

#[test]
fn a_qr_code_holds_the_whole_link() {
    let link = "https://portal.example.com:8443/abcdefghijklmnopqrstuvwxyz/code.html";
    let found = squares(&code::png(link));
    let expected = qrcodegen::QrCode::encode_text(link, qrcodegen::QrCodeEcc::Medium).unwrap();
    let size = usize::try_from(expected.size()).unwrap();
    assert_eq!(found.len(), size);
    for (y, line) in found.iter().enumerate() {
        for (x, dark) in line.iter().enumerate() {
            let module = expected.get_module(x as i32, y as i32);
            assert_eq!(*dark, module, "{x} {y}");
        }
    }
}

/// What is wrong, as "part line: text".
fn wrong(html: &str, text: &str, files: bool) -> Vec<String> {
    let found = email::check("Rules", html, text, files).into_iter();
    found
        .map(|p| format!("{:?} {}: {}", p.part, p.line, p.text))
        .collect()
}

const NOTHING: [String; 0] = [];

#[test]
fn an_email_needs_one_way_to_the_pages() {
    let link = "<a href=\"{{ link }}\">Open</a>";
    let picture = "<img src=\"{{ qrcode }}\" alt=\"QR code\" width=\"180\" height=\"180\">";
    for html in [link, picture, "<p>Scan this: {{ qrcode }}</p>"] {
        assert_eq!(wrong(html, "", false), NOTHING, "{html}");
        for text in ["Open {{ link }}", "Open {{ qrcode }}"] {
            assert_eq!(wrong(html, text, false), NOTHING, "{html} {text}");
        }
    }
    let found = wrong("<p>Hello</p>", "Hello", false);
    assert_eq!(found.len(), 2, "{found:?}");
    for (found, part) in found.iter().zip([Part::Html, Part::Text]) {
        assert!(found.starts_with(&format!("{part:?} 0")), "{found}");
        assert!(
            found.contains("{{ link }}") && found.contains("{{ qrcode }}"),
            "{found}"
        );
    }
    // A file has the link in it.
    assert_eq!(wrong("<p>Hello</p>", "Hello", true), NOTHING);
}

#[test]
fn a_qr_code_stands_only_where_people_see_it() {
    let link = "<a href=\"{{ link }}\">Open</a>\n";
    for html in [
        "<a href=\"{{ qrcode }}\">x</a>",
        "<img src=\"https://a.example/{{ qrcode }}\">",
        "<img src=\"{{ qrcode }}.png\">",
        "<img src=\"a.png\" alt=\"{{ qrcode }}\">",
        "<p style=\"background: url({{ qrcode }})\">x</p>",
        "<style>p { background: url({{ qrcode }}) }</style>",
        "<table background=\"{{ qrcode }}\"></table>",
    ] {
        let found = wrong(&format!("{link}{html}"), "", false);
        assert_eq!(found.len(), 1, "{html}: {found:?}");
        assert!(found[0].starts_with("Html 2: “qrcode” "), "{found:?}");
    }
    let found = email::check("Rules {{ qrcode }}", link, "", false);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].part, Part::Subject);
}

#[test]
fn everybody_gets_a_qr_code_of_their_own() {
    let html = "<title>x</title><p>Scan {{ qrcode }}</p>\
        <!--[if mso]><p>{{ qrcode }}</p><![endif]-->\
        <img src=\"{{ qrcode }}\" alt=\"Code\" width=\"90\">";
    let (done, pictures) = render_email(html, &Files::new(), &acme()).unwrap();
    // What is different for everybody is put in later.
    assert!(pictures.is_empty(), "{pictures:?}");
    let img = "<img src=\"{{ qrcode }}\" alt=\"QR code\" width=\"180\" height=\"180\">";
    assert!(done.contains(&format!("<p>Scan {img}</p>")), "{done}");
    assert!(
        done.contains(&format!("<!--[if mso]><p>{img}</p>")),
        "{done}"
    );
    assert!(
        done.contains("<img src=\"{{ qrcode }}\" alt=\"Code\" width=\"90\">"),
        "{done}"
    );
    // In the editor a picture shows an example, and text stays the text that somebody typed.
    let shown = render(html, &Files::new(), &acme(), View::Design).unwrap();
    assert!(shown.contains("Scan {{ qrcode }}"), "{shown}");
    assert!(shown.contains("src=\"data:image/png;base64,"), "{shown}");
}

#[test]
fn without_html_a_qr_code_is_a_link() {
    let html = "<p>Scan this code:</p><img src=\"{{ qrcode }}\" alt=\"QR code\"><p>Bye</p>";
    assert_eq!(email::as_text(html), "Scan this code:\n\n{{ link }}\n\nBye");
    assert_eq!(
        email::as_text("<p>Scan {{ qrcode }}</p>"),
        "Scan {{ qrcode }}"
    );
}

// ---- files that SIPHON makes ----

const ID: Uuid = Uuid::from_u128(7);
const BASE: &str = "https://portal.example.com:8443/abcdefghijklmnopqrstuvwxyz";
const LINK: &str = "https://portal.example.com:8443/abcdefghijklmnopqrstuvwxyz/\
                    00000000-0000-0000-0000-000000000007.html";
const PICTURE: &str = "https://portal.example.com:8443/abcdefghijklmnopqrstuvwxyz/\
                       00000000-0000-0000-0000-000000000007.png";
const CODE: &str = "https://portal.example.com:8443/abcdefghijklmnopqrstuvwxyz/\
                    00000000-0000-0000-0000-000000000007.code.html";

use AttachmentKind::{Docx, Html, Ics, Own, Pdf, Pptx, Svg, Xlsx};

/// What the examples say. It has a bit of everything.
const DESIGN: &str = r##"<section>
<img src="{{ company.logo }}" alt="Acme" style="width: 40mm">
<h1>Hours &amp; &lt;rules&gt;</h1>
<p>Hello {{ first_name }},<br>see {{ link }} today.</p>
<table>
<tr><th>Name</th><th>Days</th></tr>
<tr><td>Gęś</td><td>3</td></tr>
</table>
<p><a href="{{ link }}" style="padding: 8pt 18pt; background-color: {{ company.colour }}">Open the list</a></p>
<img src="{{ qrcode }}" alt="QR code" style="width: 40mm">
</section>"##;

fn attachment(kind: AttachmentKind) -> Attachment {
    let is_designed = kind.is_designed();
    let of_invitation = |text: &str| match kind {
        Ics => text.to_string(),
        _ => String::new(),
    };
    Attachment {
        id: ID,
        kind,
        name: "List for {{ last_name }}".into(),
        html: if is_designed {
            DESIGN.into()
        } else {
            String::new()
        },
        paper: Paper::of(kind),
        title: of_invitation("Hours & <rules>"),
        text: of_invitation("Hello {{ first_name }},\nsee {{ link }} today."),
        button: of_invitation("Open the list"),
        qrcode: is_designed,
        file: String::new(),
        days: 1,
        time: "10:00".into(),
        minutes: 30,
    }
}

/// A file with only this in it.
fn design(kind: AttachmentKind, html: &str) -> Attachment {
    Attachment {
        html: html.into(),
        ..attachment(kind)
    }
}

fn time(text: &str) -> DateTime<Utc> {
    text.parse().unwrap()
}

/// As one person gets it who works in Warsaw. It is a Friday.
fn made_for(a: &Attachment, files: &Files, brand: &Brand) -> Made {
    let person = [
        ("first_name", "Żaneta"),
        ("last_name", "O'Neil <x>/y"),
        ("position", ""),
    ];
    let person = person.map(|(name, value)| (name.to_string(), value.to_string()));
    let links = Links::of(format!("{BASE}/start"));
    let values = Values {
        person: person.into(),
        links: &links,
    };
    let reader = Reader {
        values: &values,
        brand,
        from: ("Help; Desk".into(), "help@example.com".into()),
        now: time("2027-03-26T09:30:00Z"),
        zone: chrono_tz::Europe::Warsaw,
    };
    let ready = Ready::of(a.clone(), files, brand).unwrap();
    ready.make(&reader).unwrap()
}

fn made(a: &Attachment) -> Made {
    made_for(a, &Files::new(), &acme())
}

fn unpacked(data: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(data)).unwrap();
    let mut files = BTreeMap::new();
    for number in 0..zip.len() {
        let mut file = zip.by_index(number).unwrap();
        let mut content = Vec::new();
        file.read_to_end(&mut content).unwrap();
        let name = file.name().unwrap().to_string();
        assert!(!files.contains_key(&name), "{name} is there twice");
        files.insert(name, content);
    }
    files
}

fn packed(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The texts of an office file, one after the other, and where its parts lead.
struct Office {
    parts: BTreeMap<String, Vec<u8>>,
}

impl Office {
    fn of(data: &[u8]) -> Self {
        let parts = unpacked(data);
        for (name, data) in &parts {
            if name.ends_with(".xml") || name.ends_with(".rels") {
                let text = std::str::from_utf8(data).unwrap();
                let mut reader = quick_xml::Reader::from_str(text);
                loop {
                    match reader.read_event() {
                        Ok(quick_xml::events::Event::Eof) => break,
                        Ok(_) => {}
                        Err(e) => panic!("{name}: {e}\n{text}"),
                    }
                }
            }
        }
        let office = Self { parts };
        office.belongs_together();
        office
    }

    fn part(&self, name: &str) -> &str {
        let part = self.parts.get(name);
        let part = part.unwrap_or_else(|| panic!("{name} is not among {:?}", self.parts.keys()));
        std::str::from_utf8(part).unwrap()
    }

    /// `(id, target, whether it is elsewhere)` of everything that a part needs.
    fn needs(&self, part: &str) -> Vec<(String, String, bool)> {
        let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
        let folder = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let Some(all) = self.parts.get(&format!("{folder}_rels/{name}.rels")) else {
            return Vec::new();
        };
        let value = |entry: &str, name: &str| {
            let from = entry.find(&format!(" {name}=\""))? + name.len() + 3;
            let value = &entry[from..from + entry[from..].find('"')?];
            Some(html_escape::decode_html_entities(value).into_owned())
        };
        let all = std::str::from_utf8(all).unwrap();
        let entries = all.split("<Relationship").skip(2);
        entries
            .map(|entry| {
                let of = |name| value(entry, name).unwrap();
                let elsewhere = value(entry, "TargetMode").as_deref() == Some("External");
                (of("Id"), of("Target"), elsewhere)
            })
            .collect()
    }

    /// Every part is described, and everything that a part names is there.
    fn belongs_together(&self) {
        let types = self.part("[Content_Types].xml");
        for name in self.parts.keys().filter(|n| *n != "[Content_Types].xml") {
            let end = name.rsplit('.').next().unwrap();
            let known = types.contains(&format!("PartName=\"/{name}\""))
                || types
                    .to_lowercase()
                    .contains(&format!("extension=\"{}\"", end.to_lowercase()));
            assert!(known, "nothing says what {name} is");
            if name.ends_with(".rels") {
                continue;
            }
            let needs = self.needs(name);
            let mut ids: Vec<&String> = needs.iter().map(|(id, _, _)| id).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), needs.len(), "{name} has an id twice");
            if name.ends_with(".xml") {
                let text = self.part(name);
                for found in text.split(" r:").skip(1) {
                    let id = found.split('"').nth(1).unwrap().to_string();
                    let known = needs.iter().any(|(known, _, _)| *known == id);
                    assert!(known, "{name} needs {id}");
                }
            }
            let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
            for (_, target, elsewhere) in needs {
                if elsewhere {
                    continue;
                }
                let mut path: Vec<&str> = match target.strip_prefix('/') {
                    Some(_) => Vec::new(),
                    None => folder.split('/').collect(),
                };
                for part in target.split('/').filter(|p| !p.is_empty()) {
                    match part {
                        ".." => drop(path.pop()),
                        part => path.push(part),
                    }
                }
                let path = path.join("/");
                assert!(self.parts.contains_key(&path), "{name} needs {path}");
            }
        }
    }

    /// Where it leads, over all of its parts.
    fn elsewhere(&self) -> Vec<String> {
        let all = self.parts.keys().flat_map(|name| self.needs(name));
        let mut all: Vec<String> = all.filter(|n| n.2).map(|n| n.1).collect();
        all.sort();
        all.dedup();
        all
    }

    /// All texts of a part.
    fn text(&self, part: &str) -> String {
        let mut reader = quick_xml::Reader::from_str(self.part(part));
        let mut text = String::new();
        loop {
            use quick_xml::events::Event;
            match reader.read_event().unwrap() {
                Event::Eof => break,
                Event::Text(t) => text.push_str(&t),
                Event::GeneralRef(r) => {
                    let name = format!("&{};", &*r);
                    text.push_str(&html_escape::decode_html_entities(&name));
                }
                Event::End(e) if ["p", "row", "br"].contains(&local(e.name().as_ref())) => {
                    text.push('\n')
                }
                Event::Empty(e) if local(e.name().as_ref()) == "br" => text.push('\n'),
                Event::End(e) if local(e.name().as_ref()) == "c" => text.push('|'),
                _ => {}
            }
        }
        text
    }
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap()
}

#[test]
fn a_word_file_tells_that_it_was_opened() {
    let file = made(&attachment(Docx));
    assert_eq!(file.name, "List for O'Neil _x__y.docx");
    assert_eq!(
        file.content_type,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    );
    let word = Office::of(&file.data);
    let text = word.text("word/document.xml");
    for part in [
        "Acme\n",
        "Hours & <rules>\n",
        "Hello Żaneta,\n",
        &format!("see {LINK} today.\n"),
        "Open the list",
    ] {
        assert!(text.contains(part), "{part:?} is not in {text:?}");
    }
    // The picture is loaded from there, and nothing else is.
    assert_eq!(word.elsewhere(), [LINK, PICTURE]);
    let shown = word.part("word/document.xml");
    assert_eq!(shown.matches("r:link=").count(), 1);
    let code = word.parts.values().filter(|d| d.starts_with(b"\x89PNG"));
    assert_eq!(
        code.map(|d| squares(d)).collect::<Vec<_>>(),
        [squares(&code::png(CODE))]
    );
}

#[test]
fn an_excel_file_has_a_table() {
    let file = made(&attachment(Xlsx));
    assert_eq!(file.name, "List for O'Neil _x__y.xlsx");
    let excel = Office::of(&file.data);
    assert_eq!(excel.elsewhere(), [LINK, PICTURE]);
    let sheet = "xl/worksheets/sheet1.xml";
    let text = excel.text(sheet);
    assert!(text.contains("Name|Days|\nGęś|3|\n"), "{text}");
    let hello = format!("Hello Żaneta,\nsee {LINK} today.|\n");
    assert!(text.contains(&hello), "{text}");
    // Numbers are numbers.
    assert!(excel.part(sheet).contains("<v>3</v>"));
    // Nothing that somebody typed is a formula.
    let cells = ["=HYPERLINK(\"x\")", "-3.5", "1e5", "007", "+48 1"];
    let cells = cells.map(|cell| format!("<td>{cell}</td>")).concat();
    let a = design(Xlsx, &format!("<table><tr>{cells}</tr></table>"));
    let excel = Office::of(&made(&a).data);
    let text = excel.text(sheet);
    assert!(
        text.contains("=HYPERLINK(\"x\")|-3.5|1e5|007|+48 1|"),
        "{text}"
    );
    let sheet = excel.part(sheet);
    assert!(
        !sheet.contains("<f>") && sheet.contains("<v>-3.5</v>"),
        "{sheet}"
    );
    assert_eq!(sheet.matches("<v>").count(), 1, "{sheet}");
}

/// The text of what stands between these two in `xml`, every time.
fn between<'a>(xml: &'a str, from: &str, to: &str) -> Vec<&'a str> {
    let parts = xml.split(from).skip(1);
    parts.map(|part| part.split(to).next().unwrap()).collect()
}

/// A price list says 12.50, and Excel would show 12.5.
#[test]
fn numbers_in_excel_look_as_somebody_typed_them() {
    let typed = ["12.50", "12.5", "7", "0.0", "-3.100"];
    let cells = typed.map(|cell| format!("<td>{cell}</td>")).concat();
    let a = design(Xlsx, &format!("<table><tr>{cells}</tr></table>"));
    let excel = Office::of(&made(&a).data);
    let styles = excel.part("xl/styles.xml");
    let formats: BTreeMap<&str, &str> = between(&styles, "<numFmt numFmtId=\"", "/>")
        .into_iter()
        .map(|format| format.split_once("\" formatCode=\"").unwrap())
        .map(|(id, code)| (id, code.trim_end_matches('"')))
        .collect();
    let looks = between(&styles, "<cellXfs", "</cellXfs>")[0];
    let looks = between(looks, "<xf numFmtId=\"", "\"");
    let sheet = excel.part("xl/worksheets/sheet1.xml");
    let cells = between(&sheet, "<c r=", "</c>").into_iter();
    let shown = cells.filter(|cell| cell.contains("<v>")).map(|cell| {
        let look: usize = between(cell, " s=\"", "\"")[0].parse().unwrap();
        let format = looks[look];
        let format = formats.get(format).copied().unwrap_or(format);
        (between(cell, "<v>", "</v>")[0], format)
    });
    assert_eq!(
        shown.collect::<Vec<_>>(),
        [
            ("12.50", "0.00"),
            ("12.5", "0"),
            ("7", "0"),
            ("0.0", "0.0"),
            ("-3.100", "0.000"),
        ]
    );
}

#[test]
fn a_presentation_has_slides() {
    let file = made(&attachment(Pptx));
    assert_eq!(file.name, "List for O'Neil _x__y.pptx");
    let slides = Office::of(&file.data);
    assert_eq!(slides.elsewhere(), [LINK, PICTURE]);
    let text = slides.text("ppt/slides/slide1.xml");
    for part in ["Hours & <rules>\n", "Hello Żaneta,\n", "Open the list\n"] {
        assert!(text.contains(part), "{part:?} is not in {text:?}");
    }
}

#[test]
fn office_files_need_no_more_than_a_name() {
    for kind in [Docx, Xlsx, Pptx, Html, Svg] {
        let a = design(kind, "");
        assert_eq!(
            attachments::check(std::slice::from_ref(&a), Some(&Files::new())),
            [],
            "{kind:?}"
        );
        let data = made(&a).data;
        if [Html, Svg].contains(&kind) {
            assert!(String::from_utf8(data).unwrap().contains(PICTURE));
        } else {
            assert_eq!(Office::of(&data).elsewhere(), [PICTURE], "{kind:?}");
        }
    }
}

/// One white dot.
fn dot() -> File {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[255, 0, 0, 128, 0, 0, 255, 255])
        .unwrap();
    drop(writer);
    file("logo.png", data)
}

#[test]
fn files_show_the_logo() {
    let brand = Brand {
        logo: Some(dot()),
        ..acme()
    };
    for (kind, folder) in [(Docx, "word"), (Xlsx, "xl"), (Pptx, "ppt")] {
        let office = Office::of(&made_for(&attachment(kind), &Files::new(), &brand).data);
        let logo = office.parts.iter().find(|(_, data)| **data == dot().data);
        let (name, _) = logo.unwrap_or_else(|| panic!("{kind:?} has no logo"));
        assert!(name.starts_with(&format!("{folder}/media/")), "{name}");
    }
    for kind in [Html, Svg] {
        let text = made_for(&attachment(kind), &Files::new(), &brand).data;
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains("data:image/png;base64,"), "{text}");
    }
    // Office programs do not know WebP, so there is the name.
    let brand = Brand {
        logo: Some(file("logo.webp", b"RIFF\x04\0\0\0WEBPVP8 ".to_vec())),
        ..acme()
    };
    let office = Office::of(&made_for(&attachment(Docx), &Files::new(), &brand).data);
    assert!(office.text("word/document.xml").contains("Acme\n"));
}

/// Everything that a PDF leads to.
fn leads_to(data: &[u8]) -> Vec<String> {
    let pdf = lopdf::Document::load_mem(data).unwrap();
    let mut found = Vec::new();
    for object in pdf.objects.values() {
        let Ok(dict) = object.as_dict() else { continue };
        let action = dict.get(b"A").and_then(|a| pdf.dereference(a));
        let action = action.ok().and_then(|(_, a)| a.as_dict().ok());
        if let Some(Ok(uri)) = action.map(|a| a.get(b"URI").and_then(lopdf::Object::as_str)) {
            found.push(String::from_utf8(uri.to_vec()).unwrap());
        }
    }
    found.sort();
    found.dedup();
    found
}

#[test]
fn a_pdf_has_a_link() {
    for logo in [None, Some(dot())] {
        let brand = Brand { logo, ..acme() };
        let file = made_for(&attachment(Pdf), &Files::new(), &brand);
        assert_eq!(file.name, "List for O'Neil _x__y.pdf");
        assert_eq!(file.content_type, "application/pdf");
        assert_eq!(leads_to(&file.data), [LINK]);
        let pdf = lopdf::Document::load_mem(&file.data).unwrap();
        assert_eq!(pdf.get_pages().len(), 1);
        let text = pdf.extract_text(&[1]).unwrap();
        for part in ["Hours & <rules>", "Hello Żaneta,", "Gęś", "Open the list"] {
            assert!(text.contains(part), "{part:?} is not in {text:?}");
        }
    }
}

#[test]
fn a_long_pdf_has_more_pages() {
    let line = "One long line with many words in it, so that it does not fit. ".repeat(4);
    let lines = format!("<p style=\"margin: 0\">{line}</p>").repeat(60);
    let html = format!("{lines}<p>{{{{ link }}}}{}</p>", "x".repeat(5000));
    let a = design(Pdf, &html);
    let pdf = lopdf::Document::load_mem(&made(&a).data).unwrap();
    let pages = pdf.get_pages().len();
    assert!((5..=6).contains(&pages), "{pages}");
}

#[test]
fn a_web_page_and_a_drawing_load_the_picture() {
    let page = made(&attachment(Html));
    assert_eq!(page.content_type, "text/html");
    let drawing = made(&attachment(Svg));
    assert_eq!(drawing.content_type, "image/svg+xml");
    assert_eq!(drawing.name, "List for O'Neil _x__y.svg");
    for file in [page, drawing] {
        let text = String::from_utf8(file.data).unwrap();
        for part in [
            "Hours &amp; &lt;rules&gt;",
            "Hello Żaneta,",
            "Open the list",
            "Acme",
        ] {
            assert!(text.contains(part), "{part:?} is not in {text}");
        }
        assert_eq!(text.matches(PICTURE).count(), 1, "{text}");
        assert!(text.contains(&format!("href=\"{LINK}\"")), "{text}");
        assert!(!text.contains("<script") && !text.contains("{{"), "{text}");
    }
}

/// The lines of an invitation as programs read them.
fn lines(a: &Attachment) -> Vec<String> {
    let text = String::from_utf8(made(a).data).unwrap();
    assert!(text.ends_with("END:VCALENDAR\r\n"), "{text}");
    for line in text.split("\r\n") {
        assert!(line.len() <= 75 && !line.contains('\n'), "{line}");
    }
    let whole = text.replace("\r\n ", "");
    whole.lines().map(str::to_string).collect()
}

#[test]
fn an_invitation_is_on_a_working_day() {
    let a = attachment(Ics);
    let file = made(&a);
    assert_eq!(file.name, "List for O'Neil _x__y.ics");
    assert_eq!(
        file.content_type,
        "text/calendar; charset=utf-8; method=PUBLISH"
    );
    let lines = lines(&a);
    let text = "DESCRIPTION:Hello Żaneta\\,\\nsee ";
    for line in [
        "METHOD:PUBLISH".to_string(),
        // The Monday after that Friday, when summer time has begun.
        "DTSTART:20270329T080000Z".into(),
        "DTEND:20270329T083000Z".into(),
        "DTSTAMP:20270326T093000Z".into(),
        "SUMMARY:Hours & <rules>".into(),
        "ORGANIZER;CN=\"Help; Desk\":mailto:help@example.com".into(),
        format!("URL:{LINK}"),
        format!("{text}{LINK} today.\\n\\nOpen the list: {LINK}"),
    ] {
        assert!(lines.contains(&line), "{line} is not in {lines:#?}");
    }
    let html = lines.iter().find(|l| l.starts_with("X-ALT-DESC"));
    assert!(
        html.unwrap()
            .contains(&format!("<a href=\"{LINK}\">Open the list</a>"))
    );
}

/// What is wrong with one attachment, as "line: text".
fn wrong_with(a: Attachment) -> Vec<String> {
    let found = attachments::check(&[a], Some(&Files::new())).into_iter();
    found
        .map(|p| {
            assert_eq!((p.part, p.attachment), (Part::Attachment, Some(ID)));
            format!("{}: {}", p.line, p.text)
        })
        .collect()
}

#[test]
fn what_cannot_work_is_said_before() {
    for kind in [Docx, Xlsx, Pptx, Pdf, Html, Svg, Ics] {
        assert_eq!(wrong_with(attachment(kind)), NOTHING, "{kind:?}");
    }
    type Change = fn(&mut Attachment);
    let cases: [(AttachmentKind, Change, &str); 12] = [
        (Docx, |a| a.name = " ".into(), "0: Enter a name"),
        (
            Docx,
            |a| a.name = "{{ link }}".into(),
            "0: “link” cannot stand in the name",
        ),
        (
            Ics,
            |a| a.title = "{{ nope }}".into(),
            "“nope” is not known",
        ),
        (
            Ics,
            |a| a.title = "{{ link }}".into(),
            "0: “link” cannot stand in the title",
        ),
        (
            Ics,
            |a| a.text = "{{ qrcode }}".into(),
            "0: A QR code cannot stand in the text",
        ),
        (Ics, |a| a.text = "a\0b".into(), "characters"),
        (Ics, |a| a.title = "a\nb".into(), "one line"),
        (Ics, |a| a.text = "x".repeat(20_001), "20000"),
        (Ics, |a| a.time = "25:00".into(), "time"),
        (Ics, |a| a.minutes = 0, "long"),
        (Own, |_| {}, "Upload"),
        (Html, |a| a.html = "x".repeat(400_000), "up to"),
    ];
    for (kind, change, text) in cases {
        let mut a = attachment(kind);
        change(&mut a);
        let found = wrong_with(a);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert!(found[0].contains(text), "{text}: {found:?}");
    }
}

#[test]
fn what_cannot_stand_in_a_design_is_said_with_its_line() {
    for (html, text) in [
        ("<p>{{ nope }}</p>", "“nope” is not known"),
        ("<p>{{ qrcode }}</p>", "Add the block “QR code”"),
        ("<p>{{ company.logo }}</p>", "Add the block “Logo”"),
        ("<p>{{ company.colour }}</p>", "is a colour"),
        ("<video src=\"a.mp4\"></video>", "<video> cannot stand"),
        ("<section><p>x</p></section>", "in another page"),
        ("<img src=\"images/a.png\">", "“images/a.png” is not there"),
        ("<img src=\"https://a.example/x.png\">", "one of the files"),
        ("<img src=\"{{ link }}\">", "one of the files"),
        ("<a href=\"javascript:x()\">x</a>", "Nothing can open"),
        ("<a href=\"{{ qrcode }}\">x</a>", "is no address"),
        (
            "<p style=\"color: {{ link }}\">x</p>",
            "cannot stand in a style",
        ),
    ] {
        let html = format!("<section>\n<p>{{{{ link }}}}</p>\n{html}\n</section>");
        let found = wrong_with(design(Docx, &html));
        assert_eq!(found.len(), 1, "{html}: {found:?}");
        assert!(
            found[0].starts_with("3: ") && found[0].contains(text),
            "{found:?}"
        );
    }
    let found = wrong_with(design(Docx, "{{ link }} {{ nope }}"));
    assert!(found.len() == 1 && found[0].contains("nope"), "{found:?}");
    // Neither can say that it was opened.
    let found = wrong_with(design(Pdf, "<p>Hello</p>"));
    assert!(found.len() == 1 && found[0].contains("PDF"), "{found:?}");
    for html in ["Open {{ link }}", "<img src=\"{{ qrcode }}\">"] {
        assert_eq!(wrong_with(design(Pdf, html)), NOTHING, "{html}");
    }
    let found = wrong_with(design(Pdf, "{{ link }} 你好"));
    assert!(found.len() == 1 && found[0].contains("你"), "{found:?}");
    // Other files have the letters of the computer that opens them.
    assert_eq!(wrong_with(design(Docx, "你好")), NOTHING);
}

#[test]
fn what_nobody_would_see_is_said_before() {
    let link = "<a href=\"{{ link }}\">Open</a>";
    let on = |inside: &str| wrong_with(design(Docx, &format!("<section>{inside}{link}</section>")));
    assert_eq!(on("<img alt=\"New picture\">").len(), 1);
    assert!(on("<img>")[0].starts_with("1: This picture is still empty."));
    let at = |place: &str| {
        on(&format!(
            "<p style=\"position: absolute; {place}\">Here</p>"
        ))
    };
    for inside in [
        "left: 0; top: 0",
        "left: 205mm; top: 290mm",
        "left: 95%; top: 1px",
    ] {
        assert_eq!(at(inside), NOTHING, "{inside}");
    }
    for beside in [
        "left: 210mm; top: 0",
        "left: 0; top: 300mm",
        "left: 100%; top: 0",
    ] {
        let found = at(beside);
        assert!(
            found[0].starts_with("1: This stands beside the page"),
            "{beside}: {found:?}"
        );
    }
    let mut a = design(
        Docx,
        &format!("<p style=\"position: absolute; top: 250mm\">x</p>{link}"),
    );
    assert_eq!(wrong_with(a.clone()), NOTHING);
    a.paper.sideways = true;
    assert_eq!(wrong_with(a).len(), 1);
}

#[test]
fn a_column_is_as_wide_as_its_first_cell_with_a_width() {
    let cells = "<tr><td>a</td><td>b</td><td>c</td></tr>\
                 <tr><td>d</td><td style=\"width: 30mm\">e</td><td style=\"width: 20%\">f</td></tr>";
    let page = String::from_utf8(made(&design(Html, &format!("<table>{cells}</table>"))).data);
    let columns =
        "<colgroup><col><col style=\"width: 85.04pt\"><col style=\"width: 20%\"></colgroup>";
    let page = page.unwrap();
    assert!(page.contains(columns), "{page}");
}

/// The editor and web pages leave this to the browser, and the other files to SIPHON.
#[test]
fn on_a_web_page_everything_stands_where_it_does_in_the_other_files() {
    let html = "<img src=\"{{ qrcode }}\" alt=\"Code\" style=\"float: left; width: 40mm\">\n\
        <p>Beside</p>\n\
        <p><a href=\"{{ link }}\" style=\"padding: 8pt; background-color: #eee\">Below</a></p>\n\
        <div style=\"display: flex; gap: 8mm\"><div><p>First</p><p>Last</p></div>\
        <div><p style=\"margin-bottom: 3mm\">Asks</p></div></div>\n\
        <p>After</p>";
    let view = String::from_utf8(made(&design(Html, html)).data).unwrap();
    let element = |text: &str| {
        let at = view.find(&format!(">{text}<")).unwrap();
        &view[view[..at].rfind('<').unwrap()..at]
    };
    assert!(!element("Beside").contains("clear"), "{view}");
    // Only lines of text stand beside a picture.
    assert!(element("Below").contains("clear: both"), "{view}");
    // The space below the last thing in a column would only make the row higher.
    assert!(element("First").contains("margin-top: 0"), "{view}");
    assert!(!element("First").contains("margin-bottom: 0"), "{view}");
    assert!(element("Last").contains("margin-bottom: 0"), "{view}");
    assert!(element("Asks").contains("margin-bottom: 8.5pt"), "{view}");
    // Browsers make every row higher by its line.
    assert!(
        view.contains("td, th { padding: calc(0.3em - 0.375pt) calc(0.55em - 0.375pt)"),
        "{view}"
    );
}

#[test]
fn on_a_web_page_a_logo_and_a_code_look_as_in_the_other_files() {
    let html = "<img src=\"{{ company.logo }}\" alt=\"\" style=\"margin-left: auto; margin-right: auto\">\n\
        <img src=\"{{ company.logo }}\" alt=\"\" style=\"margin-left: auto\">\n\
        <img src=\"{{ qrcode }}\" alt=\"Code\">\n\
        <img src=\"{{ qrcode }}\" alt=\"Red\" style=\"color: #c00\">";
    let view = String::from_utf8(made(&design(Html, html)).data).unwrap();
    let element = |mark: &str| {
        let at = view.find(mark).unwrap();
        let from = view[..at].rfind('<').unwrap();
        &view[from..][..view[from..].find('>').unwrap()]
    };
    // Without a logo, the name of the company stands in its place.
    assert!(element(">Acme").contains("text-align: center"), "{view}");
    assert_eq!(
        view.matches("text-align: right; font-weight: bold").count(),
        1
    );
    // The panel beside it tells which colour a code has.
    assert!(element("alt=\"Code\"").contains("color: #000000"));
    assert!(element("alt=\"Red\"").contains("color: #CC0000"));
}

#[test]
fn an_email_has_a_few_attachments() {
    let all: Vec<Attachment> = (1..=6)
        .map(|n| Attachment {
            id: Uuid::from_u128(n),
            name: format!("List {n}"),
            ..attachment(Docx)
        })
        .collect();
    let check = |all: &[Attachment]| attachments::check(all, Some(&Files::new()));
    assert_eq!(check(&all[..5]), []);
    let found = check(&all);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].text.contains("up to 5"), "{found:?}");
    let mut two = all[..2].to_vec();
    two[1].name = "LIST 1".into();
    let found = check(&two);
    assert!(found[0].text.contains("same name"), "{found:?}");
    two[1].kind = Pdf;
    assert_eq!(check(&two), []);
    (two[1].name, two[1].id) = ("Other".into(), two[0].id);
    assert_eq!(check(&two).len(), 1);
}

#[test]
fn names_of_files_are_harmless() {
    for (name, expected) in [
        ("List.docx", "List.docx"),
        ("List.DOCX", "List.DOCX"),
        ("List.pdf", "List.pdf.docx"),
        ("  ..\\..\\etc/passwd. ", "_.._etc_passwd.docx"),
        ("a\u{202e}xcod.exe", "axcod.exe.docx"),
        ("{{ first_name }}", "Żaneta.docx"),
        ("{{ position }}", "Attachment.docx"),
    ] {
        let mut a = attachment(Docx);
        a.name = name.into();
        assert_eq!(made(&a).name, expected, "{name}");
    }
    let mut a = attachment(Docx);
    a.name = "ż".repeat(300);
    assert_eq!(made(&a).name.chars().count(), 125);
}

// ---- where things stand, and how they look ----

/// Where each word of a PDF stands on its page, from the upper left corner, in points.
fn places(data: &[u8], page: u32) -> Vec<(String, f64, f64)> {
    let pdf = lopdf::Document::load_mem(data).unwrap();
    let pages = pdf.get_pages();
    let id = pages[&page];
    let number = |object: &lopdf::Object| f64::from(object.as_float().unwrap());
    let edges = pdf.get_dictionary(id).unwrap().get(b"MediaBox").unwrap();
    let height = number(&edges.as_array().unwrap()[3]);
    let content = pdf.get_page_content(id);
    let content = lopdf::content::Content::decode(&content).unwrap();
    let fonts = pdf.get_page_fonts(id).unwrap();
    let (mut font, mut at, mut found) = (Vec::new(), (0.0, 0.0), Vec::new());
    for op in content.operations {
        match op.operator.as_str() {
            "Tf" => font = op.operands[0].as_name().unwrap().to_vec(),
            "Tm" => at = (number(&op.operands[4]), height - number(&op.operands[5])),
            "Tj" => {
                let encoding = fonts[&font].get_font_encoding(&pdf).unwrap();
                let bytes = op.operands[0].as_str().unwrap();
                let text = lopdf::Document::decode_text(&encoding, bytes).unwrap();
                found.push((text, at.0, at.1));
            }
            _ => {}
        }
    }
    found
}

fn place_of(places: &[(String, f64, f64)], text: &str) -> (f64, f64) {
    let found = places.iter().find(|(t, ..)| t.contains(text));
    let (_, x, y) = found.unwrap_or_else(|| panic!("{text} is not in {places:?}"));
    (*x, *y)
}

const MM: f64 = 72.0 / 25.4;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.6
}

#[test]
fn text_flows_down_and_other_things_stand_where_somebody_put_them() {
    let html = "<section>\
        <p style=\"margin: 0\">First</p>\
        <p style=\"margin: 0; text-align: right\">Right</p>\
        <p style=\"position: absolute; left: 100mm; top: 150mm\">Free</p>\
        <div style=\"display: flex; gap: 10mm\"><div><p>Left half</p></div>\
        <div><p>Right half {{ link }}</p></div></div></section>\
        <section><p>Second page</p></section>";
    let data = made(&design(Pdf, html)).data;
    let first = places(&data, 1);
    let (x, y) = place_of(&first, "First");
    assert!(close(x, 20.0 * MM), "{first:?}");
    // The next line is as far down as a line is high.
    let (right, below) = place_of(&first, "Right");
    assert!(close(below - y, 11.0 * 1.35), "{first:?}");
    assert!(right > 150.0 * MM && right < 190.0 * MM, "{first:?}");
    let (x, y) = place_of(&first, "Free");
    assert!(close(x, 100.0 * MM), "{first:?}");
    assert!(y > 150.0 * MM && y < 156.0 * MM, "{first:?}");
    // Two halves of 80 mm with 10 mm between them.
    let (left, _) = place_of(&first, "Left half");
    let (right, _) = place_of(&first, "Right half");
    assert!(
        close(left, 20.0 * MM) && close(right, 110.0 * MM),
        "{first:?}"
    );
    let second = places(&data, 2);
    assert!(close(place_of(&second, "Second").0, 20.0 * MM));
}

#[test]
fn text_stands_beside_a_picture_and_goes_on_below_it() {
    let words = "word ".repeat(200);
    let html = format!(
        "<img src=\"{{{{ qrcode }}}}\" style=\"float: left; width: 50mm; margin: 0 5mm 0 0\">\
         <p>{words}</p>"
    );
    let found = places(&made(&design(Pdf, &html)).data, 1);
    let (beside, below): (Vec<_>, Vec<_>) = found.iter().partition(|p| close(p.1, 75.0 * MM));
    // The last line beside it can end a little below it.
    let end = 70.0 * MM;
    assert!(
        beside.len() > 5 && beside.iter().all(|p| p.2 < end + 15.0),
        "{found:?}"
    );
    assert!(
        below.len() > 3 && below.iter().all(|p| p.2 > end),
        "{found:?}"
    );
    assert!(below.iter().all(|p| close(p.1, 20.0 * MM)), "{found:?}");
}

#[test]
fn long_tables_go_on_on_the_next_page() {
    let row = "<tr><td>Name</td><td><p>One</p><p>Two</p></td></tr>".repeat(60);
    let html = format!("<p>{{{{ link }}}}</p><table>{row}</table><p>Last</p>");
    let data = made(&design(Pdf, &html)).data;
    let count = lopdf::Document::load_mem(&data).unwrap().get_pages().len();
    assert!(count > 2, "{count}");
    let mut rows = 0;
    for page in 1..=u32::try_from(count).unwrap() {
        let found = places(&data, page);
        assert!(found.iter().all(|p| p.2 < 277.0 * MM), "{found:?}");
        // No row is torn apart.
        let of = |text: &str| found.iter().filter(|p| p.0 == text).count();
        assert_eq!((of("One"), of("Two")), (of("Name"), of("Name")));
        rows += of("Name");
    }
    assert_eq!(rows, 60);
}

#[test]
fn the_paper_has_a_size_and_an_edge() {
    let mut a = design(Pdf, "<p>{{ link }}</p>");
    a.paper = Paper {
        size: PaperSize::A5,
        sideways: true,
        margin: 10.0,
        colour: "#ffeecc".into(),
        ..a.paper
    };
    let data = made(&a).data;
    let pdf = lopdf::Document::load_mem(&data).unwrap();
    let page = pdf.get_dictionary(pdf.get_pages()[&1]).unwrap();
    let edges = page.get(b"MediaBox").unwrap().as_array().unwrap();
    let edges: Vec<f32> = edges
        .iter()
        .map(|e| e.as_float().unwrap().round())
        .collect();
    assert_eq!(edges, [0.0, 0.0, 595.0, 420.0]);
    assert!(close(places(&data, 1)[0].1, 10.0 * MM));
    a.kind = Docx;
    let word = Office::of(&made(&a).data);
    let shown = word.part("word/document.xml");
    assert!(
        shown.contains("w:w=\"11906\" w:h=\"8391\" w:orient=\"landscape\""),
        "{shown}"
    );
    assert!(
        shown.contains("<w:background w:color=\"FFEECC\"/>"),
        "{shown}"
    );
    a.kind = Pptx;
    a.paper = Paper::of(Pptx);
    let slides = Office::of(&made(&a).data);
    let shown = slides.part("ppt/presentation.xml");
    assert!(shown.contains("cx=\"12192000\" cy=\"6858000\""), "{shown}");
}

/// Text in every look that there is.
const LOOKS: &str = "<section><p style=\"font-family: Arial; font-size: 20pt; color: #ff0000; \
    text-align: center\">Red</p><p><b>Bold</b> <i>slanted</i> <u>under</u> <s>gone</s> \
    <span style=\"background-color: #ffff00\">marked</span></p>\
    <ul><li>Point</li></ul><ol><li>One</li><li>Two</li></ol>\
    <div style=\"border: 1pt dashed #00ff00; padding: 10pt; background-color: #eeeeee; \
    border-radius: 6pt\"><p>In a box</p></div><hr>\
    <div style=\"border: 3pt double #0000ff\"><p>Double</p></div>\
    <p><a href=\"https://a.example/\">Elsewhere</a></p></section>\
    <section><p>{{ link }}</p></section>";

#[test]
fn word_shows_the_same_looks() {
    let word = Office::of(&made(&design(Docx, LOOKS)).data);
    let shown = word.part("word/document.xml");
    for part in [
        "w:ascii=\"Arial\"",
        "<w:color w:val=\"FF0000\"/><w:sz w:val=\"40\"/>",
        "<w:jc w:val=\"center\"/>",
        "<w:b/>",
        "<w:i/>",
        "<w:u w:val=\"single\"/>",
        "<w:strike/>",
        "w:fill=\"FFFF00\"",
        "w:fill=\"EEEEEE\"",
        "w:val=\"dashed\" w:sz=\"8\" w:space=\"0\" w:color=\"00FF00\"",
        "<w:pageBreakBefore/>",
        "<w:pBdr>",
    ] {
        assert!(shown.contains(part), "{part} is not in {shown}");
    }
    let lists = word.part("word/numbering.xml");
    assert_eq!(lists.matches("<w:abstractNum ").count(), 2, "{lists}");
    assert_eq!(
        shown.matches("<w:numId w:val=\"2\"/>").count(),
        2,
        "{shown}"
    );
    assert_eq!(word.elsewhere(), ["https://a.example/", LINK, PICTURE]);
}

#[test]
fn slides_show_the_same_looks() {
    let slides = Office::of(&made(&design(Pptx, LOOKS)).data);
    let shown = slides.part("ppt/slides/slide1.xml");
    for part in [
        "typeface=\"Arial\"",
        "sz=\"2000\"",
        "algn=\"ctr\"",
        " b=\"1\"",
        " i=\"1\"",
        " u=\"sng\"",
        " strike=\"sngStrike\"",
        "<a:highlight><a:srgbClr val=\"FFFF00\"/>",
        "prst=\"roundRect\"",
        "<a:prstDash val=\"dash\"/>",
        " cmpd=\"dbl\">",
    ] {
        assert!(shown.contains(part), "{part} is not in {shown}");
    }
    let second = slides.text("ppt/slides/slide2.xml");
    assert!(second.contains(LINK), "{second}");
    // Only the first one tells.
    assert!(
        !slides
            .part("ppt/slides/_rels/slide2.xml.rels")
            .contains(PICTURE)
    );
}

#[test]
fn a_workbook_shows_the_same_looks() {
    let excel = Office::of(&made(&design(Xlsx, LOOKS)).data);
    let styles = excel.part("xl/styles.xml");
    for part in [
        "<name val=\"Arial\"/>",
        "<sz val=\"20\"/><color rgb=\"FFFF0000\"/>",
        "horizontal=\"center\"",
        "<fgColor rgb=\"FFEEEEEE\"/>",
        "style=\"dashed\"><color rgb=\"FF00FF00\"/>",
    ] {
        assert!(styles.contains(part), "{part} is not in {styles}");
    }
    let first = excel.part("xl/worksheets/sheet1.xml");
    for part in ["<b/>", "<i/>", "<strike/>", "<u/>"] {
        assert!(first.contains(part), "{part} is not in {first}");
    }
    let text = excel.text("xl/worksheets/sheet1.xml");
    assert!(
        text.contains("• Point|") && text.contains("2. Two|"),
        "{text}"
    );
    assert!(excel.text("xl/worksheets/sheet2.xml").contains(LINK));
    assert_eq!(excel.elsewhere(), ["https://a.example/", LINK, PICTURE]);
}

#[test]
fn cells_do_not_lie_on_each_other() {
    let html = "<h1>Title</h1><div style=\"border: 1pt solid #000; padding: 8pt\"><p>In</p>\
        <table><tr><td>a</td><td>b</td><td>c</td></tr><tr><td colspan=\"2\">d</td><td>e</td>\
        </tr></table></div><div style=\"display: flex; gap: 5mm\"><div style=\"flex: 2\">\
        <p>x</p><p>y</p></div><div style=\"background-color: #eee\"><p>z</p></div></div>\
        <p><a href=\"{{ link }}\" style=\"padding: 6pt; background-color: #000\">Go</a></p>";
    let excel = Office::of(&made(&design(Xlsx, html)).data);
    let sheet = excel.part("xl/worksheets/sheet1.xml");
    let mut seen = std::collections::HashSet::new();
    for merged in sheet.split("<mergeCell ref=\"").skip(1) {
        let name = merged.split('"').next().unwrap();
        let (from, to) = name.split_once(':').unwrap();
        let place = |cell: &str| {
            let digits = cell.find(|c: char| c.is_ascii_digit()).unwrap();
            let letters = cell[..digits].bytes();
            let column = letters.fold(0, |n, b| n * 26 + usize::from(b - b'A') + 1);
            (column, cell[digits..].parse::<usize>().unwrap())
        };
        let ((left, top), (right, bottom)) = (place(from), place(to));
        for column in left..=right {
            for row in top..=bottom {
                assert!(seen.insert((column, row)), "{name} is there twice: {sheet}");
            }
        }
    }
    let text = excel.text("xl/worksheets/sheet1.xml");
    for part in ["Title|", "In|", "a|b|c|\n", "d|e|\n", "x|", "y|", "z|"] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
    // A button stands above the cells.
    assert!(excel.text("xl/drawings/drawing1.xml").contains("Go"));
}

/// Excel would show the text behind the picture.
#[test]
fn cells_end_where_a_picture_begins() {
    let html = "<img src=\"{{ qrcode }}\" style=\"float: right; width: 40mm\">\
        <p>Some words beside it</p>";
    let excel = Office::of(&made(&design(Xlsx, html)).data);
    // The text has one cell for itself, and the picture begins in another column.
    let sheet = excel.part("xl/worksheets/sheet1.xml");
    assert!(!sheet.contains("<mergeCell "), "{sheet}");
    let before = &sheet[..sheet.find("<is>").unwrap()];
    let cell = before.rsplit("<c r=\"").next().unwrap();
    let last = cell.split(|c: char| c.is_ascii_digit()).next().unwrap();
    let drawing = excel.part("xl/drawings/drawing1.xml");
    let columns = drawing.split("<xdr:col>").skip(1);
    let columns = columns.map(|c| c.split('<').next().unwrap().parse::<u8>().unwrap());
    let picture = columns.max().unwrap();
    assert_eq!(last.len(), 1, "{sheet}");
    assert!(last.as_bytes()[0] - b'A' < picture, "{last} {picture}");
}

#[test]
fn a_button_can_become_wider_in_word() {
    let button = |style: &str, text: &str| {
        let html = format!(
            "<p style=\"text-align: center\"><a href=\"{{{{ link }}}}\" \
             style=\"background-color: #000; padding: 6pt; {style}\">{text}</a></p>"
        );
        let word = Office::of(&made(&design(Docx, &html)).data);
        word.part("word/document.xml").to_string()
    };
    let shown = button("", "Open the list");
    for part in [
        "<w:noWrap/>",
        "<w:jc w:val=\"center\"/><w:tblLayout w:type=\"autofit\"/>",
    ] {
        assert!(shown.contains(part), "{part} is not in {shown}");
    }
    // A very long one has to have several lines.
    assert!(!button("", &"many words ".repeat(20)).contains("noWrap"));
}

#[test]
fn things_with_a_place_of_their_own_keep_it_in_every_file() {
    let html = "<p>Text</p><img src=\"{{ qrcode }}\" style=\"position: absolute; left: 100mm; \
        top: 50mm; width: 30mm; color: #6a3fc4\"><p style=\"position: absolute; left: 10mm; \
        top: 200mm; width: 60mm\">Free text</p>";
    let units = |mm: f64| format!("{}", (mm * MM * 12_700.0).round());
    let (x, y, side) = (units(100.0), units(50.0), units(30.0));
    let word = Office::of(&made(&design(Docx, html)).data);
    let shown = word.part("word/document.xml");
    for part in [
        format!("relativeFrom=\"page\"><wp:posOffset>{x}</wp:posOffset>"),
        format!("relativeFrom=\"page\"><wp:posOffset>{y}</wp:posOffset>"),
        format!("<wp:extent cx=\"{side}\" cy=\"{side}\"/>"),
    ] {
        assert!(shown.contains(&part), "{part} is not in {shown}");
    }
    assert!(shown.contains("<wps:txbx>") && shown.contains("Free text"));
    let slides = Office::of(&made(&design(Pptx, html)).data);
    let shown = slides.part("ppt/slides/slide1.xml");
    let place = format!("<a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{side}\" cy=\"{side}\"/>");
    assert!(shown.contains(&place), "{place} is not in {shown}");
    let excel = Office::of(&made(&design(Xlsx, html)).data);
    let shown = excel.part("xl/drawings/drawing1.xml");
    assert!(
        shown.contains(&place) && shown.contains("Free text"),
        "{shown}"
    );
    let page = String::from_utf8(made(&design(Html, html)).data).unwrap();
    assert!(
        page.contains("position: absolute; left: 283.46pt; top: 141.73pt"),
        "{page}"
    );
}

#[test]
fn pictures_of_the_email_can_stand_in_a_file() {
    let files = Files::from([("images/a.png".to_string(), dot())]);
    let html = "<p>{{ link }}</p><img src=\"images/a.png\" style=\"width: 20mm\">";
    for (kind, folder) in [(Docx, "word"), (Xlsx, "xl"), (Pptx, "ppt")] {
        let a = design(kind, html);
        assert_eq!(
            attachments::check(std::slice::from_ref(&a), Some(&files)),
            []
        );
        let office = Office::of(&made_for(&a, &files, &acme()).data);
        let mut found = office.parts.iter().filter(|(_, data)| **data == dot().data);
        let (name, _) = found.next().unwrap();
        assert!(name.starts_with(&format!("{folder}/media/")), "{name}");
    }
    let pdf = made_for(&design(Pdf, html), &files, &acme()).data;
    let pdf = lopdf::Document::load_mem(&pdf).unwrap();
    let pictures = pdf.get_page_images(pdf.get_pages()[&1]).unwrap();
    assert!(pictures.iter().any(|p| (p.width, p.height) == (2, 1)));
    // Something else with that ending is no picture.
    let files = Files::from([(
        "images/a.png".to_string(),
        file("a.png", b"GIF89a".to_vec()),
    )]);
    let found = attachments::check(&[design(Docx, html)], Some(&files));
    assert!(
        found.len() == 1 && found[0].text.contains("PNG and JPEG"),
        "{found:?}"
    );
}

/// A PNG that only says how large it is, and has nothing in it.
fn empty_png(width: u32, height: u32) -> Vec<u8> {
    let sum = |data: &[u8]| {
        !data.iter().fold(!0_u32, |sum, byte| {
            (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
                (sum >> 1) ^ (0xedb8_8320 * (sum & 1))
            })
        })
    };
    let part = |kind: &[u8], data: &[u8]| {
        let inner = [kind, data].concat();
        let size = u32::try_from(data.len()).unwrap().to_be_bytes();
        [&size[..], &inner, &sum(&inner).to_be_bytes()].concat()
    };
    let head = [
        &width.to_be_bytes()[..],
        &height.to_be_bytes(),
        &[8, 6, 0, 0, 0],
    ]
    .concat();
    let parts = [
        part(b"IHDR", &head),
        part(b"IDAT", b"x"),
        part(b"IEND", b""),
    ];
    [b"\x89PNG\r\n\x1a\n".to_vec(), parts.concat()].concat()
}

/// A JPEG that only says how large it is, with so many numbers for each dot.
fn empty_jpeg(colours: u8) -> Vec<u8> {
    [
        &b"\xff\xd8\xff\xc0\x00\x0b\x08\x00\x10\x00\x10"[..],
        &[colours],
        b"\xff\xd9",
    ]
    .concat()
}

#[test]
fn pictures_that_a_file_cannot_show_are_a_problem() {
    let html = "<p>{{ link }}</p><img src=\"a.png\">";
    let found = |kind: AttachmentKind, data: Vec<u8>| {
        let files = Files::from([("a.png".to_string(), file("a.png", data))]);
        let found = attachments::check(&[design(kind, html)], Some(&files));
        let found = found.into_iter().map(|p| p.text);
        found.collect::<Vec<_>>().join(" ")
    };
    // Sixty-five bytes that would become four terabytes.
    for kind in [Docx, Pdf, Html] {
        let said = found(kind, empty_png(1_000_000, 1_000_000));
        assert!(said.contains("million dots"), "{kind:?}: {said}");
    }
    let said = found(Pdf, empty_jpeg(4));
    assert!(said.contains("CMYK"), "{said}");
    assert_eq!(found(Docx, empty_jpeg(4)), "");
    assert_eq!(found(Pdf, empty_jpeg(3)), "");
    let said = found(Pdf, empty_png(20, 20));
    assert!(said.contains("damaged"), "{said}");
    assert_eq!(found(Pdf, dot().data), "");
}

/// Nobody checks the logo of a company for this.
#[test]
fn a_logo_that_a_pdf_cannot_show_becomes_the_name() {
    let html = "<p>{{ link }}</p><img src=\"{{ company.logo }}\">";
    for data in [
        empty_png(1_000_000, 1_000_000),
        empty_png(20, 20),
        empty_jpeg(4),
    ] {
        let brand = Brand {
            logo: Some(file("logo.png", data)),
            ..acme()
        };
        let pdf = made_for(&design(Pdf, html), &Files::new(), &brand).data;
        place_of(&places(&pdf, 1), "Acme");
    }
}

#[test]
fn every_sheet_has_a_name_of_its_own() {
    let html = "<section><h1>Sheet2</h1></section><section><p>{{ link }}</p></section>\
                <section><h1>sheet3</h1></section><section><h1>Sheet2</h1></section>";
    let excel = Office::of(&made(&design(Xlsx, html)).data);
    let book = excel.part("xl/workbook.xml");
    let names = book.split("<sheet name=\"").skip(1);
    let names = names.map(|rest| rest.split('"').next().unwrap().to_lowercase());
    let mut names: Vec<String> = names.collect();
    assert_eq!(names.len(), 4, "{book}");
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 4, "{book}");
}

/// Word calls a file damaged in which a text box stands in another one.
#[test]
fn a_text_box_has_no_other_one_in_it() {
    let side = "<div style=\"float: left; width: 30mm\"><p>Beside</p></div><p>Rest of it</p>";
    let picture = "<img src=\"{{ qrcode }}\" style=\"float: right; width: 20mm\"><p>Rest of it</p>";
    for inner in [
        side.to_string(),
        picture.to_string(),
        format!("<table><tr><td>{side}</td></tr></table>"),
        format!("<div style=\"border: 1pt solid #000\">{picture}</div>"),
    ] {
        for around in [
            "position: absolute; left: 30mm; top: 60mm; width: 100mm",
            "float: right; width: 100mm",
        ] {
            let html = format!("<div style=\"{around}\">{inner}</div><p>Below {{{{ link }}}}</p>");
            let word = Office::of(&made(&design(Docx, &html)).data);
            let shown = word.part("word/document.xml");
            let (mut depth, mut boxes) = (0, 0);
            for tag in shown.split('<') {
                match tag.split([' ', '>']).next().unwrap() {
                    "w:txbxContent" => (depth, boxes) = (depth + 1, boxes + 1),
                    "/w:txbxContent" => depth -= 1,
                    "wp:anchor" => assert_eq!(depth, 0, "{around} {inner}: {shown}"),
                    _ => {}
                }
                assert!(depth < 2, "{around} {inner}: {shown}");
            }
            assert_eq!(boxes, 1, "{around} {inner}: {shown}");
            assert!(shown.contains("Rest of it"), "{shown}");
        }
    }
}

#[test]
fn a_table_with_too_many_columns_is_a_problem() {
    let table = |cells: String| format!("<p>{{{{ link }}}}</p>\n<table><tr>{cells}</tr></table>");
    for kind in [Docx, Xlsx, Pdf] {
        assert_eq!(
            wrong_with(design(kind, &table("<td>x</td>".repeat(26)))),
            NOTHING
        );
        for cells in [
            "<td>x</td>".repeat(29),
            format!("<td colspan=\"20\">x</td>{}", "<td>x</td>".repeat(9)),
            "<td colspan=\"29\">x</td>".into(),
        ] {
            let found = wrong_with(design(kind, &table(cells)));
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(
                found[0].starts_with("2: ") && found[0].contains("29 columns"),
                "{found:?}"
            );
        }
    }
}

#[test]
fn a_list_can_stand_anywhere_too() {
    let html = "<p>First {{ link }}</p><ul style=\"position: absolute; left: 100mm; top: 200mm; \
                width: 60mm\"><li>Point</li><li>Other</li></ul>\
                <ol style=\"float: right; width: 40mm\"><li>One</li></ol><p>Beside</p>";
    let found = places(&made(&design(Pdf, html)).data, 1);
    let (x, y) = place_of(&found, "Point");
    assert!(x > 100.0 * MM && x < 115.0 * MM, "{found:?}");
    assert!(y > 200.0 * MM && y < 206.0 * MM, "{found:?}");
    assert!(place_of(&found, "Other").1 > y, "{found:?}");
    let (beside, one) = (place_of(&found, "Beside"), place_of(&found, "One"));
    assert!(
        one.0 > 150.0 * MM && (one.1 - beside.1).abs() < 20.0,
        "{found:?}"
    );
    let word = Office::of(&made(&design(Docx, html)).data);
    let place = format!(
        "<wp:posOffset>{}</wp:posOffset>",
        (100.0 * MM * 12_700.0).round()
    );
    let shown = word.part("word/document.xml");
    assert!(shown.contains(&place), "{place} is not in {shown}");
}

/// Somebody could write a file that takes forever.
#[test]
fn a_design_takes_no_long_time() {
    let deep = |open: &str, close: &str| {
        let (open, close) = (open.repeat(50), close.repeat(50));
        format!("<p>{{{{ link }}}}</p>{open}<p>x</p>{close}")
    };
    let table = "<table><tr><td>";
    for html in [
        deep("<div style=\"float: left\">", "</div>"),
        deep("<div style=\"border: 1pt solid #000\">", "</div>"),
        deep("<div style=\"display: flex\"><div>", "</div></div>"),
        deep(table, "</td></tr></table>"),
        format!("{{{{ link }}}}<ul>{}</ul>", "<li>x</li>".repeat(4000)),
        format!(
            "{{{{ link }}}}<table>{}</table>",
            "<tr><td>x</td></tr>".repeat(3000)
        ),
        format!("{{{{ link }}}} {}", "x".repeat(200_000)),
        format!("{{{{ link }}}} {}", "x ".repeat(100_000)),
    ] {
        for kind in [Docx, Xlsx, Pptx, Pdf, Html, Svg] {
            let start = std::time::Instant::now();
            let ready = Ready::of(design(kind, &html), &Files::new(), &acme());
            if ready.is_ok() {
                made(&design(kind, &html));
            }
            let took = start.elapsed();
            let begins: String = html.chars().take(80).collect();
            assert!(took.as_secs() < 8, "{kind:?} took {took:?}: {begins}");
        }
    }
}

// ---- files that somebody made ----

const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELATIONS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const RELATED: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const EXCEL: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const SLIDES: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// `(id, kind, target)`; an address on the web is elsewhere.
fn relations(all: &[(&str, &str, &str)]) -> String {
    let all = all.iter().map(|(id, kind, target)| {
        let elsewhere = ["hyperlink", "attachedTemplate", "externalLinkPath"].contains(kind)
            || target.starts_with("http");
        let mode = if elsewhere {
            " TargetMode=\"External\""
        } else {
            ""
        };
        format!("<Relationship Id=\"{id}\" Type=\"{RELATED}/{kind}\" Target=\"{target}\"{mode}/>")
    });
    format!(
        "<Relationships xmlns=\"{RELATIONS}\">{}</Relationships>",
        all.collect::<String>()
    )
}

/// An office file with these parts, of which the first one is the main one.
fn office(parts: &[(&str, &str)]) -> Vec<u8> {
    let types = format!(
        "<Types xmlns=\"{TYPES}\"><Default Extension=\"rels\" ContentType=\"r\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Default Extension=\"PNG\" ContentType=\"image/png\"/>\
         <Default Extension=\"bin\" ContentType=\"x\"/></Types>"
    );
    let main = relations(&[("rId1", "officeDocument", parts[0].0)]);
    let mut all = vec![
        ("[Content_Types].xml", types.as_str()),
        ("_rels/.rels", &main),
    ];
    // Those that a test brings itself are taken.
    all.retain(|(name, _)| parts.iter().all(|(own, _)| own != name));
    all.extend(parts);
    packed(&all)
}

fn word_with(body: &str, more: &[(&str, &str)]) -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<w:document xmlns:w=\"{WORD}\" \
         xmlns:r=\"{RELATED}\"><w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    let mut parts = vec![("word/document.xml", document.as_str())];
    parts.extend(more);
    office(&parts)
}

/// An attachment that is such a file.
fn own(name: &str, data: Vec<u8>) -> (Attachment, Files) {
    let path = format!("attachments/{name}");
    let a = Attachment {
        file: path.clone(),
        name: "Rules".into(),
        ..attachment(Own)
    };
    (a, [(path.clone(), file(&path, data))].into())
}

fn made_of(name: &str, data: Vec<u8>) -> Made {
    let (a, files) = own(name, data);
    assert_eq!(
        attachments::check(std::slice::from_ref(&a), Some(&files)),
        []
    );
    made_for(&a, &files, &acme())
}

fn tells(name: &str, data: &[u8]) -> (bool, bool, bool) {
    let tells = attachments::look_into(name, data).unwrap();
    (tells.opened, tells.link, tells.code)
}

#[test]
fn placeholders_in_a_word_file_are_filled_in() {
    let body = "<w:p><w:r><w:t>Dear {{ first</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>_na</w:t>\
                </w:r><w:r><w:t xml:space=\"preserve\">me}}, a &amp; b </w:t></w:r></w:p>\
                <w:p><w:hyperlink r:id=\"rId7\"><w:r><w:t>Open</w:t></w:r></w:hyperlink></w:p>\
                <w:p><w:r><w:rPr><w:i/></w:rPr><w:t>Scan {{qrcode}} now</w:t></w:r></w:p>\
                <w:p><w:r><w:t>{</w:t></w:r><w:r><w:t>{ link }</w:t></w:r><w:r><w:t>}</w:t></w:r>\
                <w:r><w:t/></w:r></w:p>";
    let header = format!(
        "<w:hdr xmlns:w=\"{WORD}\"><w:p><w:r><w:t>For {{{{ last_name }}}}</w:t></w:r></w:p></w:hdr>"
    );
    let needs = relations(&[
        (
            "rId7",
            "hyperlink",
            "file:///C:\\Users\\x\\%7B%7b%20link%20%7d%7D",
        ),
        ("rId8", "header", "header1.xml"),
        ("rId9", "image", "media/image1.PNG"),
        ("rId10", "hyperlink", "https://example.com/a"),
    ]);
    let settings = format!(
        "<w:settings xmlns:w=\"{WORD}\" xmlns:r=\"{RELATED}\"><w:zoom w:percent=\"90\"/>\
         <w:attachedTemplate r:id=\"rId1\"/></w:settings>"
    );
    let template = relations(&[("rId1", "attachedTemplate", "file:///C:\\x\\Letter.dotm")]);
    let data = word_with(
        body,
        &[
            ("word/_rels/document.xml.rels", &needs),
            ("word/header1.xml", &header),
            ("word/media/image1.PNG", "a picture"),
            ("word/settings.xml", &settings),
            ("word/_rels/settings.xml.rels", &template),
        ],
    );
    assert_eq!(tells("a.docx", &data), (true, true, true));
    let file = made_of("7.docx", data);
    assert_eq!(file.name, "Rules.docx");
    let word = Office::of(&file.data);
    let text = word.text("word/document.xml");
    let expected = format!("Dear Żaneta, a & b \nOpen\nScan  now\n{LINK}\n");
    assert_eq!(text.trim_start_matches('\n'), expected);
    assert_eq!(word.text("word/header1.xml"), "For O'Neil <x>/y\n");
    // A template on somebody's computer is of no use for anybody else.
    assert_eq!(word.elsewhere(), ["https://example.com/a", LINK, PICTURE]);
    assert!(!word.part("word/settings.xml").contains("attachedTemplate"));
    assert_eq!(word.parts["word/media/image1.PNG"], b"a picture");
    let codes = word.parts.values().filter(|d| d.starts_with(b"\x89PNG"));
    assert_eq!(
        codes.map(|d| squares(d)).collect::<Vec<_>>(),
        [squares(&code::png(CODE))]
    );
    // What stands around the code still looks as before.
    let document = word.part("word/document.xml");
    assert_eq!(
        document.matches("<w:rPr><w:i/></w:rPr>").count(),
        2,
        "{document}"
    );
    assert!(!document.contains("{{"), "{document}");
    let kept = "<w:t xml:space=\"preserve\">Scan </w:t>";
    assert!(document.contains(kept), "{document}");
}

/// A workbook with two sheets, of which people see the second one first.
fn workbook(sheet: &str, more: &[(&str, &str)]) -> Vec<u8> {
    let book = format!(
        "<workbook xmlns=\"{EXCEL}\" xmlns:r=\"{RELATED}\"><bookViews><workbookView \
         activeTab=\"1\"/></bookViews><sheets><sheet name=\"A\" sheetId=\"1\" r:id=\"rId1\"/>\
         <sheet name=\"B\" sheetId=\"2\" r:id=\"rId2\"/></sheets></workbook>"
    );
    let needs = relations(&[
        ("rId1", "worksheet", "worksheets/sheet1.xml"),
        ("rId2", "worksheet", "/xl/worksheets/sheet2.xml"),
        ("rId3", "sharedStrings", "sharedStrings.xml"),
    ]);
    let texts = format!(
        "<sst xmlns=\"{EXCEL}\"><si><t>Hello</t></si><si><r><t>For {{{{ last</t></r><r>\
         <t>_name }}}}</t></r></si></sst>"
    );
    let sheet = format!("<worksheet xmlns=\"{EXCEL}\" xmlns:r=\"{RELATED}\">{sheet}</worksheet>");
    let first = format!("<worksheet xmlns=\"{EXCEL}\"><sheetData/></worksheet>");
    let mut parts = vec![
        ("xl/workbook.xml", book.as_str()),
        ("xl/_rels/workbook.xml.rels", &needs),
        ("xl/sharedStrings.xml", &texts),
        ("xl/worksheets/sheet1.xml", &first),
        ("xl/worksheets/sheet2.xml", &sheet),
    ];
    parts.extend(more);
    office(&parts)
}

#[test]
fn a_workbook_tells_when_its_first_sheet_is_shown() {
    let sheet = "<sheetData/><hyperlinks><hyperlink ref=\"A1\" r:id=\"rId1\"/></hyperlinks>\
                 <pageMargins/><tableParts count=\"0\"/><extLst/>";
    let needs = relations(&[("rId1", "hyperlink", "https://{{ link }}")]);
    let data = workbook(sheet, &[("xl/worksheets/_rels/sheet2.xml.rels", &needs)]);
    assert_eq!(tells("a.xlsx", &data), (true, true, false));
    let excel = Office::of(&made_of("7.xlsx", data).data);
    assert_eq!(excel.elsewhere(), [LINK, PICTURE]);
    assert!(
        excel
            .text("xl/sharedStrings.xml")
            .contains("For O'Neil <x>/y")
    );
    // Excel repairs a file in which something stands at another place.
    let shown = excel.part("xl/worksheets/sheet2.xml");
    let at = |what: &str| {
        shown
            .find(what)
            .unwrap_or_else(|| panic!("{what}: {shown}"))
    };
    assert!(at("<pageMargins") < at("<drawing ") && at("<drawing ") < at("<tableParts"));
    assert!(!excel.part("xl/worksheets/sheet1.xml").contains("drawing"));
}

#[test]
fn a_sheet_keeps_its_drawings() {
    let drawing = "<xdr:wsDr xmlns:xdr=\"x\"><xdr:absoluteAnchor/></xdr:wsDr>";
    let needs = relations(&[("rId4", "drawing", "../drawings/drawing7.xml")]);
    let data = workbook(
        "<sheetData/><drawing r:id=\"rId4\"/>",
        &[
            ("xl/worksheets/_rels/sheet2.xml.rels", &needs),
            ("xl/drawings/drawing7.xml", drawing),
        ],
    );
    let excel = Office::of(&made_of("7.xlsx", data).data);
    assert_eq!(excel.elsewhere(), [PICTURE]);
    let shown = excel.part("xl/drawings/drawing7.xml");
    assert!(
        shown.contains("<xdr:absoluteAnchor/>") && shown.contains("r:link="),
        "{shown}"
    );
    let sheet = excel.part("xl/worksheets/sheet2.xml");
    assert_eq!(sheet.matches("<drawing").count(), 1, "{sheet}");
}

fn slides(text: &str) -> Vec<u8> {
    let names = format!("xmlns:p=\"{SLIDES}\" xmlns:a=\"{DRAWING}\" xmlns:r=\"{RELATED}\"");
    let show = format!(
        "<p:presentation {names}><p:sldIdLst><p:sldId id=\"256\" r:id=\"rId5\"/>\
         <p:sldId id=\"257\" r:id=\"rId4\"/></p:sldIdLst></p:presentation>"
    );
    let slide = |text: &str| {
        format!(
            "<p:sld {names}><p:cSld><p:spTree><p:nvGrpSpPr/><p:grpSpPr/><p:sp><p:txBody><a:p>\
             <a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"
        )
    };
    let needs = relations(&[
        ("rId4", "slide", "slides/slide1.xml"),
        ("rId5", "slide", "slides/slide2.xml"),
    ]);
    office(&[
        ("ppt/presentation.xml", &show),
        ("ppt/_rels/presentation.xml.rels", &needs),
        ("ppt/slides/slide1.xml", &slide("Last")),
        ("ppt/slides/slide2.xml", &slide(text)),
    ])
}

#[test]
fn a_presentation_tells_when_its_first_slide_is_shown() {
    let data = slides("Hello {{ first_name }}");
    assert_eq!(tells("a.pptx", &data), (true, false, false));
    let show = Office::of(&made_of("7.pptx", data).data);
    assert_eq!(show.elsewhere(), [PICTURE]);
    assert_eq!(show.text("ppt/slides/slide2.xml"), "Hello Żaneta\n");
    assert!(show.part("ppt/slides/slide2.xml").contains("r:link="));
    assert!(!show.part("ppt/slides/slide1.xml").contains("r:link="));
}

/// A PDF whose page has annotations with these actions.
fn pdf_with(actions: Vec<lopdf::Dictionary>) -> Vec<u8> {
    use lopdf::{Object, dictionary};
    let mut pdf = lopdf::Document::with_version("1.5");
    let pages = pdf.new_object_id();
    let links = actions.into_iter().map(|action| {
        let link = dictionary! {"Type" => "Annot", "Subtype" => "Link", "A" => action};
        Object::Dictionary(link)
    });
    let page = dictionary! {
        "Type" => "Page", "Parent" => pages, "Annots" => links.collect::<Vec<_>>(),
        "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
    };
    let page = pdf.add_object(page);
    let tree = dictionary! {"Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1};
    pdf.objects.insert(pages, tree.into());
    let root = pdf.add_object(dictionary! {"Type" => "Catalog", "Pages" => pages});
    pdf.trailer.set("Root", root);
    let mut data = Vec::new();
    pdf.save_to(&mut data).unwrap();
    data
}

fn leads(address: &str) -> lopdf::Dictionary {
    lopdf::dictionary! {"S" => "URI", "URI" => lopdf::Object::string_literal(address)}
}

#[test]
fn links_in_a_pdf_lead_to_the_pages() {
    let data = pdf_with(vec![
        leads("file:///C:/Users/x/%7B%7B%20link%20%7D%7D"),
        leads("https://example.com/"),
        leads("http://{{link}}"),
    ]);
    assert_eq!(tells("a.PDF", &data), (false, true, false));
    let file = made_of("7.pdf", data);
    assert_eq!(file.name, "Rules.pdf");
    let text = String::from_utf8_lossy(&file.data);
    assert_eq!(text.matches(LINK).count(), 2, "{text}");
    assert_eq!(text.matches("https://example.com/").count(), 1);
}

#[test]
fn a_web_page_somebody_made_is_filled_in() {
    let page = "<html><body><p>Hi {{ first_name }} of {{ company.name }}</p>\
                <a href=\"{{ link }}\">Open</a><img src=\"{{ qrcode }}\"></body></html>";
    assert_eq!(tells("a.html", page.as_bytes()), (true, true, true));
    let file = made_of("7.htm", page.into());
    assert_eq!(file.name, "Rules.htm");
    let text = String::from_utf8(file.data).unwrap();
    assert!(text.contains("<p>Hi Żaneta of Acme</p>"), "{text}");
    assert!(
        text.contains(&format!("<a href=\"{LINK}\">Open</a>")),
        "{text}"
    );
    assert!(text.contains("<img src=\"data:image/png;base64,"), "{text}");
    assert!(text.contains(PICTURE), "{text}");
}

#[test]
fn a_drawing_somebody_made_is_filled_in() {
    let drawing = "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"><text>Hi \
                   {{ first_name }}</text><a href=\"{{ link }}\"><text>Open</text></a>\
                   <image href=\"{{ qrcode }}\" width=\"9\" height=\"9\"/></svg>\n";
    assert_eq!(tells("a.svg", drawing.as_bytes()), (true, true, true));
    let text = String::from_utf8(made_of("7.svg", drawing.into()).data).unwrap();
    assert!(text.contains("<text>Hi Żaneta</text>"), "{text}");
    assert!(text.contains(&format!("<a href=\"{LINK}\">")), "{text}");
    assert!(
        text.contains("<image href=\"data:image/png;base64,"),
        "{text}"
    );
    assert!(
        text.trim_end().ends_with("/></svg>") && text.contains(PICTURE),
        "{text}"
    );
}

#[test]
fn files_that_do_more_are_refused() {
    let word = |more: &[(&str, &str)]| word_with("<w:p/>", more);
    let body = |body: &str| word_with(body, &[]);
    let needs = |kind: &str, target: &str| {
        let all = relations(&[("rId1", kind, target)]);
        word(&[("word/_rels/document.xml.rels", &all)])
    };
    let old = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1 and more".to_vec();
    let macros = format!(
        "<Types xmlns=\"{TYPES}\"><Override PartName=\"/word/document.xml\" \
         ContentType=\"application/vnd.ms-word.document.macroEnabled.main+xml\"/></Types>"
    );
    let strict = "http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument";
    let strict = relations(&[]).replace(
        "</Rel",
        &format!("<Relationship Id=\"a\" Type=\"{strict}\" Target=\"word/document.xml\"/></Rel"),
    );
    let script = |s: &str| {
        leads("{{ link }}")
            .iter()
            .next()
            .map(|_| {
                lopdf::dictionary! {"S" => s, "JS" => lopdf::Object::string_literal("x")}
            })
            .unwrap()
    };
    let svg = |inner: &str| {
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{inner}</svg>").into_bytes()
    };
    let html = |inner: &str| format!("<a href=\"{{{{ link }}}}\">x</a>{inner}").into_bytes();
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("a.exe", b"MZ".to_vec(), "Word, Excel"),
        ("a.docm", word(&[]), "macros"),
        ("a.docx", old, "password"),
        ("a.docx", b"PK\x03\x04 broken".to_vec(), "Word"),
        ("a.docx", slides("x"), "no Word file"),
        ("a.xlsx", word(&[]), "no Excel file"),
        ("a.pptx", word(&[]), "no PowerPoint file"),
        ("a.docx", word(&[("word/vbaProject.bin", "x")]), "macros"),
        (
            "a.docx",
            word(&[("[Content_Types].xml", &macros)]),
            "macros",
        ),
        ("a.docx", word(&[("_rels/.rels", &strict)]), "Strict"),
        (
            "a.docx",
            word(&[("word/activeX/activeX1.xml", "<a/>")]),
            "ActiveX",
        ),
        (
            "a.docx",
            word(&[("word/embeddings/oleObject1.bin", "x")]),
            "another program",
        ),
        (
            "a.docx",
            needs("image", "https://a.example/a.png"),
            "a.example",
        ),
        (
            "a.docx",
            needs("hyperlink", "file://server/a"),
            "file://server/a",
        ),
        ("a.docx", needs("hyperlink", "\\\\server\\a"), "server"),
        ("a.docx", needs("frame", "https://a.example/"), "a.example"),
        (
            "a.docx",
            body("<w:p><w:r><w:instrText> DDEAUTO x</w:instrText></w:r></w:p>"),
            "DDEAUTO",
        ),
        (
            "a.docx",
            body("<w:p><w:fldSimple w:instr=\" INCLUDETEXT x\"/></w:p>"),
            "INCLUDETEXT",
        ),
        (
            "a.docx",
            body("<w:p><w:r><w:t>{{ nope }}</w:t></w:r></w:p>"),
            "“nope” is not known",
        ),
        (
            "a.docx",
            body("<w:p><w:r><w:t>{{ company.logo }}</w:t></w:r></w:p>"),
            "company.logo",
        ),
        (
            "a.xlsx",
            workbook("", &[("xl/externalLinks/externalLink1.xml", "<a/>")]),
            "workbook",
        ),
        (
            "a.xlsx",
            workbook("", &[("xl/connections.xml", "<a/>")]),
            "data from elsewhere",
        ),
        (
            "a.xlsx",
            workbook("<f>_xlfn.WEBSERVICE(\"x\")</f>", &[]),
            "WEBSERVICE",
        ),
        ("a.pptx", slides("{{ qrcode }}"), "QR code"),
        ("a.pdf", b"%PDF-1.4 broken".to_vec(), "PDF"),
        (
            "a.pdf",
            pdf_with(vec![leads("https://example.com")]),
            "{{ link }}",
        ),
        (
            "a.pdf",
            pdf_with(vec![leads("{{ link }}"), script("JavaScript")]),
            "JavaScript",
        ),
        (
            "a.pdf",
            pdf_with(vec![leads("{{ link }}"), script("Launch")]),
            "Launch",
        ),
        ("a.html", html("<script>x()</script>"), "cript"),
        ("a.html", html("<p onclick=\"x()\">x</p>"), "onclick"),
        (
            "a.html",
            html("<form action=\"https://a.example\"><input name=\"a\"></form>"),
            "form",
        ),
        (
            "a.html",
            html("<img src=\"https://a.example/a.png\">"),
            "a.example",
        ),
        ("a.html", html("<img src=\"a.png\">"), "a.png"),
        ("a.svg", b"<html></html>".to_vec(), "drawing"),
        ("a.svg", svg("<script>x()</script>"), "script"),
        ("a.svg", svg("<g onload=\"x()\"/>"), "onload"),
        ("a.svg", svg("<a href=\"javascript:x()\"/>"), "script"),
        ("a.svg", svg("<foreignObject/>"), "foreignObject"),
        (
            "a.svg",
            svg("<image href=\"https://a.example/a.png\"/>"),
            "a.example",
        ),
        (
            "a.svg",
            svg("<style>@import 'https://a.example/a.css';</style>"),
            "a.example",
        ),
        (
            "a.svg",
            svg("<text>{{ nope }}</text>"),
            "“nope” is not known",
        ),
        ("a.svg", svg("<text>{{ qrcode }}</text>"), "qrcode"),
    ];
    for (name, data, text) in cases {
        let found = attachments::look_into(name, &data);
        let found = found
            .map(|t| (t.opened, t.link))
            .map_err(|e| e.message().to_string());
        let said = found.clone().err().unwrap_or_default();
        assert!(said.contains(text), "{name} {text}: {found:?}");
    }
}

/// The needs of the document of Word with this kind, in a folder where nobody expects it.
fn needing(kind: &str) -> Vec<u8> {
    let needs = relations(&[("rId1", kind, "other/part.xml")]);
    word_with(
        "<w:p/>",
        &[
            ("word/_rels/document.xml.rels", &needs),
            ("word/other/part.xml", "<a/>"),
        ],
    )
}

fn packed_with(name: &str, data: &[u8]) -> Vec<u8> {
    let mut parts = unpacked(&word_with("<w:p/>", &[]));
    parts.insert(name.into(), data.into());
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn drawing(inner: &str) -> Vec<u8> {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{inner}</svg>").into_bytes()
}

fn page(inner: &str) -> Vec<u8> {
    format!("<a href=\"{{{{ link }}}}\">x</a>{inner}").into_bytes()
}

#[test]
fn files_cannot_hide_what_they_do() {
    let word = |body: &str| word_with(body, &[]);
    let field = |text: &str| {
        word(&format!(
            "<w:p><w:r><w:instrText>{text}</w:instrText></w:r></w:p>"
        ))
    };
    let formula = |text: &str| workbook(&format!("<f>{text}</f>"), &[]);
    let x = "xmlns:x=\"http://www.w3.org/1999/xhtml\"";
    let macros = word_with("<w:p/>", &[("word/vbaProject.bin", "x")]);
    let harmless = word("<w:p/>");
    // One in another one, and so on.
    let deep = (0..5).fold(harmless, |inner, _| {
        packed_with("word/embeddings/a.docx", &inner)
    });
    let types = format!(
        "<Types xmlns=\"{TYPES}\"><Override PartName=\"/word/other.xml\" \
         ContentType=\"application/vnd.ms-office.vba&#80;roject\"/></Types>"
    );
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        // What a part is does not depend on its name.
        ("a.docx", needing("vbaProject"), "macros"),
        ("a.docx", needing("oleObject"), "another program"),
        ("a.docx", needing("control"), "ActiveX"),
        ("a.docx", needing("aFChunk"), "another program"),
        ("a.docx", needing("webextensiontaskpanes"), "add-in"),
        ("a.docx", needing("externalLink"), "another workbook"),
        ("a.docx", needing("connections"), "data from elsewhere"),
        (
            "a.docx",
            word_with("<w:p/>", &[("[Content_Types].xml", &types)]),
            "macros",
        ),
        (
            "a.docx",
            packed_with("word/other/a.bin", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"),
            "another program",
        ),
        (
            "a.docx",
            packed_with("word/embeddings/a.docx", &macros),
            "macros",
        ),
        ("a.docx", packed_with("word/media/a.png", &macros), "macros"),
        (
            "a.docx",
            packed_with("word/embeddings/a.docx", &packed(&[("a.txt", "x")])),
            "another program",
        ),
        ("a.docx", deep, "in it"),
        // Letters that are written in another way.
        (
            "a.docx",
            field("INCLUDE&#80;ICTURE \"https://a.example/a.png\""),
            "INCLUDEPICTURE",
        ),
        ("a.docx", field("<![CDATA[DDEAUTO cmd]]>"), "DDEAUTO"),
        ("a.docx", field("DDE<w:x/>AUTO cmd"), "DDEAUTO"),
        (
            "a.xlsx",
            formula("_xlfn.WEBSE&#82;VICE(\"x\")"),
            "WEBSERVICE",
        ),
        (
            "a.xlsx",
            formula("<![CDATA[_xlfn.WEBSERVICE(\"x\")]]>"),
            "WEBSERVICE",
        ),
        ("a.xlsx", formula("WEBSERVICE (\"x\")"), "WEBSERVICE"),
        ("a.xlsx", formula("cmd|'/c calc'!A0"), "DDE"),
        // Styles, and elements that are not of a drawing.
        (
            "a.svg",
            drawing("<style><![CDATA[@import url(https://a.example/a.css);]]></style>"),
            "a.example",
        ),
        (
            "a.svg",
            drawing("<style><g/>@import 'https://a.example/a.css';</style>"),
            "a.example",
        ),
        (
            "a.svg",
            drawing("<style>@im<!-- -->port 'https://a.example/a.css';</style>"),
            "a.example",
        ),
        (
            "a.svg",
            drawing("<style>g{fill:\\75rl(https://a.example/a.svg)}</style>"),
            "a.example",
        ),
        (
            "a.svg",
            drawing("<style>g{fill:image-set('https://a.example/a.png' 1x)}</style>"),
            "a.example",
        ),
        (
            "a.svg",
            drawing("<style>@import 'data:text/css,a';</style>"),
            "data:",
        ),
        (
            "a.svg",
            drawing("<g style=\"fill:u\\72l(https://a.example/a.svg)\"/>"),
            "a.example",
        ),
        (
            "a.svg",
            [
                b"<?xml-stylesheet href=\"https://a.example/a.css\"?>",
                &drawing("")[..],
            ]
            .concat(),
            "a.example",
        ),
        (
            "a.svg",
            drawing(&format!("<x:img {x} src=\"https://a.example/a.png\"/>")),
            "web page",
        ),
        (
            "a.svg",
            drawing(&format!(
                "<x:form {x}><x:input type=\"password\"/></x:form>"
            )),
            "web page",
        ),
        (
            "a.svg",
            drawing("<img xmlns=\"http://www.w3.org/1999/&#120;html\"/>"),
            "web page",
        ),
        (
            "a.svg",
            drawing("<a><animate attributeName=\"href\" values=\"#;javascript:alert(1)\"/></a>"),
            "href",
        ),
        (
            "a.svg",
            drawing("<a><set attributeName=\"xlink:href\" to=\"https://a.example\"/></a>"),
            "href",
        ),
        (
            "a.svg",
            drawing("<a href=\"#\" ping=\"https://a.example\"/>"),
            "ping",
        ),
        (
            "a.html",
            page(
                "<svg><a><animate attributeName=\"href\" values=\"#;javascript:alert(1)\"/></a></svg>",
            ),
            "href",
        ),
        (
            "a.html",
            page("<a href=\"#\" ping=\"https://a.example\">x</a>"),
            "ping",
        ),
        (
            "a.html",
            page("<meta http-equiv=\"Refresh\" content=\"0;url=https://a.example\">"),
            "a.example",
        ),
        // Links that open something else than a web page.
        (
            "a.html",
            page("<a href=\"file://a.example/share/x\">x</a>"),
            "file://a.example/share/x",
        ),
        (
            "a.html",
            page("<a href=\"ms-word:ofe|u|https://a.example/a.docm\">x</a>"),
            "ms-word:",
        ),
        (
            "a.html",
            page("<area href=\"\\\\a.example\\share\">"),
            "a.example",
        ),
        (
            "a.svg",
            drawing("<a href=\"search-ms:query=x\"/>"),
            "search-ms:",
        ),
        (
            "a.docx",
            field(" HYPERLINK \"\\\\\\\\a.example\\\\share\\\\x.exe\""),
            "a.example",
        ),
        ("a.docx", field(" HYPERLINK \"file:///c:/x.exe\""), "file:"),
        (
            "a.xlsx",
            formula("HYPERLINK(\"\\\\a.example\\x\",\"y\")"),
            "a.example",
        ),
    ];
    for (number, (name, data, text)) in cases.into_iter().enumerate() {
        let found = attachments::look_into(name, &data).map_err(|e| e.message().to_string());
        let said = found.clone().err().unwrap_or_default();
        assert!(said.contains(text), "{number} {name} {text}: {found:?}");
    }
}

/// What is said about a file, or "taken".
fn said(name: &str, data: &[u8]) -> String {
    match attachments::look_into(name, data) {
        Ok(_) => "taken".into(),
        Err(e) => e.message().to_string(),
    }
}

/// Every one of these files is refused, with a message that has this text.
fn all_refused(cases: Vec<(&str, Vec<u8>, &str)>) {
    let taken = cases.into_iter().enumerate();
    let wrong = taken.filter_map(|(number, (name, data, text))| {
        let said = said(name, &data);
        (!said.contains(text)).then(|| format!("{number} {name}, not “{text}”: {said}"))
    });
    let wrong: Vec<String> = wrong.collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn field(text: &str) -> Vec<u8> {
    let text = text.replace('"', "&quot;");
    word_with(
        &format!("<w:p><w:r><w:instrText>{text}</w:instrText></w:r></w:p>"),
        &[],
    )
}

fn formula(text: &str) -> Vec<u8> {
    workbook(&format!("<f>{}</f>", text.replace('&', "&amp;")), &[])
}

/// A file in another one goes out as it is, so nothing can be taken out of it.
#[test]
fn a_file_in_a_file_loads_nothing() {
    let with = |part: &str, kind: &str, target: &str| {
        let needs = relations(&[("rId1", kind, target)]);
        let needs_of = part.replace("word/", "word/_rels/") + ".rels";
        let settings = format!("<w:settings xmlns:w=\"{WORD}\"/>");
        let more = [
            ("word/settings.xml", settings.as_str()),
            (&needs_of, &needs),
        ];
        packed_with("word/embeddings/a.docx", &word_with("<w:p/>", &more))
    };
    let template = "https://a.example/a.dotm";
    all_refused(vec![
        (
            "a.docx",
            with("word/settings.xml", "attachedTemplate", template),
            "template",
        ),
        (
            "a.docx",
            with("word/document.xml", "hyperlink", "{{ link }}"),
            "only works in the file itself",
        ),
    ]);
    let harmless = with("word/document.xml", "hyperlink", "https://a.example");
    assert_eq!(said("a.docx", &harmless), "taken");
}

/// Office finds parts by what the file says about them, whatever their names look like.
#[test]
fn parts_are_looked_at_whatever_they_are_called() {
    let document = |body: &str| {
        format!("<w:document xmlns:w=\"{WORD}\"><w:body>{body}<w:sectPr/></w:body></w:document>")
    };
    let field = document("<w:p><w:r><w:instrText>DDEAUTO x</w:instrText></w:r></w:p>");
    let needs = relations(&[("rId1", "frame", "https://a.example/")]);
    let wide = |text: &str, order: fn(u16) -> [u8; 2]| -> Vec<u8> {
        text.encode_utf16().flat_map(order).collect()
    };
    let marked = format!("\u{feff}{field}");
    let other_letters = format!("<?xml version=\"1.0\" encoding=\"utf-7\"?>{field}");
    let plain = document("<w:p/>");
    all_refused(vec![
        (
            "a.docx",
            office(&[("word/document.XML", &field)]),
            "DDEAUTO",
        ),
        (
            "a.docx",
            office(&[("word/document.dat", &field)]),
            "DDEAUTO",
        ),
        (
            "a.docx",
            word_with("<w:p/>", &[("word/footnotes", &field)]),
            "DDEAUTO",
        ),
        (
            "a.docx",
            word_with("<w:p/>", &[("word/_rels/settings.xml.RELS", &needs)]),
            "a.example",
        ),
        (
            "a.docx",
            word_with("<w:p/>", &[("word/_rels/settings.xml.%72els", &needs)]),
            "a.example",
        ),
        // Two names that are the same for Office.
        (
            "a.docx",
            office(&[("word/document.xml", &plain), ("word/Document.xml", &plain)]),
            "twice",
        ),
        // Other letters.
        (
            "a.docx",
            packed_with("word/other.dat", &wide(&marked, u16::to_le_bytes)),
            "DDEAUTO",
        ),
        (
            "a.docx",
            packed_with("word/other.xml", &wide(&marked, u16::to_be_bytes)),
            "DDEAUTO",
        ),
        (
            "a.docx",
            packed_with("word/other.dat", &wide(&field, u16::to_le_bytes)),
            "DDEAUTO",
        ),
        (
            "a.docx",
            packed_with("word/other.dat", &wide(&field, u16::to_be_bytes)),
            "DDEAUTO",
        ),
        (
            "a.docx",
            packed_with("word/document.xml", &wide(&plain, u16::to_le_bytes)),
            "no Word file",
        ),
        (
            "a.docx",
            word_with("<w:p/>", &[("word/other.xml", &other_letters)]),
            "cannot read the letters",
        ),
    ]);
    // Programs that work with Excel keep things like these, and pictures can begin like this.
    for harmless in [
        wide(
            "<?xml version=\"1.0\" encoding=\"utf-16\"?><a b=\"1\"/>",
            u16::to_le_bytes,
        ),
        wide("<no XML", u16::to_le_bytes),
        b"\xff\xfe\x01".to_vec(),
    ] {
        let file = packed_with("word/customProperty1.bin", &harmless);
        assert_eq!(said("a.docx", &file), "taken");
        let kept = unpacked(&made_of("7.docx", file).data);
        assert_eq!(kept["word/customProperty1.bin"], harmless);
    }
    // Placeholders are filled in there, too.
    let named = document("<w:p><w:r><w:t>Hi {{ first_name }}</w:t></w:r></w:p>");
    let done = made_of("7.docx", office(&[("word/document.dat", &named)]));
    let parts = unpacked(&done.data);
    let text = String::from_utf8_lossy(&parts["word/document.dat"]);
    assert!(text.contains("Hi Żaneta"), "{text}");
}

/// Office reads only the attributes without a prefix. One with a prefix in front of them must
/// not stand in for them.
#[test]
fn a_prefix_hides_nothing() {
    let relation = |attributes: &str| {
        let needs = format!(
            "<Relationships xmlns=\"{RELATIONS}\" xmlns:x=\"x\"><Relationship {attributes}/>\
             </Relationships>"
        );
        word_with("<w:p/>", &[("word/_rels/document.xml.rels", &needs)])
    };
    let types = format!(
        "<Types xmlns=\"{TYPES}\" xmlns:x=\"x\"><Override PartName=\"/word/other.xml\" \
         x:ContentType=\"a\" ContentType=\"application/vnd.ms-office.vbaProject\"/></Types>"
    );
    let picture = format!("Type=\"{RELATED}/image\" Target=\"https://a.example/a.png\"");
    all_refused(vec![
        (
            "a.docx",
            relation(&format!(
                "Id=\"a\" x:TargetMode=\"Internal\" TargetMode=\"External\" {picture}"
            )),
            "a.example",
        ),
        (
            "a.docx",
            relation(&format!(
                "Id=\"a\" x:Target=\"https://b.example\" TargetMode=\"External\" \
                 Type=\"{RELATED}/hyperlink\" Target=\"file://a.example/x\""
            )),
            "a.example",
        ),
        (
            "a.docx",
            relation(&format!(
                "Id=\"a\" x:Type=\"{RELATED}/hyperlink\" TargetMode=\"External\" {picture}"
            )),
            "a.example",
        ),
        // Without a mode, or with one that does not exist.
        (
            "a.docx",
            relation(&format!("Id=\"a\" {picture}")),
            "a.example",
        ),
        (
            "a.docx",
            relation(&format!("Id=\"a\" TargetMode=\"External \" {picture}")),
            "a.example",
        ),
        (
            "a.docx",
            word_with("<w:p/>", &[("[Content_Types].xml", &types)]),
            "macros",
        ),
        (
            "a.docx",
            word_with(
                "<w:p><w:fldSimple x:instr=\"PAGE\" w:instr=\"DDEAUTO cmd\"/></w:p>",
                &[],
            ),
            "DDEAUTO",
        ),
    ]);
}

/// A name ends where Word ends it, not only at a blank.
#[test]
fn fields_are_read_as_word_reads_them() {
    let pieces = |pieces: &[&str]| {
        let all = pieces.iter().map(|piece| match *piece {
            "{" => "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>".into(),
            "|" => "<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>".into(),
            "}" => "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>".into(),
            "/" => "</w:p><w:p>".into(),
            text => format!("<w:r><w:instrText>{text}</w:instrText></w:r>"),
        });
        word_with(&format!("<w:p>{}</w:p>", all.collect::<String>()), &[])
    };
    all_refused(vec![
        ("a.docx", field("DDEAUTO\"cmd\" \"/c calc\""), "DDEAUTO"),
        ("a.docx", field("DDEAUTO\u{201c}cmd\u{201d}"), "DDEAUTO"),
        (
            "a.docx",
            field("INCLUDEPICTURE\\d \"https://a.example/a.png\""),
            "INCLUDEPICTURE",
        ),
        (
            "a.docx",
            field("HYPERLINK \\n\"file://a.example/x\""),
            "a.example",
        ),
        (
            "a.docx",
            field("HYPERLINK\\o\"x\"\"file://a.example/x\""),
            "a.example",
        ),
        // A field can have others in it, and go on in the next line.
        (
            "a.docx",
            pieces(&["{", "DATA", "{", "SET a b", "}", "BASE x", "}"]),
            "DATABASE",
        ),
        (
            "a.docx",
            pieces(&["{", " HYPERLINK ", "/", "\"file://a.example/x\"", "}"]),
            "a.example",
        ),
        (
            "a.docx",
            pieces(&[
                "{",
                "HYPERLINK ",
                "{",
                "QUOTE \"file://a.example\"",
                "}",
                "}",
            ]),
            "A link in this file",
        ),
    ]);
    for harmless in [
        field("HYPERLINK \"https://a.example\" \\o \"Link\""),
        field("HYPERLINK \"https://a.example\" \\o \"Open the link here\" \\t \"_blank\""),
        field("TOC \\o \"1-3\" \\h \\z \\u"),
        field("PAGEREF _Toc1 \\h"),
        field("DATE \\@ \"d MMMM yyyy\""),
        pieces(&["{", "IF ", "{", "PAGE", "|", "}", " = 1 \"a\" \"b\"", "}"]),
    ] {
        assert_eq!(said("a.docx", &harmless), "taken");
    }
}

/// Word still shows the drawings of its old versions, and writes to databases.
#[test]
fn old_drawings_and_letters_for_many_load_nothing() {
    let old = "xmlns:v=\"urn:schemas-microsoft-com:vml\"";
    let shape = |inner: &str| word_with(&format!("<w:p><w:pict {old}>{inner}</w:pict></w:p>"), &[]);
    let merge = format!(
        "<w:settings xmlns:w=\"{WORD}\"><w:mailMerge><w:connectString w:val=\"Data \
         Source=\\\\a.example\\x.mdb\"/></w:mailMerge></w:settings>"
    );
    all_refused(vec![
        (
            "a.docx",
            shape("<v:shape href=\"file://a.example/x\"/>"),
            "a.example",
        ),
        (
            "a.docx",
            shape("<v:shape><v:imagedata src=\"https://a.example/a.png\"/></v:shape>"),
            "a.example",
        ),
        (
            "a.docx",
            shape("<v:rect><v:fill src=\"\\\\a.example\\a.png\"/></v:rect>"),
            "a.example",
        ),
        (
            "a.docx",
            // Another way to write the same name.
            word_with(
                "<w:p><y:shape xmlns:y=\"urn:schemas&#45;microsoft-com:vml\" \
                 href=\"file://a.example/x\"/></w:p>",
                &[],
            ),
            "a.example",
        ),
        (
            "a.docx",
            word_with("<w:p/>", &[("word/settings.xml", &merge)]),
            "mail merge",
        ),
    ]);
    let harmless = shape(
        "<v:shape href=\"https://a.example\"><v:fill src=\"\"/></v:shape>\
         <v:shape href=\"{{ link }}\"/>",
    );
    assert_eq!(tells("a.docx", &harmless), (true, true, false));
}

/// The rest of an address decides what opens, even when the placeholder stands in it.
#[test]
fn the_link_to_the_pages_is_a_whole_address() {
    let evil = "file://a.example/share/{{ link }}";
    let html = |text: &str| format!("<a href=\"{text}\">x</a>").into_bytes();
    all_refused(vec![
        (
            "a.svg",
            drawing(&format!("<a href=\"{evil}\"/>")),
            "a.example",
        ),
        (
            "a.docx",
            field(&format!("HYPERLINK \"{evil}\"")),
            "a.example",
        ),
        (
            "a.xlsx",
            formula(&format!("HYPERLINK(\"{evil}\")")),
            "a.example",
        ),
        // Nobody would replace this one.
        ("a.html", html("%7B%7B%20link%20%7D%7D"), "{{ link }}"),
        (
            "a.svg",
            drawing("<a href=\"{{ extra.office }}://a.example\"/>"),
            "a.example",
        ),
    ]);
    // Office and PDF programs put something in front of it themselves. All of it is replaced.
    let needs = relations(&[("rId1", "hyperlink", "file:///C:/x/%7B%7B%20link%20%7D%7D")]);
    let word = word_with("<w:p/>", &[("word/_rels/document.xml.rels", &needs)]);
    assert_eq!(tells("a.docx", &word), (true, true, false));
}

/// Next to a file on a computer lies whatever somebody put there.
#[test]
fn links_lead_to_the_web_or_into_the_file() {
    let program = "../../Windows/System32/calc.exe";
    let needs = relations(&[("rId1", "hyperlink", program)]);
    let html = |text: &str| page(&format!("<a href=\"{text}\">x</a>"));
    all_refused(vec![
        ("a.html", html(program), "calc.exe"),
        ("a.html", html("&#1;//a.example/x"), "a.example"),
        ("a.html", html("&#1;file://a.example/x"), "a.example"),
        ("a.html", html("\u{a0}#x"), "no address on the web"),
        ("a.svg", drawing("<a href=\"x.exe\"/>"), "x.exe"),
        (
            "a.docx",
            word_with("<w:p/>", &[("word/_rels/document.xml.rels", &needs)]),
            "calc.exe",
        ),
        ("a.docx", field("HYPERLINK \"x.exe\""), "x.exe"),
        ("a.xlsx", formula("HYPERLINK(\"x.exe\")"), "x.exe"),
        (
            "a.pdf",
            pdf_with(vec![leads("{{ link }}"), leads("x.exe")]),
            "x.exe",
        ),
    ]);
    for harmless in [
        "",
        " #top ",
        "\u{1}#top",
        "HTTPS://a.example",
        "tel:+48123",
        "ht\ntps://a.example",
    ] {
        assert_eq!(said("a.html", &html(harmless)), "taken", "{harmless:?}");
    }
}

/// Browsers understand more than `0;url=…`.
#[test]
fn a_page_goes_nowhere_by_itself() {
    let goes = |content: &str| {
        page(&format!(
            "<meta content=\"{content}\" http-equiv=\"refresh\">"
        ))
    };
    let elsewhere = [
        "0;https://a.example",
        "0 https://a.example",
        "0,https://a.example",
        "0;file://a.example/x",
        ".5 ; URL = 'https://a.example'",
        "0;url https://a.example",
        "0;//a.example",
    ];
    let cases = elsewhere.map(|content| ("a.html", goes(content), "a.example"));
    all_refused(cases.into());
    for harmless in ["5", "5;", " 0.5 ; ", "0;url=''"] {
        assert_eq!(said("a.html", &goes(harmless)), "taken", "{harmless:?}");
    }
}

/// What a formula puts together is only known when it opens.
#[test]
fn a_formula_says_where_it_leads() {
    let cases = [
        "HYPERLINK(\"fi\"&\"le://a.example/x\")",
        "HYPERLINK(\"\"&\"file://a.example/x\")",
        "HYPERLINK(B1,\"x\")",
        "HYPERLINK(IF(A1,\"https://a.example\",B1))",
        "HYPERLINK((\"file://a.example\"))",
        "IF(A1,HYPERLINK(\"https://a.example\"),HYPERLINK (C3))",
    ];
    let cases = cases.map(|text| ("a.xlsx", formula(text), "HYPERLINK"));
    all_refused(cases.into());
    for harmless in [
        "HYPERLINK(\"{{ link }}\",\"Open\")",
        "hyperlink ( \"https://a.example/?a=\"\"b\"\"\" , A1)",
        // The beginning decides what it opens.
        "HYPERLINK(\"https://a.example/\"&A1,\"x\")",
        "HYPERLINK(\"#'\"&A2&\"'!A1\",\"x\")",
        "HYPERLINK(\"mailto:\"&A1)",
        "IF(A1=\"HYPERLINK(B1)\",1)",
        "'HYPERLINK (x)'!A1",
    ] {
        assert_eq!(said("a.xlsx", &formula(harmless)), "taken", "{harmless}");
    }
}

/// A PDF with a link to the pages, and something else.
fn pdf_changed(change: impl FnOnce(&mut lopdf::Document)) -> Vec<u8> {
    let mut pdf = lopdf::Document::load_mem(&pdf_with(vec![leads("{{ link }}")])).unwrap();
    change(&mut pdf);
    let mut data = Vec::new();
    pdf.save_to(&mut data).unwrap();
    data
}

#[test]
fn a_pdf_opens_nothing_by_itself() {
    use lopdf::{Dictionary, Object, Stream, dictionary};
    let root = |key: &'static str, value: fn() -> Object| {
        pdf_changed(move |pdf| pdf.catalog_mut().unwrap().set(key, value()))
    };
    // The same, as an object of its own.
    let behind = |key: &'static str, value: fn() -> Object| {
        pdf_changed(move |pdf| {
            let id = pdf.add_object(value());
            pdf.catalog_mut().unwrap().set(key, id);
        })
    };
    let action = |action: Dictionary| pdf_with(vec![leads("{{ link }}"), action]);
    let object = |object: Object| {
        pdf_changed(|pdf| {
            pdf.add_object(object);
        })
    };
    let text = Object::string_literal;
    let web: fn() -> Object = || leads("https://a.example").into();
    let pages: fn() -> Object = || leads("{{ link }}").into();
    let events: fn() -> Object = || dictionary! {"WC" => leads("https://a.example")}.into();
    let later: fn() -> Object = || {
        let next = Object::Array(vec![leads("https://a.example").into()]);
        dictionary! {"S" => "GoTo", "D" => "x", "Next" => next}.into()
    };
    let base: fn() -> Object =
        || dictionary! {"Base" => Object::string_literal("file://a.example/")}.into();
    all_refused(vec![
        ("a.pdf", root("OpenAction", web), "by itself"),
        ("a.pdf", behind("OpenAction", web), "by itself"),
        ("a.pdf", root("OpenAction", pages), "by itself"),
        ("a.pdf", root("OpenAction", later), "by itself"),
        ("a.pdf", root("AA", events), "by itself"),
        ("a.pdf", behind("AA", events), "by itself"),
        ("a.pdf", root("URI", base), "a.example"),
        ("a.pdf", behind("URI", base), "a.example"),
        (
            "a.pdf",
            action(dictionary! {"S" => "Thread", "F" => text("x.pdf"), "D" => 1}),
            "Thread",
        ),
        ("a.pdf", action(dictionary! {"S" => "Sound"}), "Sound"),
        ("a.pdf", action(dictionary! {"S" => "Unknown"}), "Unknown"),
        (
            "a.pdf",
            action(dictionary! {"S" => "GoTo", "Next" => dictionary! {"S" => "Sound"}}),
            "Sound",
        ),
        (
            "a.pdf",
            object(Stream::new(dictionary! {"F" => text("\\\\a.example\\x")}, vec![]).into()),
            "another file",
        ),
        (
            "a.pdf",
            object(
                dictionary! {"Ref" => dictionary! {"F" => text("\\\\a.example\\x"), "Page" => 0}}
                    .into(),
            ),
            "another file",
        ),
        (
            "a.pdf",
            object(dictionary! {"F" => dictionary! {"UF" => text("x")}}.into()),
            "another file",
        ),
    ]);
    let harmless = pdf_changed(|pdf| {
        let first = *pdf.get_pages().values().next().unwrap();
        let shown = Object::Array(vec![first.into(), "Fit".into()]);
        let next = dictionary! {"S" => "Named", "N" => "NextPage"};
        pdf.add_object(dictionary! {"Type" => "Annot", "F" => 4, "A" => next});
        // An action has its kind in “S”, and so has a paragraph.
        pdf.add_object(dictionary! {"S" => "Sound", "A" => dictionary! {"O" => "Layout"}});
        let root = pdf.catalog_mut().unwrap();
        root.set("OpenAction", shown);
        root.set("URI", dictionary! {"Base" => text("https://a.example/")});
    });
    assert_eq!(tells("a.pdf", &harmless), (false, true, false));
    let goes = root("OpenAction", || {
        dictionary! {"S" => "GoTo", "D" => "x"}.into()
    });
    assert_eq!(said("a.pdf", &goes), "taken");
}

/// A PDF may write the name of an action as an object of its own.
#[test]
fn actions_of_a_pdf_are_found_behind_references() {
    use lopdf::{Object, dictionary};
    let with = |object: Object, action: fn(Object) -> lopdf::Dictionary| {
        let mut pdf = lopdf::Document::load_mem(&pdf_with(vec![leads("{{ link }}")])).unwrap();
        let first = pdf.add_object(object);
        // And that one can lead to another one.
        let second = pdf.add_object(Object::Reference(first));
        let link =
            dictionary! {"Type" => "Annot", "Subtype" => "Link", "A" => action(second.into())};
        pdf.add_object(link);
        let mut data = Vec::new();
        pdf.save_to(&mut data).unwrap();
        data
    };
    let kind = |name: &str| {
        with(
            Object::Name(name.into()),
            |name| dictionary! {"S" => name, "F" => "x"},
        )
    };
    for name in ["Launch", "GoToR", "SubmitForm"] {
        let found =
            attachments::look_into("a.pdf", &kind(name)).map_err(|e| e.message().to_string());
        assert!(
            found.clone().is_err_and(|said| said.contains(name)),
            "{name}: {found:?}"
        );
    }
    let to = |address: &str| {
        with(
            Object::string_literal(address),
            |address| dictionary! {"S" => "URI", "URI" => address},
        )
    };
    for address in [
        "file:///C:/Windows/System32/calc.exe",
        "\\\\a.example\\share",
        "javascript:x()",
    ] {
        let found =
            attachments::look_into("a.pdf", &to(address)).map_err(|e| e.message().to_string());
        assert!(
            found.clone().is_err_and(|said| said.contains(address)),
            "{address}: {found:?}"
        );
    }
    let done = made_of("7.pdf", to("https://{{ link }}")).data;
    assert_eq!(String::from_utf8_lossy(&done).matches(LINK).count(), 2);
}

/// What programs write into a file themselves is no reason to refuse it.
#[test]
fn harmless_files_are_taken() {
    let sheet = workbook(
        "<f>SUM(A1,1)</f><f>IF(A1=\"a|b\",1)</f><f>'a|b'!A1</f><f>HYPERLINK(\"https://a.example\")</f>",
        &[],
    );
    let field = |text: &str| {
        word_with(
            &format!("<w:p><w:r><w:instrText>{text}</w:instrText></w:r></w:p>"),
            &[],
        )
    };
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "a.docx",
            packed_with("word/embeddings/Microsoft_Excel_Worksheet.xlsx", &sheet),
        ),
        (
            "a.docx",
            field(" HYPERLINK \"https://a.example/x\" \\o \"tip\""),
        ),
        ("a.docx", field(" HYPERLINK \\l \"_Toc1\"")),
        ("a.docx", field(" HYPERLINK \"{{ link }}\"")),
        ("a.docx", field(" PAGE \\* MERGEFORMAT")),
        ("a.xlsx", sheet),
        (
            "a.svg",
            drawing(
                "<metadata><?xpacket begin=\"\"?><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"/>\
             </metadata><i:view xmlns:i=\"http://www.inkscape.org/namespaces/inkscape\"/>\
             <style><![CDATA[g{fill:url(#a);src:url(data:font/woff2;base64,AA)}]]></style>\
             <g style=\"fill:url(#a)\"><animate attributeName=\"x\" values=\"0;1\"/></g>\
             <a href=\"https://a.example\"/><a href=\"#a\"/><use href=\"#a\"/>\
             <image href=\"data:image/png;base64,AA\"/>",
            ),
        ),
        (
            "a.html",
            page(
                "<a href=\"mailto:a@a.example\">x</a><a href=\"#top\">x</a>\
             <meta http-equiv=\"X-UA-Compatible\" content=\"IE=edge\">",
            ),
        ),
    ];
    for (number, (name, data)) in cases.into_iter().enumerate() {
        let found = attachments::look_into(name, &data).map_err(|e| e.message().to_string());
        assert!(found.is_ok(), "{number} {name}: {found:?}");
    }
}

#[test]
fn a_qr_code_stands_only_in_the_text_of_word() {
    let picture = "<w:p><w:r><w:drawing><wp:docPr xmlns:wp=\"x\" id=\"1\" descr=\"{{ qrcode }}\"/>\
                   </w:drawing></w:r></w:p>";
    let text = "<w:p><w:r><w:t>{{ qrcode }}</w:t></w:r></w:p>";
    for body in [picture.to_string(), format!("{text}{picture}")] {
        let found = attachments::look_into("a.docx", &word_with(&body, &[]));
        let said = found.map_err(|e| e.message().to_string()).unwrap_err();
        assert!(said.contains("alternative text"), "{said}");
    }
}

/// The text becomes UTF-8, so the file must not say anything else.
#[test]
fn letters_stay_what_they_are() {
    let page = "<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; \
                charset=windows-1250\"></head><body>zażółć <a href=\"{{ link }}\">x</a></body></html>";
    let (old, _, _) = encoding_rs::WINDOWS_1250.encode(page);
    let done = made_of("7.html", old.into_owned()).data;
    // This says it for every browser, whatever else stands there.
    assert!(done.starts_with(b"\xef\xbb\xbf"), "{done:?}");
    assert!(String::from_utf8(done).unwrap().contains("zażółć"));

    let svg = |encoding: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"{encoding}\" standalone=\"no\"?>\
             <svg xmlns=\"http://www.w3.org/2000/svg\"><text>zażółć</text></svg>"
        )
    };
    let utf16 = svg("UTF-16");
    let utf16: Vec<u8> = [0xfeff]
        .into_iter()
        .chain(utf16.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let latin = svg("iso-8859-2");
    let (old, _, _) = encoding_rs::ISO_8859_2.encode(&latin);
    for data in [utf16, old.into_owned()] {
        let done = String::from_utf8(made_of("7.svg", data).data).unwrap();
        assert!(done.contains("zażółć"), "{done}");
        assert!(
            done.starts_with("<?xml version=\"1.0\" standalone=\"no\"?>"),
            "{done}"
        );
    }
}

#[test]
fn a_file_that_is_gone_or_changed_is_a_problem() {
    let (a, files) = own("7.docx", word_with("<w:p/>", &[]));
    let check = |files: &Files| attachments::check(std::slice::from_ref(&a), Some(files));
    assert_eq!(check(&files), []);
    assert!(check(&Files::new())[0].text.contains("Upload it again"));
    let broken = [(a.file.clone(), file("7.docx", b"PK".to_vec()))].into();
    assert_eq!(check(&broken)[0].attachment, Some(ID));
}

/// Writes examples into a folder, to look at them with other programs.
#[test]
#[ignore = "only for people"]
fn examples() {
    let folder = std::env::var("EXAMPLES").unwrap();
    let html = std::fs::read_to_string(format!("{folder}/design.html")).unwrap();
    let files = Files::from([("images/a.png".to_string(), dot())]);
    for kind in [Docx, Xlsx, Pptx, Pdf, Html, Svg] {
        let a = design(kind, &html);
        let start = std::time::Instant::now();
        let file = made_for(&a, &files, &acme());
        println!("{kind:?} {:?}", start.elapsed());
        let end = file.name.rsplit('.').next().unwrap();
        std::fs::write(format!("{folder}/example.{end}"), file.data).unwrap();
    }
}
