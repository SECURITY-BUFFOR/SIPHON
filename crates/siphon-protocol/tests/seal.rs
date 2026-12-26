//! Sealing captured data: only the engagement's private key opens it, and only in its place.

use siphon_protocol::seal;

#[test]
fn only_the_private_key_opens_a_submission() {
    let (private, public) = seal::generate();
    let sealed = seal::seal(&public, b"event-1", b"Winter2026!").unwrap();
    assert!(!sealed.windows(11).any(|w| w == b"Winter2026!"));
    assert_eq!(
        seal::open(&private, b"event-1", &sealed)
            .unwrap()
            .as_slice(),
        b"Winter2026!"
    );
    let (other, _) = seal::generate();
    assert!(seal::open(&other, b"event-1", &sealed).is_err());
}

#[test]
fn a_submission_cannot_be_moved_to_another_event() {
    let (private, public) = seal::generate();
    let sealed = seal::seal(&public, b"event-1", b"x").unwrap();
    assert!(seal::open(&private, b"event-2", &sealed).is_err());
}

#[test]
fn every_changed_or_missing_byte_is_noticed() {
    let (private, public) = seal::generate();
    let sealed = seal::seal(&public, b"e", b"secret").unwrap();
    for i in 0..sealed.len() {
        let mut bad = sealed.clone();
        bad[i] ^= 1;
        assert!(seal::open(&private, b"e", &bad).is_err(), "byte {i}");
        assert!(
            seal::open(&private, b"e", &sealed[..i]).is_err(),
            "cut at {i}"
        );
    }
}

#[test]
fn equal_passwords_look_different() {
    let (_, public) = seal::generate();
    assert_ne!(
        seal::seal(&public, b"e", b"same").unwrap(),
        seal::seal(&public, b"e", b"same").unwrap()
    );
}

#[test]
fn an_unknown_version_is_named() {
    let (private, public) = seal::generate();
    let mut sealed = seal::seal(&public, b"e", b"x").unwrap();
    sealed[0] = 9;
    let error = seal::open(&private, b"e", &sealed).unwrap_err().to_string();
    assert!(error.contains("version 9"), "{error}");
}

#[test]
fn debug_output_does_not_show_the_private_key() {
    let key = seal::PrivateKey::from_bytes(&[7u8; 32]).unwrap();
    assert_eq!(format!("{key:?}"), "PrivateKey(..)");
}

/// Evidence must stay readable for years: the file is written once and never regenerated.
#[test]
fn version_1_stays_readable() {
    let f: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/sealed-v1.json")).unwrap();
    let bytes = |k: &str| hex::decode(f[k].as_str().unwrap()).unwrap();
    let key = seal::PrivateKey::from_bytes(&bytes("private_key")).unwrap();
    assert_eq!(
        seal::open(&key, &bytes("context"), &bytes("sealed"))
            .unwrap()
            .as_slice(),
        b"Winter2026!"
    );
}

/// Wrote `fixtures/sealed-v1.json` on 2026-12-23. Kept to show how; it refuses to run again.
#[test]
#[ignore = "generator of the fixture, not a test"]
fn write_fixture() {
    let (private, public) = seal::generate();
    let sealed = seal::seal(&public, b"event-1", b"Winter2026!").unwrap();
    let f = serde_json::json!({
        "private_key": hex::encode(private.as_bytes()),
        "context": hex::encode(b"event-1"),
        "sealed": hex::encode(sealed),
    });
    use std::io::Write;
    std::fs::File::create_new("tests/fixtures/sealed-v1.json")
        .and_then(|mut file| writeln!(file, "{f:#}"))
        .unwrap();
}
