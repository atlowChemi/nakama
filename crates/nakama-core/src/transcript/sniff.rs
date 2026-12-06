//! What an image's bytes are, read from its base64 data without decoding all of it (CNV-8).
//!
//! The view hands an image to the webview only when its first bytes are its declared type's (so
//! no other decoder reads it) and its header's width and height are within bounds (so decoding it
//! cannot take gigabytes). Base64 can be read anywhere: four characters are three bytes, so only
//! the bytes a header needs are decoded, wherever they are in the data.
//!
//! The parser decides with [`decide`] while it reads a line, and `read_image` decides again,
//! the same way, before it hands the data out.

use super::item::{ImageRefused, ImageType, MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS, MAX_IMAGE_SIDE};
use super::text::base64_size;

/// The most JPEG segments walked to find the frame header; one that is further is not shown.
const MAX_JPEG_SEGMENTS: usize = 256;

/// Standard base64 data with padding, read a few bytes at a time.
#[derive(Debug, Clone, Copy)]
pub(super) struct Base64<'a> {
    text: &'a [u8],
    /// Its size, decoded.
    len: u64,
}

impl<'a> Base64<'a> {
    /// `text` as base64; `None` when it is not standard base64 with padding.
    pub(super) fn new(text: &'a str) -> Option<Self> {
        base64_size(text).map(|len| Self {
            text: text.as_bytes(),
            len,
        })
    }

    /// Its size, decoded.
    pub(super) fn len(&self) -> u64 {
        self.len
    }

    /// The decoded bytes `start..start + N`; `None` when they run past the end.
    fn bytes<const N: usize>(&self, start: u64) -> Option<[u8; N]> {
        let end = start.checked_add(N as u64)?;
        if end > self.len {
            return None;
        }
        let mut out = [0; N];
        for (offset, slot) in out.iter_mut().enumerate() {
            *slot = self.byte(start + offset as u64)?;
        }
        Some(out)
    }

    /// The decoded byte at `index`.
    fn byte(&self, index: u64) -> Option<u8> {
        let quad = usize::try_from(index / 3).ok()?.checked_mul(4)?;
        let chars = self.text.get(quad..quad + 4)?;
        let mut bits: u32 = 0;
        for &c in chars {
            bits = (bits << 6) | u32::from(sextet(c));
        }
        // The four characters are 24 bits: the low three bytes of `bits`.
        let at = usize::try_from(index % 3).ok()?;
        Some(bits.to_be_bytes()[1 + at])
    }
}

/// The six bits a base64 character stands for; padding reads as zero.
fn sextet(c: u8) -> u8 {
    match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => 0,
    }
}

/// What an image's first bytes say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Probe {
    pub kind: ImageType,
    pub width: u32,
    pub height: u32,
}

/// The type and size `data`'s header gives, when it is one of the four types the view shows and
/// its header could be read.
pub(super) fn probe(data: &Base64<'_>) -> Option<Probe> {
    let head: [u8; 4] = data.bytes(0)?;
    match head {
        [0x89, b'P', b'N', b'G'] => png(data),
        [0xFF, 0xD8, 0xFF, _] => jpeg(data),
        [b'G', b'I', b'F', b'8'] => gif(data),
        [b'R', b'I', b'F', b'F'] => webp(data),
        _ => None,
    }
}

fn png(data: &Base64<'_>) -> Option<Probe> {
    let head: [u8; 24] = data.bytes(0)?;
    if head[..8] != *b"\x89PNG\r\n\x1a\n" || head[12..16] != *b"IHDR" {
        return None;
    }
    let be = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    Some(Probe {
        kind: ImageType::Png,
        width: be(16),
        height: be(20),
    })
}

fn gif(data: &Base64<'_>) -> Option<Probe> {
    let head: [u8; 10] = data.bytes(0)?;
    if head[..6] != *b"GIF87a" && head[..6] != *b"GIF89a" {
        return None;
    }
    Some(Probe {
        kind: ImageType::Gif,
        width: u32::from(u16::from_le_bytes([head[6], head[7]])),
        height: u32::from(u16::from_le_bytes([head[8], head[9]])),
    })
}

fn webp(data: &Base64<'_>) -> Option<Probe> {
    let head: [u8; 30] = data.bytes(0)?;
    if head[8..12] != *b"WEBP" {
        return None;
    }
    let le16 = |at: usize| u32::from(u16::from_le_bytes([head[at], head[at + 1]]));
    let le24 = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], 0]);
    let (width, height) = match &head[12..16] {
        b"VP8 " if head[23..26] == [0x9D, 0x01, 0x2A] => (le16(26) & 0x3FFF, le16(28) & 0x3FFF),
        b"VP8L" if head[20] == 0x2F => {
            let bits = u32::from_le_bytes([head[21], head[22], head[23], head[24]]);
            ((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1)
        }
        b"VP8X" => (le24(24) + 1, le24(27) + 1),
        _ => return None,
    };
    Some(Probe {
        kind: ImageType::Webp,
        width,
        height,
    })
}

/// A JPEG's size, from its first frame header (SOF0 to SOF15, but DHT, JPG and DAC), found by
/// walking the segments before it.
fn jpeg(data: &Base64<'_>) -> Option<Probe> {
    let mut at: u64 = 2;
    for _ in 0..MAX_JPEG_SEGMENTS {
        let [mark, marker]: [u8; 2] = data.bytes(at)?;
        if mark != 0xFF {
            return None;
        }
        match marker {
            // Fill bytes before a marker.
            0xFF => at += 1,
            // Markers without a length.
            0x01 | 0xD0..=0xD7 => at += 2,
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                let frame: [u8; 9] = data.bytes(at)?;
                return Some(Probe {
                    kind: ImageType::Jpeg,
                    height: u32::from(u16::from_be_bytes([frame[5], frame[6]])),
                    width: u32::from(u16::from_be_bytes([frame[7], frame[8]])),
                });
            }
            // The image's end, or its scan, before any frame header.
            0xD8..=0xDA => return None,
            _ => {
                let [high, low]: [u8; 2] = data.bytes(at + 2)?;
                let length = u64::from(u16::from_be_bytes([high, low]));
                if length < 2 {
                    return None;
                }
                at += 2 + length;
            }
        }
    }
    None
}

/// What [`decide`] found an image to be when the view may show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shown {
    pub kind: ImageType,
    pub bytes: u64,
}

/// What is known about an image block before [`decide`]: its declared type, whether its source
/// is base64, and what its data's size and header say.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Facts {
    /// The declared type, when it is one the view shows.
    pub declared: Option<ImageType>,
    /// The source says its data is base64.
    pub base64: bool,
    /// The data's decoded size, when it is base64.
    pub bytes: Option<u64>,
    /// What the data's header says, when it could be read.
    pub probe: Option<Probe>,
}

impl Facts {
    /// The facts of data `data` declared `media_type`, given as base64 when `base64`.
    pub(super) fn of(media_type: Option<&str>, base64: bool, data: Option<&str>) -> Self {
        let data = data.and_then(Base64::new);
        Self {
            declared: media_type.and_then(ImageType::parse),
            base64,
            bytes: data.map(|data| data.len()),
            probe: data.as_ref().and_then(probe),
        }
    }
}

/// Whether the view may show an image: the first reason it may not, in [`ImageRefused`]'s order.
pub(super) fn decide(facts: &Facts) -> Result<Shown, ImageRefused> {
    let kind = facts.declared.ok_or(ImageRefused::Type)?;
    let bytes = facts
        .bytes
        .filter(|_| facts.base64)
        .ok_or(ImageRefused::Encoding)?;
    if bytes > MAX_IMAGE_BYTES {
        return Err(ImageRefused::Size);
    }
    let probe = facts
        .probe
        .filter(|probe| probe.kind == kind)
        .ok_or(ImageRefused::Contents)?;
    let pixels = u64::from(probe.width) * u64::from(probe.height);
    if probe.width == 0
        || probe.height == 0
        || probe.width > MAX_IMAGE_SIDE
        || probe.height > MAX_IMAGE_SIDE
        || pixels > MAX_IMAGE_PIXELS
    {
        return Err(ImageRefused::Dimensions);
    }
    Ok(Shown { kind, bytes })
}
