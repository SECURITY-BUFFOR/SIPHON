//! Emails as Outlook saves them (`.msg`): a small file system with a file for each property.

use std::io::{Cursor, Read};

use chrono::{DateTime, TimeDelta, Utc};

/// More does no email have, even with many attachments.
const STREAMS_MAX: usize = 20_000;
/// The folder of an attachment that is an email itself.
const INNER: &str = "__substg1.0_3701000D";
/// Behind this many bytes the properties of the outer email begin, each with 16 bytes.
const HEAD: usize = 32;
const ENTRY: usize = 16;
/// When it was delivered, and when it was sent.
const TIMES: [u32; 2] = [0x0E06_0040, 0x0039_0040];

pub fn is_one(data: &[u8]) -> bool {
    data.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1")
}

/// One property.
pub enum Part {
    /// When the outer email was delivered.
    Time(DateTime<Utc>),
    /// Who sent the outer email.
    Sender(String),
    /// The lines in front of an email, as they came over the internet. The outer one's or not.
    Headers(String, bool),
    /// Everything else, attached files among it.
    Data(Vec<u8>),
}

fn text(data: &[u8]) -> String {
    let pairs = data.as_chunks::<2>().0.iter();
    char::decode_utf16(pairs.map(|p| u16::from_le_bytes(*p)))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn time(properties: &[u8]) -> Option<DateTime<Utc>> {
    let entries = properties.get(HEAD..)?.as_chunks::<ENTRY>().0;
    let of = |tag: u32| entries.iter().find(|e| e[..4] == tag.to_le_bytes());
    let entry = TIMES.into_iter().find_map(of)?;
    let ticks = i64::from_le_bytes(entry[8..].try_into().ok()?);
    // In tenths of a microsecond since 1601.
    let since_1970 = TimeDelta::microseconds(ticks / 10) - TimeDelta::seconds(11_644_473_600);
    DateTime::UNIX_EPOCH.checked_add_signed(since_1970)
}

/// Goes through all that is in it, up to `room` bytes. What is damaged is left out.
pub fn each(data: &[u8], mut room: usize, mut found: impl FnMut(Part)) {
    let Ok(mut file) = cfb::CompoundFile::open(Cursor::new(data)) else {
        return;
    };
    let streams = file.walk().take(STREAMS_MAX).filter(cfb::Entry::is_stream);
    let paths: Vec<_> = streams.map(|e| e.path().to_path_buf()).collect();
    for path in paths {
        let mut content = Vec::new();
        let Ok(stream) = file.open_stream(&path) else {
            continue;
        };
        let limit = u64::try_from(room).unwrap_or(u64::MAX);
        let whole = stream.take(limit).read_to_end(&mut content).is_ok();
        room -= content.len().min(room);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // "/name"
        let outer = path.components().count() == 2;
        let inner = path.components().any(|c| c.as_os_str() == INNER);
        match &*name {
            "__properties_version1.0" if outer && whole => {
                if let Some(at) = time(&content) {
                    found(Part::Time(at));
                }
            }
            // First the one that is an address in every case.
            "__substg1.0_5D01001F" | "__substg1.0_0C1F001F" if outer => {
                found(Part::Sender(text(&content)));
            }
            "__substg1.0_007D001F" if outer || inner => {
                found(Part::Headers(text(&content), outer));
            }
            _ => {}
        }
        found(Part::Data(content));
    }
}
