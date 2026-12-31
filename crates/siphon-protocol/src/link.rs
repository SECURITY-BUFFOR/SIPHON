//! Personal links: `https://host/<token>/<stage>`.
//!
//! The token is random and stands for one person in one campaign. An agent knows only its hash,
//! so whoever reads an agent's disk cannot open anybody's link. The token's text ignores case,
//! because some mail systems change it.

use std::fmt::Display;

use rand::RngCore;
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::bytes::hex_type;

const TOKEN_LEN: usize = 16;
/// 128 bits in groups of five.
const TEXT_LEN: usize = 26;
const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
const MAX_SLUG: usize = 64;

/// In place of a stage: the invisible picture in an email. No stage can have a name with a dot.
pub const PICTURE: &str = "picture.gif";
/// In place of a stage: where a page tells that somebody is active.
pub const ACTIVITY: &str = "activity.txt";
/// In place of a stage: where the QR code in an email leads.
pub const CODE: &str = "code.html";

/// In place of a stage: what a file that came with an email asks for. Each file has an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attached {
    /// The invisible picture in it.
    Picture(Uuid),
    /// Where its link leads.
    Link(Uuid),
    /// Where its QR code leads.
    Code(Uuid),
}

impl Attached {
    pub fn slug(self) -> String {
        match self {
            Self::Picture(id) => format!("{id}.png"),
            Self::Link(id) => format!("{id}.html"),
            Self::Code(id) => format!("{id}.{CODE}"),
        }
    }

    pub fn parse(slug: &str) -> Option<Self> {
        let (id, _) = slug.split_once('.')?;
        let id = Uuid::try_parse(id).ok()?;
        // Every address has exactly one text.
        let all = [Self::Picture(id), Self::Link(id), Self::Code(id)];
        all.into_iter().find(|a| a.slug() == slug)
    }
}

/// The secret part of a link.
#[derive(Clone, PartialEq, Eq)]
pub struct Token([u8; TOKEN_LEN]);

hex_type! {
    /// What an agent knows of a token.
    TokenHash
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

impl std::fmt::Display for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The two bits missing in the last group are zero.
        let bits = u128::from_be_bytes(self.0);
        for i in 0..TEXT_LEN {
            let end = 5 * (i + 1);
            let group = if end <= 128 {
                bits >> (128 - end)
            } else {
                bits << (end - 128)
            };
            let c = ALPHABET[(group & 31) as usize];
            std::fmt::Write::write_char(f, c as char)?;
        }
        Ok(())
    }
}

impl Token {
    pub fn random() -> Self {
        let mut bytes = [0u8; TOKEN_LEN];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub fn from_bytes(bytes: [u8; TOKEN_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; TOKEN_LEN] {
        &self.0
    }

    /// Read a token in upper or lower case. Every token has exactly one text otherwise.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() != TEXT_LEN {
            return None;
        }
        let (mut bits, mut last) = (0u128, 0u128);
        for (i, c) in text.bytes().enumerate() {
            let c = c.to_ascii_lowercase();
            let group = ALPHABET.iter().position(|a| *a == c)? as u128;
            if i + 1 < TEXT_LEN {
                bits = bits << 5 | group;
            } else {
                last = group;
            }
        }
        (last & 0b11 == 0).then(|| Self((bits << 3 | last >> 2).to_be_bytes()))
    }

    pub fn hash(&self) -> TokenHash {
        let mut hash = Sha256::new();
        hash.update(b"siphon/token/v1\0");
        hash.update(self.0);
        TokenHash::from_bytes(hash.finalize().into())
    }
}

/// Goes through everything in `data` that can be a token, wherever it begins. What mail programs
/// put between letters does not count: ends of lines and the signs at them, and the zeros of
/// UTF-16.
pub fn each_token(data: &[u8], mut found: impl FnMut(Token)) {
    const BEFORE_LAST: u32 = 5 * (TEXT_LEN as u32 - 1);
    let (mut bits, mut length) = (0u128, 0usize);
    for byte in data {
        let group = match byte {
            b'a'..=b'z' => byte - b'a',
            b'A'..=b'Z' => byte - b'A',
            b'2'..=b'7' => byte - b'2' + 26,
            0 | b'\r' | b'\n' | b'\t' | b' ' | b'=' | b'>' => continue,
            _ => {
                length = 0;
                continue;
            }
        };
        let group = u128::from(group);
        // The two bits missing in the last group are zero.
        if length + 1 >= TEXT_LEN && group & 0b11 == 0 {
            found(Token((bits << 3 | group >> 2).to_be_bytes()));
        }
        bits = (bits << 5 | group) & ((1 << BEFORE_LAST) - 1);
        length += 1;
    }
}

/// The address a person gets. The token can also be as somebody wrote it.
pub fn url(https: bool, host: &str, port: u16, token: &dyn Display, slug: &str) -> String {
    let (scheme, usual) = if https { ("https", 443) } else { ("http", 80) };
    let port = if port == usual {
        String::new()
    } else {
        format!(":{port}")
    };
    format!("{scheme}://{host}{port}/{token}/{slug}")
}

/// What the path of a request says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub token: Token,
    /// The stage, [`PICTURE`], [`ACTIVITY`], [`CODE`] or one of [`Attached`]; without one the
    /// person continues where they were.
    pub slug: Option<String>,
}

/// Lower-case letters, digits and dashes, at most 64.
pub fn is_slug(text: &str) -> bool {
    (1..=MAX_SLUG).contains(&text.len())
        && text
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// Read the path of a request (without its query). `None` for everything that is no link.
pub fn parse_path(path: &str) -> Option<Link> {
    let path = path.strip_prefix('/')?;
    let (token, slug) = match path.split_once('/') {
        None | Some((_, "")) => (path.trim_end_matches('/'), None),
        Some((token, slug)) => (token, Some(slug)),
    };
    let is_known = |s: &str| {
        is_slug(s) || [PICTURE, ACTIVITY, CODE].contains(&s) || Attached::parse(s).is_some()
    };
    if !slug.is_none_or(is_known) {
        return None;
    }
    Some(Link {
        token: Token::parse(token)?,
        slug: slug.map(str::to_string),
    })
}
