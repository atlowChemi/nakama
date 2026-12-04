//! Images in prompts and tool results (CNV-8): items carry where each is, never its data, and
//! `read_image` reads one back only when it is still an image the view shows.

use std::fs;
use std::path::Path;

use serde_json::json;
use tempfile::TempDir;

use super::super::text::base64_size;
use super::super::{
    Conversation, Image, ImageAt, ImageError, ImageType, Item, ItemBody, MAX_IMAGE_BYTES,
    MAX_LINE_BYTES, Parser, TranscriptSource, read_image,
};
use super::tool_use_line;

/// A 1×1 PNG, made for these tests.
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
/// Four bytes, as base64.
const JPEG: &str = "/9j/4A==";

fn image_block(media_type: &str, data: &str) -> serde_json::Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data}})
}

/// A human prompt: text, then `images`.
fn image_prompt_line(uuid: &str, images: &[serde_json::Value]) -> String {
    let mut content = vec![json!({"type": "text", "text": "what is in this picture?"})];
    content.extend(images.iter().cloned());
    json!({
        "type": "user",
        "uuid": uuid,
        "timestamp": "2026-12-03T10:00:00.000Z",
        "message": {"role": "user", "content": content},
    })
    .to_string()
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

#[test]
fn a_prompts_images_carry_their_place_and_read_back() {
    let dir = TempDir::new().unwrap();
    let first = super::prompt_line("p0", "before");
    let second = image_prompt_line(
        "p1",
        &[
            image_block("image/png", PNG),
            image_block("image/jpeg", JPEG),
        ],
    );
    let (source, items) = read(dir.path(), &format!("{first}\n{second}\n"));

    let images = prompt_images(&items[1]);
    assert_eq!(images.len(), 2);
    assert_eq!(images[0].media_type, Some(ImageType::Png));
    assert_eq!(images[0].bytes, 68);
    let at = images[0].at.unwrap();
    assert_eq!(at.line_at, first.len() as u64 + 1);
    assert_eq!(at.line_bytes as usize, second.len());
    assert_eq!((at.block, at.part), (1, None));
    let png = read_image(&source, at).unwrap();
    assert_eq!((png.media_type, png.base64.as_str()), (ImageType::Png, PNG));

    assert_eq!(images[1].bytes, 4);
    let jpeg = read_image(&source, images[1].at.unwrap()).unwrap();
    assert_eq!(
        (jpeg.media_type, jpeg.base64.as_str()),
        (ImageType::Jpeg, JPEG)
    );
}

#[test]
fn a_tool_results_images_carry_their_place_and_read_back() {
    let dir = TempDir::new().unwrap();
    let call = tool_use_line("a1", "toolu_1");
    let result = image_result_line("r1", "toolu_1", &[image_block("image/webp", PNG)]);
    let (source, items) = read(dir.path(), &format!("{call}\n{result}\n"));

    let images = call_images(&items[0]);
    assert_eq!(images.len(), 1);
    let at = images[0].at.unwrap();
    assert_eq!((at.block, at.part), (0, Some(1)));
    assert_eq!(at.line_at, call.len() as u64 + 1);
    let webp = read_image(&source, at).unwrap();
    assert_eq!(webp.media_type, ImageType::Webp);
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
        assert_eq!(image.at, None, "{image:?}");
    }
    // A place made up for them reads nothing either.
    for block in 1..=4 {
        let at = ImageAt {
            line_at: 0,
            line_bytes: u32::try_from(line.len()).unwrap(),
            block,
            part: None,
        };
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

#[test]
fn the_type_is_matched_ignoring_case() {
    assert_eq!(ImageType::parse("IMAGE/PNG"), Some(ImageType::Png));
    assert_eq!(ImageType::parse("image/jpg"), None);
    assert_eq!(ImageType::parse(" image/png"), None);
}

#[test]
fn an_oversized_image_is_carried_without_a_place_and_never_read() {
    let dir = TempDir::new().unwrap();
    // One block of four characters past the cap.
    let quads = usize::try_from(MAX_IMAGE_BYTES).unwrap() / 3 + 1;
    let data = "AAAA".repeat(quads);
    let line = image_prompt_line("p1", &[image_block("image/png", &data)]);
    let (source, items) = read(dir.path(), &format!("{line}\n"));

    let image = &prompt_images(&items[0])[0];
    assert_eq!(image.media_type, Some(ImageType::Png));
    assert_eq!(image.bytes, quads as u64 * 3);
    assert!(image.bytes > MAX_IMAGE_BYTES);
    assert_eq!(image.at, None);
    let at = ImageAt {
        line_at: 0,
        line_bytes: u32::try_from(line.len()).unwrap(),
        block: 1,
        part: None,
    };
    assert_eq!(read_image(&source, at), Err(ImageError::NotShown));
}

#[test]
fn data_that_is_not_base64_is_not_shown() {
    let dir = TempDir::new().unwrap();
    let url =
        json!({"type": "image", "source": {"type": "url", "url": "https://example.com/a.png"}});
    let line = image_prompt_line(
        "p1",
        &[
            image_block("image/png", "not base64!"),
            image_block("image/png", "iVBO\nRw0K"),
            image_block("image/png", ""),
            url,
        ],
    );
    let (source, items) = read(dir.path(), &format!("{line}\n"));

    let images = prompt_images(&items[0]);
    assert_eq!(images.len(), 4);
    for image in images {
        assert_eq!(image.at, None, "{image:?}");
    }
    for block in 1..=4 {
        let at = ImageAt {
            line_at: 0,
            line_bytes: u32::try_from(line.len()).unwrap(),
            block,
            part: None,
        };
        assert_eq!(
            read_image(&source, at),
            Err(ImageError::NotShown),
            "{block}"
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
        json!([{"media_type": "image/png", "bytes": 68,
                "at": {"line_at": 0, "line_bytes": line.len(), "block": 0}}])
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
}
