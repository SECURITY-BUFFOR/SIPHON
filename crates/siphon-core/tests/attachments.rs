//! What comes with an email: the QR code in it, and files that everybody gets for themselves.

use siphon_core::code;
use siphon_core::pages::email::{self, Part};
use siphon_core::pages::{Brand, Files, View, render, render_email};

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
