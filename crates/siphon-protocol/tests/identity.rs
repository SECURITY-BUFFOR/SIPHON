//! Signatures: each one is good for one purpose, one agent and one conversation.

use siphon_protocol::identity::{Nonce, Purpose, SigningKey, VerifyingKey, handshake};
use uuid::Uuid;

#[test]
fn a_signature_is_good_for_one_purpose() {
    let key = SigningKey::generate();
    let signature = key.sign(Purpose::Hello, b"data");
    let public = key.public();
    assert!(public.verify(Purpose::Hello, b"data", &signature).is_ok());
    for other in [Purpose::Welcome, Purpose::State] {
        assert!(public.verify(other, b"data", &signature).is_err());
    }
    assert!(public.verify(Purpose::Hello, b"date", &signature).is_err());
    let stranger = SigningKey::generate().public();
    assert!(
        stranger
            .verify(Purpose::Hello, b"data", &signature)
            .is_err()
    );
}

#[test]
fn a_handshake_names_agent_server_and_both_nonces() {
    let (agent, server) = (Uuid::new_v4(), SigningKey::generate().public());
    let (theirs, ours) = (Nonce::random(), Nonce::random());
    let all = handshake(agent, &server, &theirs, &ours);
    let others = [
        handshake(Uuid::new_v4(), &server, &theirs, &ours),
        handshake(agent, &SigningKey::generate().public(), &theirs, &ours),
        handshake(agent, &server, &Nonce::random(), &ours),
        handshake(agent, &server, &theirs, &Nonce::random()),
        handshake(agent, &server, &ours, &theirs),
    ];
    assert!(others.iter().all(|o| *o != all));
}

#[test]
fn keys_are_stored_and_read_again() {
    let key = SigningKey::generate();
    let again = SigningKey::from_bytes(&key.to_bytes());
    assert_eq!(again.public(), key.public());
    let json = serde_json::to_string(&key.public()).unwrap();
    assert_eq!(
        serde_json::from_str::<VerifyingKey>(&json).unwrap(),
        key.public()
    );
    assert_eq!(format!("{key:?}"), "SigningKey(..)");
    assert!(serde_json::from_str::<VerifyingKey>("\"AAAA\"").is_err());
}
