//! Pictures that Office programs and PDF files know.

/// A PNG or a JPEG.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub is_png: bool,
    pub width: u32,
    pub height: u32,
    /// So many numbers are one dot. 0 when it does not matter.
    pub colours: u8,
}

/// So many dots a PNG can have. More would fill the memory of whoever opens it, and a tiny file can
/// say that it has them.
const DOTS_MAX: u64 = 40_000_000;

impl Picture {
    pub fn is_too_large(&self) -> bool {
        self.is_png && u64::from(self.width) * u64::from(self.height) > DOTS_MAX
    }
}

/// What a PNG or JPEG says about its size.
pub fn read(data: &[u8]) -> Option<Picture> {
    let (is_png, width, height, colours) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let number = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
        (true, number(16)?, number(20)?, 0)
    } else if data.starts_with(b"\xff\xd8") {
        let (width, height, colours) = size_of_jpeg(data)?;
        (false, width, height, colours)
    } else {
        return None;
    };
    (width > 0 && height > 0).then_some(Picture {
        is_png,
        width,
        height,
        colours,
    })
}

fn size_of_jpeg(data: &[u8]) -> Option<(u32, u32, u8)> {
    let mut at = 2;
    loop {
        let [mark, kind] = *data.get(at..at + 2)? else {
            return None;
        };
        if mark != 0xff {
            return None;
        }
        // Empty ones before a mark, and marks without a length.
        if kind == 0xff {
            at += 1;
            continue;
        }
        if kind == 0x01 || (0xd0..=0xd8).contains(&kind) {
            at += 2;
            continue;
        }
        let number = |at: usize| Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
        let is_size = (0xc0..=0xcf).contains(&kind) && ![0xc4, 0xc8, 0xcc].contains(&kind);
        if is_size {
            let (width, height) = (number(at + 7)?, number(at + 5)?);
            return Some((width.into(), height.into(), *data.get(at + 9)?));
        }
        at += 2 + usize::from(number(at + 2)?);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_say_how_large_they_are() {
        let jpeg = b"\xff\xd8\xff\xe0\x00\x04ab\xff\xff\xc4\x00\x02\xff\xc2\x00\x08\x08\x00\x10\x01\x00\x03";
        let found = read(jpeg).map(|p| (p.is_png, p.width, p.height));
        assert_eq!(found, Some((false, 256, 16)));
        for broken in [
            &b"\xff\xd8"[..],
            b"\xff\xd8\xff",
            b"\x89PNG\r\n\x1a\n",
            b"GIF89a",
        ] {
            assert!(read(broken).is_none(), "{broken:?}");
        }
    }
}
