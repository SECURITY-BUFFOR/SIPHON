//! Links: server and agent must read the same person out of the same address.

use serde_json::Value;
use siphon_protocol::link::{self, Attached, Token};
use uuid::Uuid;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/link-v1.json")).unwrap()
}

/// The token of the fixture, read from its text.
fn token() -> Token {
    Token::parse(fixture()["text"].as_str().unwrap()).unwrap()
}

#[test]
fn links_never_change() {
    let f = fixture();
    let bytes: [u8; 16] = std::array::from_fn(|i| i as u8);
    assert_eq!(Token::from_bytes(bytes).to_string(), f["text"]);
    assert_eq!(token().hash().to_string(), f["hash"]);
    let host = "portal.example.com";
    assert_eq!(link::url(true, host, 443, &token(), "survey"), f["url"]);
    assert_eq!(
        link::url(true, host, 8443, &token(), "survey"),
        f["url_with_port"]
    );
    let plain = link::url(false, host, 80, &token(), "survey");
    assert!(plain.starts_with("http://portal.example.com/"), "{plain}");
    let odd = link::url(false, host, 443, &token(), "survey");
    assert!(odd.starts_with("http://portal.example.com:443/"), "{odd}");
}

#[test]
fn a_link_survives_a_change_of_case() {
    let new = Token::random();
    let read = Token::parse(&new.to_string().to_uppercase()).unwrap();
    assert!(read == new);
    assert!(Token::random() != new);
}

#[test]
fn what_is_no_token_is_refused() {
    let text = token().to_string();
    let spare_bits_set = format!("{}{}", &text[..25], "b");
    for bad in [
        "",
        &text[..25],
        &format!("{text}a"),
        &text.replace('a', "1"),
        &text.replace('a', "ą"),
        &spare_bits_set,
    ] {
        assert!(Token::parse(bad).is_none(), "{bad}");
    }
}

#[test]
fn paths_are_read_strictly() {
    let t = token();
    for (path, slug) in [
        (format!("/{t}"), None),
        (format!("/{t}/"), None),
        (format!("/{t}/survey"), Some("survey")),
        (format!("/{t}/sign-in-2"), Some("sign-in-2")),
        (format!("/{t}/picture.gif"), Some(link::PICTURE)),
        (format!("/{t}/activity.txt"), Some(link::ACTIVITY)),
    ] {
        let link = link::parse_path(&path).unwrap();
        assert!(link.token == t);
        assert_eq!(link.slug.as_deref(), slug, "{path}");
    }
    for path in [
        "/".to_string(),
        String::new(),
        format!("{t}"),
        format!("//{t}"),
        format!("/{t}/a/b"),
        format!("/{t}/%2e%2e"),
        format!("/{t}/Survey"),
        format!("/{t}/other.gif"),
        format!("/{t}/{}", "a".repeat(65)),
    ] {
        assert!(link::parse_path(&path).is_none(), "{path}");
    }
}

#[test]
fn a_token_is_not_in_debug_output() {
    let link = link::parse_path(&format!("/{}", token())).unwrap();
    assert!(!format!("{link:?}").contains(&token().to_string()));
}

#[test]
fn a_token_is_found_wherever_it_stands() {
    let (token, other) = (token(), Token::random());
    let text = token.to_string();
    let found = |data: &[u8]| {
        let mut all = Vec::new();
        link::each_token(data, |t| all.push(t));
        all.contains(&token)
    };
    let (first, last) = text.split_at(11);
    for around in [
        text.clone(),
        text.to_uppercase(),
        // What stands before it are letters of tokens, too.
        format!("https%3A%2F%2Fhost%2F{text}%2Fstart"),
        format!("abcdefghijklmnopqrstuvwxyz{text}abcdefg"),
        format!("{other}{text}"),
        // Lines that mail programs broke.
        format!("https://host/{first}=\r\n{last}/start"),
        format!("> https://host/{first}\r\n> {last}/start"),
    ] {
        assert!(found(around.as_bytes()), "{around}");
        let wide: Vec<u8> = around.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(found(&wide), "{around}");
    }
    for without in [
        text[1..].to_string(),
        format!("{first}-{last}"),
        format!("{first}1{last}"),
        String::new(),
    ] {
        assert!(!found(without.as_bytes()), "{without}");
    }
}

#[test]
fn files_have_addresses_of_their_own() {
    let id = Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
    let text = "01234567-89ab-cdef-0123-456789abcdef";
    for (what, slug) in [
        (Attached::Picture(id), format!("{text}.png")),
        (Attached::Link(id), format!("{text}.html")),
        (Attached::Code(id), format!("{text}.code.html")),
    ] {
        assert_eq!(what.slug(), slug);
        assert_eq!(Attached::parse(&slug), Some(what));
        let link = link::parse_path(&format!("/{}/{slug}", token())).unwrap();
        assert_eq!(link.slug, Some(slug));
    }
    for bad in [
        text.to_string(),
        format!("{text}.gif"),
        format!("{text}.png.html"),
        format!("{}.png", text.to_uppercase()),
        format!("{}.png", text.replace('-', "")),
        ".png".into(),
        link::CODE.into(),
        link::PICTURE.into(),
    ] {
        assert_eq!(Attached::parse(&bad), None, "{bad}");
    }
    // The picture of a QR code leads to a place of its own, too.
    let code = link::parse_path(&format!("/{}/code.html", token())).unwrap();
    assert_eq!(code.slug.as_deref(), Some(link::CODE));
}
