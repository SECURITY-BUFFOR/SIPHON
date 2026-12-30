//! A page ready to be sent to many people at once: everything that is the same for all of them
//! exists once in memory, however many are loading it.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body::{Body, Frame, SizeHint};
use siphon_protocol::text;

use crate::places::Answering;

/// Large pages go in parts, so that it is known when most of them is sent.
const PART: usize = 64 * 1024;

enum Piece {
    Same(Bytes),
    /// The name of a placeholder, and the text to show when nobody knows it.
    Value(String, Bytes),
}

pub struct Template(Vec<Piece>);

impl Template {
    pub fn new(page: Vec<u8>) -> Self {
        let page = Bytes::from(page);
        let Ok(text) = std::str::from_utf8(&page) else {
            return Self(vec![Piece::Same(page)]);
        };
        let mut pieces = Vec::new();
        let mut from = 0;
        for (place, name) in text::placeholders(text) {
            pieces.push(Piece::Same(page.slice(from..place.start)));
            pieces.push(Piece::Value(name.into(), page.slice(place.clone())));
            from = place.end;
        }
        pieces.push(Piece::Same(page.slice(from..)));
        Self(pieces)
    }

    /// The page with these values, written as text.
    pub fn fill(&self, value: impl Fn(&str) -> Option<String>) -> Pieces {
        let pieces = self.0.iter().map(|piece| match piece {
            Piece::Same(bytes) => bytes.clone(),
            Piece::Value(name, unknown) => match value(name) {
                Some(value) => text::escaped(&value).into(),
                None => unknown.clone(),
            },
        });
        pieces.filter(|p| !p.is_empty()).collect()
    }
}

/// The body of an answer.
#[derive(Default)]
pub struct Pieces {
    left: VecDeque<Bytes>,
    /// Keeps the connection until this is sent.
    answering: Option<Answering>,
}

impl Pieces {
    pub fn and(mut self, more: &'static str) -> Self {
        self.left.push_back(Bytes::from_static(more.as_bytes()));
        self
    }

    pub fn keep(&mut self, answering: Answering) {
        self.answering = Some(answering);
    }
}

impl FromIterator<Bytes> for Pieces {
    fn from_iter<T: IntoIterator<Item = Bytes>>(pieces: T) -> Self {
        Self {
            left: pieces.into_iter().collect(),
            answering: None,
        }
    }
}

impl From<Bytes> for Pieces {
    fn from(data: Bytes) -> Self {
        [data].into_iter().filter(|d| !d.is_empty()).collect()
    }
}

impl From<&'static [u8]> for Pieces {
    fn from(data: &'static [u8]) -> Self {
        Bytes::from_static(data).into()
    }
}

impl From<&'static str> for Pieces {
    fn from(text: &'static str) -> Self {
        text.as_bytes().into()
    }
}

impl Body for Pieces {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let part = match self.left.front_mut() {
            Some(large) if large.len() > PART => Some(large.split_to(PART)),
            _ => self.left.pop_front(),
        };
        Poll::Ready(part.map(|p| Ok(Frame::data(p))))
    }

    fn is_end_stream(&self) -> bool {
        self.left.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left.iter().map(|p| p.len() as u64).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_the_same_for_all_exists_once() {
        let page = format!(
            "{}{{{{ first_name }}}}{}",
            "a".repeat(1000),
            "b".repeat(1000)
        );
        let template = Template::new(page.into_bytes());
        let one = template.fill(|_| Some("Ann".into()));
        let two = template.fill(|_| Some("Bob".into()));
        assert_eq!(one.size_hint().exact(), Some(2003));
        assert_eq!(&one.left[1][..], b"Ann");
        for i in [0, 2] {
            assert_eq!(one.left[i].as_ptr(), two.left[i].as_ptr());
        }
        // Not text: it is sent as it is.
        let raw = Template::new(vec![0xff, b'{', b'{', b'x', b'}', b'}']);
        assert_eq!(raw.fill(|_| None).size_hint().exact(), Some(6));
    }
}
