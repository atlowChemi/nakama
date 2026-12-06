//! Images in prompts and tool results (CNV-8): items carry where each is, never its data, and
//! `read_image` reads one back only when it is still an image the view shows: one whose bytes are
//! its declared type's, within the size and dimension limits.

use std::fs;
use std::path::Path;

use serde_json::json;
use tempfile::TempDir;

use super::super::sniff::{Base64, Probe, probe};
use super::super::text::base64_size;
use super::super::{
    Conversation, Image, ImageAt, ImageError, ImageRefused, ImageType, Item, ItemBody,
    MAX_IMAGE_BYTES, MAX_LINE_BYTES, Parser, TranscriptSource, read_image,
};
use super::tool_use_line;

/// A 1×1 PNG, made for these tests.
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

/// `bytes` as standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut group = [0u8; 3];
        group[..chunk.len()].copy_from_slice(chunk);
        let sextets = [
            group[0] >> 2,
            ((group[0] & 0b11) << 4) | (group[1] >> 4),
            ((group[1] & 0b1111) << 2) | (group[2] >> 6),
            group[2] & 0b11_1111,
        ];
        for (index, sextet) in sextets.into_iter().enumerate() {
            if index <= chunk.len() {
                out.push(char::from(ALPHABET[usize::from(sextet)]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A PNG's signature and header chunk, `width` × `height`, then its end.
fn png(width: u32, height: u32) -> String {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend(b"\0\0\0\0IEND\xaeB`\x82");
    base64(&bytes)
}

/// A JPEG's start, a JFIF and an EXIF segment, then a fill byte and a baseline frame header
/// `width` × `height`.
fn jpeg(width: u16, height: u16) -> String {
    let mut bytes = vec![0xFF, 0xD8];
    bytes.extend([0xFF, 0xE0, 0x00, 0x10]);
    bytes.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    let exif = vec![0x2A; 300];
    bytes.extend([0xFF, 0xE1]);
    bytes.extend(u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
    bytes.extend(exif);
    bytes.extend([0xFF, 0xFF, 0xC0, 0x00, 0x11, 0x08]);
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9]);
    base64(&bytes)
}

/// A GIF's header, `width` × `height`.
fn gif(width: u16, height: u16) -> String {
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend([0, 0, 0, 0x3B]);
    base64(&bytes)
}

/// A WebP whose first chunk is `chunk` (`VP8X`, `VP8L` or `VP8 `), `width` × `height`.
fn webp(chunk: [u8; 4], width: u32, height: u32) -> String {
    let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
    bytes.extend(chunk);
    bytes.extend([10, 0, 0, 0]);
    match &chunk {
        b"VP8X" => {
            bytes.extend([0, 0, 0, 0]);
            bytes.extend(&(width - 1).to_le_bytes()[..3]);
            bytes.extend(&(height - 1).to_le_bytes()[..3]);
        }
        b"VP8L" => {
            bytes.push(0x2F);
            bytes.extend(((width - 1) | ((height - 1) << 14)).to_le_bytes());
        }
        _ => {
            bytes.extend([0, 0, 0, 0x9D, 0x01, 0x2A]);
            bytes.extend(u16::try_from(width).unwrap().to_le_bytes());
            bytes.extend(u16::try_from(height).unwrap().to_le_bytes());
        }
    }
    bytes.extend([0; 8]);
    base64(&bytes)
}

fn image_block(media_type: &str, data: &str) -> serde_json::Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data}})
}

/// A human prompt: `text`, then `images`.
fn prompt_with(uuid: &str, text: &str, images: &[serde_json::Value]) -> String {
    let mut content = vec![json!({"type": "text", "text": text})];
    content.extend(images.iter().cloned());
    json!({
        "type": "user",
        "uuid": uuid,
        "timestamp": "2026-12-03T10:00:00.000Z",
        "message": {"role": "user", "content": content},
    })
    .to_string()
}

/// A human prompt: a question, then `images`.
fn image_prompt_line(uuid: &str, images: &[serde_json::Value]) -> String {
    prompt_with(uuid, "what is in this picture?", images)
}

/// A tool result whose content is a line of text, then `images`.
fn image_result_line(uuid: &str, tool_use_id: &str, images: &[serde_json::Value]) -> String {
    let mut content = vec![json!({"type": "text", "text": "the screenshot"})];
    content.extend(images.iter().cloned());
    json!({
        "type": "user",
        "uuid": uuid,
        "timestamp": "2026-12-03T10:00:02.000Z",
        "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": tool_use_id, "content": content}
        ]},
    })
    .to_string()
}

/// `text` written to a transcript in `dir`, read through a conversation as the app reads it.
fn read(dir: &Path, text: &str) -> (TranscriptSource, Vec<Item>) {
    let path = dir.join("s1.jsonl");
    fs::write(&path, text).unwrap();
    let source = TranscriptSource::Session { path };
    let mut conversation = Conversation::open(&source, None);
    conversation.poll();
    // A long transcript is read over several polls.
    while conversation.has_more() {
        conversation.poll();
    }
    (source, conversation.items().to_vec())
}

fn prompt_images(item: &Item) -> &[Image] {
    match &item.body {
        ItemBody::Prompt(prompt) => &prompt.images,
        other => panic!("not a prompt: {other:?}"),
    }
}

fn call_images(item: &Item) -> &[Image] {
    match &item.body {
        ItemBody::ToolCall(call) => &call.images,
        other => panic!("not a tool call: {other:?}"),
    }
}

/// A place in a one-line transcript, `line`: its block `block`, of `bytes` bytes.
fn place(line: &str, block: u32, bytes: u64) -> ImageAt {
    ImageAt {
        line_at: 0,
        line_bytes: u32::try_from(line.len()).unwrap(),
        block,
        part: None,
        bytes,
    }
}

#[test]
fn a_prompts_images_carry_their_place_and_read_back() {
    let dir = TempDir::new().unwrap();
    let first = super::prompt_line("p0", "before");
    let jpeg = jpeg(640, 480);
    let second = image_prompt_line(
        "p1",
        &[
            image_block("image/png", PNG),
            image_block("image/jpeg", &jpeg),
        ],
    );
    let (source, items) = read(dir.path(), &format!("{first}\n{second}\n"));

    let images = prompt_images(&items[1]);
    assert_eq!(images.len(), 2);
    assert_eq!(images[0].media_type, Some(ImageType::Png));
    assert_eq!(images[0].bytes, 68);
    assert_eq!((images[0].width, images[0].height), (Some(1), Some(1)));
    assert_eq!(images[0].refused, None);
    let at = images[0].at.unwrap();
    assert_eq!(at.line_at, first.len() as u64 + 1);
    assert_eq!(at.line_bytes as usize, second.len());
    assert_eq!((at.block, at.part, at.bytes), (1, None, 68));
    let png = read_image(&source, at).unwrap();
    assert_eq!((png.media_type, png.base64.as_str()), (ImageType::Png, PNG));

    assert_eq!((images[1].width, images[1].height), (Some(640), Some(480)));
    let read_back = read_image(&source, images[1].at.unwrap()).unwrap();
    assert_eq!(read_back.media_type, ImageType::Jpeg);
    assert_eq!(read_back.base64, jpeg);
}

#[test]
fn a_tool_results_images_carry_their_place_and_read_back() {
    let dir = TempDir::new().unwrap();
    let call = tool_use_line("a1", "toolu_1");
    let data = webp(*b"VP8X", 1280, 800);
    let result = image_result_line("r1", "toolu_1", &[image_block("image/webp", &data)]);
    let (source, items) = read(dir.path(), &format!("{call}\n{result}\n"));

    let images = call_images(&items[0]);
    assert_eq!(images.len(), 1);
    assert_eq!((images[0].width, images[0].height), (Some(1280), Some(800)));
    let at = images[0].at.unwrap();
    assert_eq!((at.block, at.part), (0, Some(1)));
    assert_eq!(at.line_at, call.len() as u64 + 1);
    let image = read_image(&source, at).unwrap();
    assert_eq!((image.media_type, image.base64), (ImageType::Webp, data));
    // The output still says an image was there.
    let ItemBody::ToolCall(call) = &items[0].body else {
        unreachable!()
    };
    assert_eq!(call.output.as_deref(), Some("the screenshot\n[image]"));
}

#[test]
fn a_hostile_media_type_is_carried_without_a_place_and_never_read() {
    let dir = TempDir::new().unwrap();
    let svg = "PHN2ZyBvbmxvYWQ9YWxlcnQoMSk+PC9zdmc+";
    let line = image_prompt_line(
        "p1",
        &[
            image_block("image/svg+xml", svg),
            image_block("text/html", svg),
            image_block("image/png;charset=x", PNG),
            image_block("image/png\"><script>", PNG),
        ],
    );
    let (source, items) = read(dir.path(), &format!("{line}\n"));

    for image in prompt_images(&items[0]) {
        assert_eq!(image.media_type, None, "{image:?}");
        assert_eq!(image.refused, Some(ImageRefused::Type), "{image:?}");
        assert_eq!(image.at, None, "{image:?}");
    }
    // A place made up for them reads nothing either.
    for block in 1..=4 {
        let at = place(&line, block, 68);
        assert_eq!(
            read_image(&source, at),
            Err(ImageError::NotShown),
            "{block}"
        );
    }
    // The type's name is not carried into the item.
    let json = serde_json::to_string(&items).unwrap();
    assert!(!json.contains("svg"), "{json}");
}

/// Bytes of another format labelled as an allowed type: the webview's decoder would read them by
/// what they are, so they are not shown.
#[test]
fn bytes_that_are_not_the_declared_type_are_not_shown() {
    let dir = TempDir::new().unwrap();
    let svg = base64(b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\"/>");
    let tiff = base64(b"II*\0\x08\0\0\0\x0e\0\0\x01\x03\0\x01\0\0\0\x40\0\0\0");
    let bmp = base64(b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0");
    let html = base64(b"<!doctype html><script>alert(1)</script>");
    let blocks = [
        image_block("image/png", &svg),
        image_block("image/png", &tiff),
        image_block("image/jpeg", &bmp),
        image_block("image/gif", &html),
        // An allowed format, but not the one declared.
        image_block("image/webp", PNG),
        image_block("image/png", &gif(10, 10)),
        // A PNG signature with no header chunk after it.
        image_block(
            "image/png",
            &base64(b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\0\0\0\0\0\0"),
        ),
        // A JPEG whose scan starts before any frame header.
        image_block("image/jpeg", &base64(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2, 0, 0])),
    ];
    let line = image_prompt_line("p1", &blocks);
    let (source, items) = read(dir.path(), &format!("{line}\n"));

    let images = prompt_images(&items[0]);
    assert_eq!(images.len(), blocks.len());
    for (index, image) in images.iter().enumerate() {
        assert_eq!(
            image.refused,
            Some(ImageRefused::Contents),
            "{index}: {image:?}"
        );
        assert_eq!(image.at, None, "{index}");
        assert_eq!((image.width, image.height), (None, None), "{index}");
        let block = u32::try_from(index + 1).unwrap();
        let at = place(&line, block, image.bytes);
        assert_eq!(
            read_image(&source, at),
            Err(ImageError::NotShown),
            "{index}"
        );
    }
}

#[test]
fn each_formats_size_is_read_from_its_header() {
    let cases = [
        (png(1920, 1080), ImageType::Png, 1920, 1080),
        (jpeg(4032, 3024), ImageType::Jpeg, 4032, 3024),
        (gif(320, 200), ImageType::Gif, 320, 200),
        (webp(*b"VP8X", 3000, 2000), ImageType::Webp, 3000, 2000),
        (webp(*b"VP8L", 512, 384), ImageType::Webp, 512, 384),
        (webp(*b"VP8 ", 800, 600), ImageType::Webp, 800, 600),
    ];
    for (data, kind, width, height) in cases {
        let found = probe(&Base64::new(&data).unwrap());
        let expected = Probe {
            kind,
            width,
            height,
        };
        assert_eq!(found, Some(expected), "{kind:?}");
    }
}

/// An image small in bytes can still be huge decoded: 30,000 × 30,000 is 3.6 GB of RGBA.
#[test]
fn too_many_pixels_are_not_shown() {
    let dir = TempDir::new().unwrap();
    let blocks = [
        image_block("image/png", &png(30_000, 30_000)),
        image_block("image/gif", &gif(9_000, 10)),
        image_block("image/jpeg", &jpeg(10, 8_001)),
        // Each side within 8,000, but 49 megapixels in all.
        image_block("image/webp", &webp(*b"VP8X", 7_000, 7_000)),
        image_block("image/png", &png(0, 10)),
        // At the limits: shown.
        image_block("image/png", &png(8_000, 5_000)),
    ];
    let line = image_prompt_line("p1", &blocks);
    let (source, items) = read(dir.path(), &format!("{line}\n"));

    let images = prompt_images(&items[0]);
    for (index, image) in images[..5].iter().enumerate() {
        assert_eq!(
            image.refused,
            Some(ImageRefused::Dimensions),
            "{index}: {image:?}"
        );
        assert_eq!(image.at, None, "{index}");
        let block = u32::try_from(index + 1).unwrap();
        let at = place(&line, block, image.bytes);
        assert_eq!(
            read_image(&source, at),
            Err(ImageError::NotShown),
            "{index}"
        );
    }
    // The size is carried, so the view can say it.
    assert_eq!(
        (images[0].width, images[0].height),
        (Some(30_000), Some(30_000))
    );
    assert_eq!(images[5].refused, None);
    assert!(read_image(&source, images[5].at.unwrap()).is_ok());
}

#[test]
fn the_type_is_matched_ignoring_case() {
    assert_eq!(ImageType::parse("IMAGE/PNG"), Some(ImageType::Png));
    assert_eq!(ImageType::parse("image/jpg"), None);
    assert_eq!(ImageType::parse(" image/png"), None);
}

#[test]
fn an_oversized_image_is_carried_without_a_place_and_never_read() {
    let dir = TempDir::new().unwrap();
    // A PNG header, then one group of four characters more than the cap holds.
    let header = png(100, 100);
    let quads = usize::try_from(MAX_IMAGE_BYTES).unwrap() / 3 + 1;
    let data = format!("{header}{}", "AAAA".repeat(quads));
    let line = image_prompt_line("p1", &[image_block("image/png", &data)]);
    let (source, items) = read(dir.path(), &format!("{line}\n"));

    let image = &prompt_images(&items[0])[0];
    assert_eq!(image.media_type, Some(ImageType::Png));
    assert!(image.bytes > MAX_IMAGE_BYTES);
    assert_eq!(image.refused, Some(ImageRefused::Size));
    assert_eq!(image.at, None);
    let at = place(&line, 1, image.bytes);
    assert_eq!(read_image(&source, at), Err(ImageError::NotShown));
}

#[test]
fn data_that_is_not_base64_is_not_shown() {
    let dir = TempDir::new().unwrap();
    let url =
        json!({"type": "image", "source": {"type": "url", "url": "https://example.com/a.png"}});
    let labelled = json!({"type": "image", "source": {"type": "text", "media_type": "image/png", "data": PNG}});
    let line = image_prompt_line(
        "p1",
        &[
            image_block("image/png", "not base64!"),
            image_block("image/png", "iVBO\nRw0K"),
            image_block("image/png", ""),
            url,
            labelled,
        ],
    );
    let (source, items) = read(dir.path(), &format!("{line}\n"));

    let images = prompt_images(&items[0]);
    assert_eq!(images.len(), 5);
    for image in &images[..3] {
        assert_eq!(image.refused, Some(ImageRefused::Encoding), "{image:?}");
    }
    // A URL source names no type at all.
    assert_eq!(images[3].refused, Some(ImageRefused::Type));
    assert_eq!(images[4].refused, Some(ImageRefused::Encoding));
    for (index, image) in images.iter().enumerate() {
        assert_eq!(image.at, None, "{image:?}");
        let block = u32::try_from(index + 1).unwrap();
        let at = place(&line, block, 68);
        assert_eq!(
            read_image(&source, at),
            Err(ImageError::NotShown),
            "{index}"
        );
    }
}

#[test]
fn a_place_that_names_no_image_reads_nothing() {
    let dir = TempDir::new().unwrap();
    let call = tool_use_line("a1", "toolu_1");
    let line = image_prompt_line("p1", &[image_block("image/png", PNG)]);
    let text = format!("{call}\n{line}\n");
    let (source, items) = read(dir.path(), &text);
    let good = prompt_images(&items[1])[0].at.unwrap();
    let file = u64::try_from(text.len()).unwrap();

    let gone = [
        // The text block before it.
        ImageAt { block: 0, ..good },
        ImageAt { block: 9, ..good },
        // A part, of a block that is not a tool result.
        ImageAt {
            part: Some(0),
            ..good
        },
        // Another line: the assistant's.
        ImageAt {
            line_at: 0,
            line_bytes: u32::try_from(call.len()).unwrap(),
            ..good
        },
        // Half a line.
        ImageAt {
            line_bytes: good.line_bytes / 2,
            ..good
        },
        ImageAt {
            line_at: good.line_at + 1,
            ..good
        },
        // Past the end of the file, and longer than any line.
        ImageAt {
            line_at: file,
            ..good
        },
        ImageAt {
            line_bytes: u32::try_from(MAX_LINE_BYTES).unwrap() + 1,
            ..good
        },
        ImageAt {
            line_bytes: 0,
            ..good
        },
        // Another size than the image there has.
        ImageAt { bytes: 67, ..good },
    ];
    for at in gone {
        assert_eq!(read_image(&source, at), Err(ImageError::Gone), "{at:?}");
    }
    assert!(read_image(&source, good).is_ok());
}

#[test]
fn a_rewritten_transcript_reads_nothing_at_the_old_place() {
    let dir = TempDir::new().unwrap();
    let line = image_prompt_line("p1", &[image_block("image/png", PNG)]);
    let (source, items) = read(dir.path(), &format!("{line}\n"));
    let at = prompt_images(&items[0])[0].at.unwrap();

    let TranscriptSource::Session { path } = &source else {
        unreachable!()
    };
    fs::write(path, format!("{}\n", super::prompt_line("p2", "other"))).unwrap();
    assert_eq!(read_image(&source, at), Err(ImageError::Gone));
    fs::remove_file(path).unwrap();
    assert_eq!(read_image(&source, at), Err(ImageError::Unreadable));
}

/// A rewrite that leaves another image line at the same offset, of the same length, with an
/// image in the same block: the old place does not read it, as that image has another size.
#[test]
fn another_image_at_the_same_place_is_not_read_for_the_old_one() {
    let dir = TempDir::new().unwrap();
    let old = prompt_with("p1", "abcd", &[image_block("image/png", &png(64, 64))]);
    let (source, items) = read(dir.path(), &format!("{old}\n"));
    let at = prompt_images(&items[0])[0].at.unwrap();

    // Four more characters of data (three bytes), and four fewer of text.
    let longer = format!("{}AAAA", png(64, 6_400));
    let new = prompt_with("p1", "", &[image_block("image/png", &longer)]);
    assert_eq!(new.len(), old.len());
    let TranscriptSource::Session { path } = &source else {
        unreachable!()
    };
    fs::write(path, format!("{new}\n")).unwrap();
    assert_eq!(read_image(&source, at), Err(ImageError::Gone));
    // The new image itself reads at its own size.
    let now = ImageAt {
        bytes: at.bytes + 3,
        ..at
    };
    assert!(read_image(&source, now).is_ok());
}

#[test]
fn a_line_recovered_after_a_fragment_reads_back_from_where_it_starts() {
    let dir = TempDir::new().unwrap();
    let line = image_prompt_line("p1", &[image_block("image/png", PNG)]);
    let fragment = r#"{"type":"user","message":{"con"#;
    let (source, items) = read(dir.path(), &format!("{fragment}{line}\n"));

    let at = prompt_images(&items[0])[0].at.unwrap();
    assert_eq!(at.line_at, fragment.len() as u64);
    assert_eq!(at.line_bytes as usize, line.len());
    assert_eq!(read_image(&source, at).unwrap().base64, PNG);
}

#[test]
fn a_line_read_without_its_place_gives_images_without_one() {
    let mut parser = Parser::default();
    parser.push_line(image_prompt_line("p1", &[image_block("image/png", PNG)]).as_bytes());
    let image = &prompt_images(&parser.items()[0])[0];
    assert_eq!(image.media_type, Some(ImageType::Png));
    assert_eq!(image.refused, None);
    assert_eq!(image.at, None);
}

#[test]
fn an_image_alone_is_a_prompt_and_items_carry_no_image_data() {
    let line = json!({
        "type": "user",
        "uuid": "p1",
        "message": {"role": "user", "content": [image_block("image/png", PNG)]},
    })
    .to_string();
    let mut parser = Parser::default();
    parser.push_line_at(line.as_bytes(), 0);
    let items = parser.take_changes().appended;
    assert_eq!(prompt_images(&items[0]).len(), 1);
    let json = serde_json::to_value(&items[0]).unwrap();
    assert_eq!(
        json["images"],
        json!([{"media_type": "image/png", "bytes": 68, "width": 1, "height": 1,
                "at": {"line_at": 0, "line_bytes": line.len(), "block": 0, "bytes": 68}}])
    );
    assert!(!json.to_string().contains(&PNG[..20]));
}

#[test]
fn base64_sizes() {
    assert_eq!(base64_size("AAAA"), Some(3));
    assert_eq!(base64_size("AAA="), Some(2));
    assert_eq!(base64_size("AA=="), Some(1));
    assert_eq!(base64_size("A==="), None);
    assert_eq!(base64_size("AA=A"), None);
    assert_eq!(base64_size("AAA"), None);
    assert_eq!(base64_size(""), None);
    assert_eq!(base64_size("AA-_"), None);
    assert_eq!(base64_size(PNG), Some(68));
    // The encoder these tests use agrees.
    assert_eq!(base64(b"abcde"), "YWJjZGU=");
    assert_eq!(base64(b"\x89PNG\r\n"), &PNG[..8]);
}
