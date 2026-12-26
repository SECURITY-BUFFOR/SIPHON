//! Whether a request comes from the AXIOM that has the same key, as it was sent.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, TimeDelta, Utc};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use siphon_crypto::hash::{constant_time_eq, hex};
use uuid::Uuid;

/// The clocks of the two servers may differ by so much.
const CLOCKS: TimeDelta = TimeDelta::minutes(5);

/// The parts of a request that AXIOM signs, and what it says about itself.
#[derive(Clone, Copy, Debug)]
pub struct Signed<'a> {
    pub plugin: &'a str,
    pub timestamp: &'a str,
    pub request_id: &'a str,
    pub method: &'a str,
    /// Without percent encoding, and without the part that is in the address of the plugin.
    pub path: &'a str,
    /// As sent, without `?`.
    pub query: &'a str,
    pub body: &'a [u8],
    pub user: &'a str,
    /// Of the whole request.
    pub signature: Option<&'a str>,
    /// Without the query and the body: all that AXIOM 1.0.0 sends.
    pub old_signature: Option<&'a str>,
}

/// Who asks in AXIOM.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AxiomUser {
    pub id: Uuid,
    pub username: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It does not even look like a request of AXIOM.
    Unsigned,
    /// The key is right, but AXIOM signs only a part of the request.
    OldAxiom,
    /// Another key, or something was changed on the way.
    Wrong,
    /// So much is the clock of AXIOM ahead.
    Clock(TimeDelta),
}

pub fn check(secret: &str, now: DateTime<Utc>, r: &Signed<'_>) -> Result<AxiomUser, Refused> {
    let same = |a: &str, b: &str| constant_time_eq(a.as_bytes(), b.as_bytes());
    match (r.signature, r.old_signature) {
        (Some(signature), _) if same(signature, &whole(secret, r)) => {}
        (None, Some(old)) if same(old, &part(secret, r)) => return Err(Refused::OldAxiom),
        (None, None) => return Err(Refused::Unsigned),
        _ => return Err(Refused::Wrong),
    }
    let sent = r.timestamp.parse().ok();
    let sent = sent.and_then(|seconds| DateTime::from_timestamp(seconds, 0));
    let ahead = sent.ok_or(Refused::Wrong)? - now;
    if ahead.abs() > CLOCKS {
        return Err(Refused::Clock(ahead));
    }
    let user = STANDARD.decode(r.user).map_err(|_| Refused::Wrong)?;
    serde_json::from_slice(&user).map_err(|_| Refused::Wrong)
}

fn whole(secret: &str, r: &Signed<'_>) -> String {
    let body = hex(&Sha256::digest(r.body));
    let parts = [
        "v2",
        r.timestamp,
        r.request_id,
        r.method,
        r.path,
        r.query,
        &body,
        r.user,
    ];
    sign(secret, &parts)
}

fn part(secret: &str, r: &Signed<'_>) -> String {
    let parts = [r.timestamp, r.request_id, r.method, r.path, r.user];
    sign(secret, &parts)
}

fn sign(secret: &str, parts: &[&str]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(parts.join("\n").as_bytes());
    hex(&mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";
    const PLUGIN: &str = "5f0c1a52-3f0b-4a5e-9f6e-51f0a7c1d2e3";
    const USER: &str = "eyJpZCI6IjdkMWY0YzFlLTVhMGUtNGQwYi05ZjVlLTJmNmYwYTRjOWIxMSIsInVzZXJuYW1lIjoi\
        ay5ub3dhayIsIm5hbWUiOiJLYW1pbCBOb3dhayIsImlzX3N1cGVydXNlciI6ZmFsc2UsImlzX2FkbWluIjpmYWxzZSwi\
        aXNfcHJvamVjdF9hZG1pbiI6ZmFsc2UsImlzX2d1ZXN0IjpmYWxzZX0=";
    const BODY: &[u8] = br#"{"code":"abcd-efgh"}"#;

    /// Worked out with the lines of Python in AXIOM's guide for plugins.
    fn request() -> Signed<'static> {
        Signed {
            plugin: PLUGIN,
            timestamp: "1798113600",
            request_id: "0b8d9a52-6f0e-4b0f-8f4d-0d7c6f1a2b3c",
            method: "POST",
            path: "/connection",
            query: "",
            body: BODY,
            user: USER,
            signature: Some("a2cde6aaa0f652d75c48b47e8df628c76807ce23f0c047bc0e17c5bccabbb6cc"),
            old_signature: Some("2cd7f7919c5521ae628a9be733bf4f115859784bb293a6ae392487a66c42c6e3"),
        }
    }

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_798_113_600 + seconds, 0).unwrap()
    }

    #[test]
    fn a_request_of_axiom_is_accepted() {
        let user = check(SECRET, at(0), &request()).unwrap();
        assert_eq!(user.username, "k.nowak");
        assert_eq!(user.id.to_string(), "7d1f4c1e-5a0e-4d0b-9f5e-2f6f0a4c9b11");
        let polish = Signed {
            method: "GET",
            path: "/działy/łódź",
            query: "q=a+b&r=c%20d",
            body: b"",
            signature: Some("01ea621339ae901dce9e4da9d73d309a8ef434ffbff28ee2d10fd163b6e76cd6"),
            ..request()
        };
        assert!(check(SECRET, at(0), &polish).is_ok());
        let decoded = Signed {
            query: "q=a b&r=c d",
            ..polish
        };
        assert_eq!(check(SECRET, at(0), &decoded), Err(Refused::Wrong));
    }

    #[test]
    fn nothing_can_be_changed_on_the_way() {
        let r = request();
        // Somebody else, signed by nobody.
        let other =
            STANDARD.encode(r#"{"id":"7d1f4c1e-5a0e-4d0b-9f5e-2f6f0a4c9b12","username":"x"}"#);
        let signature = r.signature.unwrap().replacen('a', "b", 1);
        for changed in [
            Signed {
                timestamp: "1798113601",
                ..r
            },
            Signed {
                request_id: "1b8d9a52-6f0e-4b0f-8f4d-0d7c6f1a2b3c",
                ..r
            },
            Signed { method: "PUT", ..r },
            Signed {
                path: "/connections",
                ..r
            },
            Signed { query: "a", ..r },
            Signed {
                body: br#"{"code":"abcd-efgj"}"#,
                ..r
            },
            Signed { user: &other, ..r },
            Signed {
                signature: Some(&signature),
                ..r
            },
            Signed {
                signature: Some(""),
                ..r
            },
        ] {
            assert_eq!(
                check(SECRET, at(0), &changed),
                Err(Refused::Wrong),
                "{changed:?}"
            );
        }
        let other_key = SECRET.replacen('0', "1", 1);
        assert_eq!(check(&other_key, at(0), &r), Err(Refused::Wrong));
    }

    #[test]
    fn clocks_differ_a_little() {
        for seconds in [-300, 0, 300] {
            assert!(check(SECRET, at(seconds), &request()).is_ok(), "{seconds}");
        }
        let late = check(SECRET, at(540), &request());
        assert_eq!(late, Err(Refused::Clock(TimeDelta::minutes(-9))));
        let early = check(SECRET, at(-301), &request());
        assert_eq!(early, Err(Refused::Clock(TimeDelta::seconds(301))));
        // Whoever does not have the key is not told.
        assert_eq!(check("x", at(540), &request()), Err(Refused::Wrong));
        for timestamp in ["", "now", "99999999999999999999", "-9223372036854775808"] {
            let r = Signed {
                timestamp,
                ..request()
            };
            assert_eq!(check(SECRET, at(0), &r), Err(Refused::Wrong), "{timestamp}");
        }
    }

    #[test]
    fn an_old_axiom_is_told_apart() {
        let old = Signed {
            signature: None,
            ..request()
        };
        assert_eq!(check(SECRET, at(0), &old), Err(Refused::OldAxiom));
        assert_eq!(check("x", at(0), &old), Err(Refused::Wrong));
        // The old one never counts in place of the new one.
        let both = Signed {
            signature: Some("00"),
            ..request()
        };
        assert_eq!(check(SECRET, at(0), &both), Err(Refused::Wrong));
        let none = Signed {
            signature: None,
            old_signature: None,
            ..request()
        };
        assert_eq!(check(SECRET, at(0), &none), Err(Refused::Unsigned));
    }

    #[test]
    fn events_have_no_user() {
        let sign = |user: &str| {
            let r = Signed { user, ..request() };
            super::whole(SECRET, &r)
        };
        for user in ["", "e30=", "%%%", "bnVsbA=="] {
            let signature = sign(user);
            let r = Signed {
                user,
                signature: Some(&signature),
                ..request()
            };
            assert_eq!(check(SECRET, at(0), &r), Err(Refused::Wrong), "{user}");
        }
    }
}
