//! Passwords for companies that want none collected: the script of a page writes only the first and
//! the last character and the length, such as `S***!***11`. Whatever arrives whole is shortened the
//! same way before anybody writes it down.

use std::fmt;

use serde::{Deserialize, Serialize};

const STARS: &str = "***";
const NO_ENDS: &str = "******";
/// Shorter ones would be known, or nearly, by their first and last character.
const ENDS_FROM: usize = 4;

/// All that is known of such a password.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Masked {
    /// The first and the last character, except of a very short one.
    pub ends: Option<(char, char)>,
    /// In characters.
    pub length: usize,
}

impl Masked {
    pub fn of(password: &str) -> Self {
        let length = password.chars().count();
        let ends = password.chars().next().zip(password.chars().next_back());
        Self {
            ends: ends.filter(|_| length >= ENDS_FROM),
            length,
        }
    }

    /// Of a password, or of its short form.
    pub fn known(typed: &str) -> Self {
        Self::read(typed).unwrap_or_else(|| Self::of(typed))
    }

    /// `None` when this is not the short form.
    pub fn read(text: &str) -> Option<Self> {
        let at = text.rfind(STARS)? + STARS.len();
        let (before, number) = text.split_at(at);
        let plain = number.bytes().all(|b| b.is_ascii_digit()) && !number.starts_with('0');
        let length = number.parse().ok().filter(|_| plain)?;
        let ends = if before == NO_ENDS {
            None
        } else {
            let mut all = before.chars();
            let first = all.next()?;
            let last = all.as_str().strip_prefix(STARS)?.strip_suffix(STARS)?;
            Some((first, last.parse().ok()?))
        };
        let read = Self { ends, length };
        // Only what would be written the same way.
        (ends.is_some() == (length >= ENDS_FROM) && read.to_string() == text).then_some(read)
    }
}

/// The short form.
impl fmt::Display for Masked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = self.length;
        match self.ends {
            Some((first, last)) => write!(f, "{first}{STARS}{last}{STARS}{length}"),
            None => write!(f, "{NO_ENDS}{length}"),
        }
    }
}

/// What may be written down of what somebody typed. An empty field stays empty.
pub fn mask(typed: &str) -> String {
    if typed.trim().is_empty() {
        return typed.into();
    }
    Masked::known(typed).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_ends_and_the_length_are_left() {
        for (typed, short) in [
            ("Summer2024!", "S***!***11"),
            ("Zażółć", "Z***ć***6"),
            ("🔑34567🔒", "🔑***🔒***7"),
            ("1234", "1***4***4"),
            (" with spaces ", " *** ***13"),
            // Of these the ends would be nearly everything.
            ("123", "******3"),
            ("ż", "******1"),
        ] {
            assert_eq!(mask(typed), short);
            assert_eq!(mask(short), short, "it is short already");
            assert_eq!(Masked::read(short), Some(Masked::of(typed)));
        }
    }

    #[test]
    fn nothing_typed_stays_nothing() {
        for typed in ["", " ", "\t"] {
            assert_eq!(mask(typed), typed);
        }
    }

    #[test]
    fn nobody_brings_a_whole_password_in_as_a_short_one() {
        for typed in [
            "Summer***2024***11",
            "S***!***",
            "S***!***eleven",
            "S***!***+11",
            "S***!***011",
            "S***!***99999999999999999999999",
            "S***!***3",
            "S***!!***11",
            "S***!***11 ",
            "secret******3",
            "******11",
            "******0",
            "***3",
            "***",
            "S***!***11***12",
        ] {
            assert_eq!(Masked::read(typed), None, "{typed}");
            assert_eq!(mask(typed), Masked::of(typed).to_string());
        }
    }

    #[test]
    fn stars_can_be_characters_too() {
        for typed in ["*234*", "****", "a***", "***1"] {
            let short = mask(typed);
            assert_eq!(Masked::read(&short), Some(Masked::of(typed)), "{short}");
        }
    }
}
