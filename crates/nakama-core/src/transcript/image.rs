//! One image's data, read from its transcript when the view shows it (CNV-8).
//!
//! Items carry where an image is ([`ImageAt`]), never its data. [`read_image`] reads that one line
//! again and hands out the image only when it is still there and still one the view shows,
//! decided as the parser decided it (`sniff::decide`): a PNG, JPEG, GIF or WebP whose bytes start
//! as its type's do, as base64, of at most [`MAX_IMAGE_BYTES`](super::MAX_IMAGE_BYTES) and within
//! the dimension limits, and as large as [`ImageAt::bytes`] says. A place that names anything else
//! (another line, another block, a text block, another image) reads nothing, so a transcript
//! rewritten since, or a place made up by the caller, cannot read anything else out of the file.
//!
//! The line is walked borrowing from the bytes read, so only the image's own data is copied out.
//! Nothing is kept.

use std::borrow::Cow;
use std::fmt;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, SeqAccess, Visitor};

use super::item::{ImageAt, ImageData, TranscriptSource};
use super::sniff::{self, Facts};
use super::stream::resolve;
use super::tail::MAX_LINE_BYTES;

/// Why an image cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageError {
    /// The transcript is missing or cannot be read.
    Unreadable,
    /// There is no image at that place: the transcript changed, or the place names something else.
    Gone,
    /// The image is there, but the view does not show it: another type, not base64, bytes that
    /// are not its type's, too large, or too many pixels.
    NotShown,
}

/// The image at `at` in `source`'s transcript.
///
/// # Errors
///
/// [`ImageError`] says why there is none to show.
pub fn read_image(source: &TranscriptSource, at: ImageAt) -> Result<ImageData, ImageError> {
    let (path, _) = resolve(source).ok_or(ImageError::Unreadable)?;
    let length = usize::try_from(at.line_bytes).map_err(|_| ImageError::Gone)?;
    if length == 0 || length > MAX_LINE_BYTES {
        return Err(ImageError::Gone);
    }
    let file = File::open(&path).map_err(|_| ImageError::Unreadable)?;
    let mut line = vec![0; length];
    file.read_exact_at(&mut line, at.line_at)
        .map_err(|error| match error.kind() {
            io::ErrorKind::UnexpectedEof => ImageError::Gone,
            _ => ImageError::Unreadable,
        })?;
    image_in_line(&line, at)
}

/// The image block `at` names in `line`.
fn image_in_line(line: &[u8], at: ImageAt) -> Result<ImageData, ImageError> {
    let line: Line<'_> = serde_json::from_slice(line).map_err(|_| ImageError::Gone)?;
    if line.kind.as_deref() != Some("user") {
        return Err(ImageError::Gone);
    }
    let blocks = line.message.ok_or(ImageError::Gone)?.content.0;
    let mut block = blocks
        .into_iter()
        .nth(usize::try_from(at.block).map_err(|_| ImageError::Gone)?)
        .ok_or(ImageError::Gone)?;
    if let Some(part) = at.part {
        if block.kind.as_deref() != Some("tool_result") {
            return Err(ImageError::Gone);
        }
        block = block
            .content
            .0
            .into_iter()
            .nth(usize::try_from(part).map_err(|_| ImageError::Gone)?)
            .ok_or(ImageError::Gone)?;
    }
    if block.kind.as_deref() != Some("image") {
        return Err(ImageError::Gone);
    }
    let source = block.source.unwrap_or_default();
    let facts = Facts::of(
        source.media_type.as_deref(),
        source.kind.as_deref() == Some("base64"),
        source.data.as_deref(),
    );
    let shown = sniff::decide(&facts).map_err(|_| ImageError::NotShown)?;
    if shown.bytes != at.bytes {
        return Err(ImageError::Gone);
    }
    let base64 = source.data.ok_or(ImageError::NotShown)?.into_owned();
    Ok(ImageData {
        media_type: shown.kind,
        base64,
    })
}

/// A transcript line, as far as an image needs it. Strings borrow from the line where they can.
#[derive(Debug, Deserialize)]
struct Line<'a> {
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    message: Option<Message<'a>>,
}

#[derive(Debug, Deserialize)]
struct Message<'a> {
    #[serde(borrow, default)]
    content: Blocks<'a>,
}

/// A `content` field: its blocks, or none when it is anything else (a string).
#[derive(Debug, Default)]
struct Blocks<'a>(Vec<Block<'a>>);

#[derive(Debug, Deserialize)]
struct Block<'a> {
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    source: Option<Source<'a>>,
    /// A tool result's content.
    #[serde(borrow, default)]
    content: Blocks<'a>,
}

#[derive(Debug, Default, Deserialize)]
struct Source<'a> {
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    media_type: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    data: Option<Cow<'a, str>>,
}

impl<'de: 'a, 'a> Deserialize<'de> for Blocks<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de: 'a, 'a> Visitor<'de> for V<'a> {
            type Value = Blocks<'a>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("content")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Blocks<'a>, A::Error> {
                let mut blocks = Vec::new();
                while let Some(block) = seq.next_element()? {
                    blocks.push(block);
                }
                Ok(Blocks(blocks))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Blocks<'a>, E> {
                Ok(Blocks::default())
            }
            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Blocks<'a>, A::Error> {
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(Blocks::default())
            }
            fn visit_unit<E: de::Error>(self) -> Result<Blocks<'a>, E> {
                Ok(Blocks::default())
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Blocks<'a>, E> {
                Ok(Blocks::default())
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Blocks<'a>, E> {
                Ok(Blocks::default())
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<Blocks<'a>, E> {
                Ok(Blocks::default())
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Blocks<'a>, E> {
                Ok(Blocks::default())
            }
        }
        deserializer.deserialize_any(V(std::marker::PhantomData))
    }
}
