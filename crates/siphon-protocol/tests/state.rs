//! The wanted state of an agent, and what the two sides tell each other.

use serde_json::{Value, json};
use siphon_protocol::identity::{SigningKey, VerifyingKey};
use siphon_protocol::message::{AgentMessage, Event, EventKind, ServerMessage};
use siphon_protocol::rules::Handling;
use siphon_protocol::state::{Digest, SignedState, StateError, Tls, Version, WantedState};
use uuid::Uuid;

fn fixture() -> (Uuid, VerifyingKey, SignedState) {
    let f: Value = serde_json::from_str(include_str!("fixtures/state-v1.json")).unwrap();
    (
        serde_json::from_value(f["agent"].clone()).unwrap(),
        serde_json::from_value(f["server_key"].clone()).unwrap(),
        serde_json::from_value(f["signed"].clone()).unwrap(),
    )
}

#[test]
fn a_state_signed_earlier_can_still_be_read() {
    let (agent, server, signed) = fixture();
    let state = signed.open(&server, agent).unwrap();
    assert_eq!(state.version.counter, 7);
    assert_eq!(state.sites[0].host, "portal.example.com");
    assert_eq!(state.sites[0].tls, Some(Tls::Issued { chain: None }));
    let campaign = &state.campaigns[0];
    assert_eq!(campaign.stages[0].page.sha256, Digest::of(b"page"));
    let [field] = &campaign.stages[0].fields[..] else {
        panic!("{:?}", campaign.stages[0].fields);
    };
    assert_eq!(
        (field.name.as_str(), field.handling),
        ("department", Handling::Keep)
    );
}

#[test]
fn a_changed_or_foreign_state_is_refused() {
    let (agent, server, signed) = fixture();
    let mut changed = signed.clone();
    changed.body = changed.body.replace("8443", "8444");
    assert_eq!(
        changed.open(&server, agent).unwrap_err(),
        StateError::BadSignature
    );
    assert_eq!(
        signed.open(&server, Uuid::new_v4()).unwrap_err(),
        StateError::OtherAgent
    );
    let stranger = SigningKey::generate().public();
    assert_eq!(
        signed.open(&stranger, agent).unwrap_err(),
        StateError::BadSignature
    );
}

#[test]
fn signing_and_opening_fit_together() {
    let key = SigningKey::generate();
    let state = WantedState::empty(
        Uuid::new_v4(),
        Version {
            epoch: 2,
            counter: 1,
        },
    );
    let opened = state
        .sign(&key)
        .unwrap()
        .open(&key.public(), state.agent)
        .unwrap();
    assert_eq!(opened, state);
}

#[test]
fn a_restored_server_is_always_newer() {
    let (after, before) = (
        Version {
            epoch: 2,
            counter: 1,
        },
        Version {
            epoch: 1,
            counter: 900,
        },
    );
    assert!(after > before);
    assert!(
        Version {
            epoch: 1,
            counter: 901
        } > before
    );
}

#[test]
fn messages_have_a_type_and_bytes_are_text() {
    let refused: ServerMessage =
        serde_json::from_value(json!({"type": "refused", "reason": "unknown_agent"})).unwrap();
    assert!(matches!(refused, ServerMessage::Refused { .. }));
    let event = Event {
        number: 1,
        id: Uuid::new_v4(),
        engagement: Uuid::new_v4(),
        campaign: Uuid::new_v4(),
        person: Uuid::new_v4(),
        test: false,
        kind: EventKind::Submitted,
        stage: Uuid::new_v4(),
        at: chrono::Utc::now(),
        sealed: vec![1, 2, 3],
    };
    let sent = AgentMessage::Events {
        events: vec![event.clone()],
    };
    let text = serde_json::to_string(&sent).unwrap();
    assert!(text.contains(r#""type":"events""#), "{text}");
    assert!(text.contains(r#""sealed":"AQID""#), "{text}");
    let AgentMessage::Events { events } = serde_json::from_str(&text).unwrap() else {
        panic!("{text}")
    };
    assert_eq!(events, [event]);
}
