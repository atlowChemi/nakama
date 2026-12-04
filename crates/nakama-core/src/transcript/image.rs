//! One image's data, read from its transcript when the view shows it (CNV-8).
//!
//! Items carry where an image is ([`ImageAt`]), never its data. [`read_image`] reads that one line
//! again and hands out the image only when it is still there and still one the view shows: a PNG,
//! JPEG, GIF or WebP, as base64, of at most [`MAX_IMAGE_BYTES`]. A place that names anything else
//! (another line, another block, a text block, a type the view does not show) reads nothing, so a
//! transcript rewritten since, or a place made up by the caller, cannot read anything else out of
//! the file. Nothing is kept: the line is read, the image taken from it, and the rest dropped.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;

use serde_json::Value;

use super::item::{ImageAt, ImageData, ImageType, MAX_IMAGE_BYTES, TranscriptSource};
use super::stream::resolve;
use super::tail::MAX_LINE_BYTES;
use super::text;

/// Why an image cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageError {
    /// The transcript is missing or cannot be read.
    Unreadable,
    /// There is no image at that place: the transcript changed, or the place names something else.
    Gone,
    /// The image is there, but the view does not show it: another type, not base64, or larger
    /// than [`MAX_IMAGE_BYTES`].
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
    let mut value: Value = serde_json::from_slice(line).map_err(|_| ImageError::Gone)?;
    if value.get("type").and_then(Value::as_str) != Some("user") {
        return Err(ImageError::Gone);
    }
    let mut block = value
        .pointer_mut(&format!("/message/content/{}", at.block))
        .map(Value::take)
        .ok_or(ImageError::Gone)?;
    if let Some(part) = at.part {
        if block.get("type").and_then(Value::as_str) != Some("tool_result") {
            return Err(ImageError::Gone);
        }
        block = block
            .pointer_mut(&format!("/content/{part}"))
            .map(Value::take)
            .ok_or(ImageError::Gone)?;
    }
    if block.get("type").and_then(Value::as_str) != Some("image") {
        return Err(ImageError::Gone);
    }
    let Some(Value::Object(mut source)) = block.get_mut("source").map(Value::take) else {
        return Err(ImageError::NotShown);
    };
    if source.get("type").and_then(Value::as_str) != Some("base64") {
        return Err(ImageError::NotShown);
    }
    let media_type = source
        .get("media_type")
        .and_then(Value::as_str)
        .and_then(ImageType::parse)
        .ok_or(ImageError::NotShown)?;
    let Some(Value::String(base64)) = source.remove("data") else {
        return Err(ImageError::NotShown);
    };
    match text::base64_size(&base64) {
        Some(bytes) if bytes <= MAX_IMAGE_BYTES => Ok(ImageData { media_type, base64 }),
        _ => Err(ImageError::NotShown),
    }
}
