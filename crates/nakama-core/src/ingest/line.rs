//! Reading one capped line from a connection.
//!
//! The async counterpart of [`nakama_schema::framing::BatchReader`]'s line reader: a line over
//! the cap is read to its end but not kept, so a producer cannot make the server buffer more than
//! the cap.

use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// What [`read_line`] found.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Line {
    /// A line within the cap, now in the caller's buffer without its `\n`.
    Complete,
    /// A line over the cap. It was read to its end and discarded.
    TooLong {
        /// The line's length in bytes, newline excluded.
        size: usize,
    },
}

/// Reads the next line into `line` (cleared first), without its `\n`, or `None` at end of stream.
/// A final line without a `\n` still counts.
///
/// A line longer than `max` bytes (a trailing `\r` aside) is [`Line::TooLong`]; buffering stops
/// as soon as it passes the cap.
pub(super) async fn read_line<R>(
    reader: &mut R,
    line: &mut Vec<u8>,
    max: usize,
) -> io::Result<Option<Line>>
where
    R: AsyncBufRead + Unpin,
{
    line.clear();
    let mut size: usize = 0;
    let mut too_long = false;
    let mut read_any = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if !read_any {
                return Ok(None);
            }
            break;
        }
        read_any = true;
        let (chunk, consumed, done) = match available.iter().position(|&byte| byte == b'\n') {
            Some(newline) => (&available[..newline], newline + 1, true),
            None => (available, available.len(), false),
        };
        size = size.saturating_add(chunk.len());
        if !too_long {
            // One spare byte allows for a trailing `\r`.
            if size > max.saturating_add(1) {
                too_long = true;
                line.clear();
            } else {
                line.extend_from_slice(chunk);
            }
        }
        reader.consume(consumed);
        if done {
            break;
        }
    }
    let without_cr = line.strip_suffix(b"\r").map_or(line.len(), <[u8]>::len);
    if too_long || without_cr > max {
        return Ok(Some(Line::TooLong { size }));
    }
    Ok(Some(Line::Complete))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(input: &[u8], max: usize, capacity: usize) -> Vec<Result<Vec<u8>, usize>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let mut reader = tokio::io::BufReader::with_capacity(capacity, input);
            let mut line = Vec::new();
            let mut out = Vec::new();
            while let Some(found) = read_line(&mut reader, &mut line, max).await.expect("read") {
                out.push(match found {
                    Line::Complete => Ok(line.clone()),
                    Line::TooLong { size } => Err(size),
                });
            }
            out
        })
    }

    #[test]
    fn splits_lines_and_keeps_a_final_line_without_newline() {
        assert_eq!(
            lines(b"one\ntwo\r\n\nthree", 10, 2),
            vec![
                Ok(b"one".to_vec()),
                Ok(b"two\r".to_vec()),
                Ok(Vec::new()),
                Ok(b"three".to_vec()),
            ]
        );
    }

    #[test]
    fn a_line_over_the_cap_is_dropped_and_the_next_one_reads() {
        assert_eq!(
            lines(b"12345\n123456\nok\n", 5, 3),
            vec![Ok(b"12345".to_vec()), Err(6), Ok(b"ok".to_vec())]
        );
        // Far over the cap, across many buffer fills.
        let mut input = vec![b'x'; 1000];
        input.extend_from_slice(b"\nok");
        assert_eq!(lines(&input, 5, 4), vec![Err(1000), Ok(b"ok".to_vec())]);
    }

    #[test]
    fn a_trailing_carriage_return_does_not_count_toward_the_cap() {
        assert_eq!(lines(b"12345\r\n", 5, 64), vec![Ok(b"12345\r".to_vec())]);
        assert_eq!(lines(b"123456\r\n", 5, 64), vec![Err(7)]);
    }

    #[test]
    fn empty_input_has_no_lines() {
        assert!(lines(b"", 5, 4).is_empty());
    }
}
