//! What comes with an email: the QR code in it, and files that everybody gets for themselves.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use chrono::{DateTime, Utc};
use siphon_core::attachments::{self, Made, Reader, Ready};
use siphon_core::code;
use siphon_core::emails::{Links, Values};
use siphon_core::pages::email::{self, Part};
use siphon_core::pages::{Brand, File, Files, View, file, render, render_email};
use siphon_db::emails::{Attachment, AttachmentKind};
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

fn attachment(kind: AttachmentKind) -> Attachment {
    Attachment {
        id: ID,
        kind,
        name: "List for {{ last_name }}".into(),
        title: "Hours & <rules>".into(),
        text: "Hello {{ first_name }},\nsee {{ link }} today.\n\nName | Days\nGęś | 3".into(),
        button: "Open the list".into(),
        qrcode: kind != Ics,
        logo: true,
        file: String::new(),
        days: 1,
        time: "10:00".into(),
        minutes: 30,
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
                Event::End(e) if ["p", "row"].contains(&local(e.name().as_ref())) => {
                    text.push('\n')
                }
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
    assert!(text.contains("Hello Żaneta,|\n"), "{text}");
    // Numbers are numbers.
    assert!(excel.part(sheet).contains("<v>3</v>"));
    // Nothing that somebody typed is a formula.
    let mut a = attachment(Xlsx);
    a.text = "=HYPERLINK(\"x\") | -3.5 | 1e5 | 007 | +48 1".into();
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

#[test]
fn a_presentation_has_one_slide() {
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
        let mut a = attachment(kind);
        for part in [&mut a.title, &mut a.text, &mut a.button] {
            part.clear();
        }
        (a.qrcode, a.logo) = (false, false);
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
    let mut a = attachment(Pdf);
    a.text = "One long line with many words in it, so that it does not fit. ".repeat(4) + "\n";
    a.text = a.text.repeat(60) + &"x".repeat(5000);
    let pdf = lopdf::Document::load_mem(&made(&a).data).unwrap();
    let pages = pdf.get_pages().len();
    assert!((6..=9).contains(&pages), "{pages}");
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
        format!("{text}{LINK} today.\\n\\nName | Days\\nGęś | 3\\n\\nOpen the list: {LINK}"),
    ] {
        assert!(lines.contains(&line), "{line} is not in {lines:#?}");
    }
    let html = lines.iter().find(|l| l.starts_with("X-ALT-DESC"));
    assert!(
        html.unwrap()
            .contains(&format!("<a href=\"{LINK}\">Open the list</a>"))
    );
}

/// What is wrong with one attachment.
fn wrong_with(a: Attachment) -> Vec<String> {
    let found = attachments::check(&[a], Some(&Files::new())).into_iter();
    found
        .map(|p| {
            assert_eq!(
                (p.part, p.line, p.attachment),
                (Part::Attachment, 0, Some(ID))
            );
            p.text
        })
        .collect()
}

#[test]
fn what_cannot_work_is_said_before() {
    for kind in [Docx, Xlsx, Pptx, Pdf, Html, Svg, Ics] {
        assert_eq!(wrong_with(attachment(kind)), NOTHING, "{kind:?}");
    }
    type Change = fn(&mut Attachment);
    let cases: [(AttachmentKind, Change, &str); 14] = [
        (Docx, |a| a.name = " ".into(), "Enter a name"),
        (
            Docx,
            |a| a.name = "{{ link }}".into(),
            "“link” cannot stand in the name",
        ),
        (
            Docx,
            |a| a.title = "{{ nope }}".into(),
            "“nope” is not known",
        ),
        (
            Docx,
            |a| a.title = "{{ link }}".into(),
            "“link” cannot stand in the title",
        ),
        (Docx, |a| a.button = "{{ qrcode }}".into(), "Switch on"),
        (Docx, |a| a.text = "{{ qrcode }}".into(), "Switch on"),
        (
            Docx,
            |a| a.text = "{{ company.logo }}".into(),
            "“company.logo” cannot",
        ),
        (Docx, |a| a.text = "a\0b".into(), "characters"),
        (Docx, |a| a.title = "a\nb".into(), "one line"),
        (Docx, |a| a.text = "x".repeat(20_001), "20000"),
        (Pdf, |a| a.text = "你好".into(), "你"),
        (Ics, |a| a.time = "25:00".into(), "time"),
        (Ics, |a| a.minutes = 0, "long"),
        (Own, |_| {}, "Upload"),
    ];
    for (kind, change, text) in cases {
        let mut a = attachment(kind);
        change(&mut a);
        let found = wrong_with(a);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert!(found[0].contains(text), "{text}: {found:?}");
    }
    // Neither can say that it was opened.
    let mut a = attachment(Pdf);
    (a.text, a.button, a.qrcode) = ("Hello".into(), String::new(), false);
    let found = wrong_with(a.clone());
    assert!(found.len() == 1 && found[0].contains("PDF"), "{found:?}");
    a.text = "Open {{ link }}".into();
    assert_eq!(wrong_with(a), NOTHING);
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

#[test]
fn a_file_that_is_gone_or_changed_is_a_problem() {
    let (a, files) = own("7.docx", word_with("<w:p/>", &[]));
    let check = |files: &Files| attachments::check(std::slice::from_ref(&a), Some(files));
    assert_eq!(check(&files), []);
    assert!(check(&Files::new())[0].text.contains("Upload it again"));
    let broken = [(a.file.clone(), file("7.docx", b"PK".to_vec()))].into();
    assert_eq!(check(&broken)[0].attachment, Some(ID));
}
