//! Reading one capped line from a connection.
//!
//! The async counterpart of [`nakama_schema::framing::BatchReader`]'s line reader: a line over
//! the cap is read to its end but not kept, so a producer cannot make the server buffer more than
//! the cap.
//!
//! Once a line has started, each read must bring new bytes within a progress timeout, so a
//! producer cannot hold a partial line (and its buffer) forever. Between lines there is no
//! timeout: a connection may sit idle, for example while it waits for a reply.

use std::io;
use std::time::Duration;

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
    /// A line that started but brought no new bytes within the progress timeout. What was read
    /// of it is discarded, and the rest of the stream should not be read.
    Stalled {
        /// The bytes of the line read before it stalled.
        size: usize,
    },
}

/// Reads the next line into `line` (cleared first), without its `\n`, or `None` at end of stream.
/// A final line without a `\n` still counts.
///
/// A line longer than `max` bytes (a trailing `\r` aside) is [`Line::TooLong`]; buffering stops
/// as soon as it passes the cap. A line that has started and then brings no new bytes for
/// `progress` is [`Line::Stalled`]. Waiting for a line to start never times out.
pub(super) async fn read_line<R>(
    reader: &mut R,
    line: &mut Vec<u8>,
    max: usize,
    progress: Duration,
) -> io::Result<Option<Line>>
where
    R: AsyncBufRead + Unpin,
{
    line.clear();
    let mut size: usize = 0;
    let mut too_long = false;
    let mut read_any = false;
    loop {
        let available = if read_any {
            match tokio::time::timeout(progress, reader.fill_buf()).await {
                Ok(available) => available?,
                Err(_) => return Ok(Some(Line::Stalled { size })),
            }
        } else {
            reader.fill_buf().await?
        };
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
    use tokio::io::{AsyncWriteExt, BufReader};

    use super::*;

    const PROGRESS: Duration = Duration::from_secs(30);

    /// A runtime whose clock is paused: it jumps straight to the next timer whenever every task
    /// is waiting, so timeouts fire in virtual time, without real waiting.
    fn paused_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .expect("runtime")
    }

    fn lines(input: &[u8], max: usize, capacity: usize) -> Vec<Result<Vec<u8>, usize>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let mut reader = tokio::io::BufReader::with_capacity(capacity, input);
            let mut line = Vec::new();
            let mut out = Vec::new();
            while let Some(found) = read_line(&mut reader, &mut line, max, PROGRESS)
                .await
                .expect("read")
            {
                out.push(match found {
                    Line::Complete => Ok(line.clone()),
                    Line::TooLong { size } => Err(size),
                    Line::Stalled { .. } => panic!("an in-memory reader never stalls"),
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

    #[test]
    fn a_partial_line_that_stops_making_progress_stalls() {
        paused_runtime().block_on(async {
            let (mut producer, server) = tokio::io::duplex(64);
            producer.write_all(b"half a li").await.unwrap();
            // The producer stays connected and sends nothing more.
            let mut reader = BufReader::new(server);
            let mut line = Vec::new();
            let begun = tokio::time::Instant::now();
            let found = read_line(&mut reader, &mut line, 100, PROGRESS)
                .await
                .unwrap();
            assert_eq!(found, Some(Line::Stalled { size: 9 }));
            assert!(begun.elapsed() >= PROGRESS);
            drop(producer);
        });
    }

    #[test]
    fn a_slow_line_that_keeps_making_progress_does_not_stall() {
        paused_runtime().block_on(async {
            let (mut producer, server) = tokio::io::duplex(64);
            let writer = tokio::spawn(async move {
                for chunk in [&b"a"[..], b"b", b"c\n"] {
                    producer.write_all(chunk).await.unwrap();
                    // Just under the timeout between chunks: three of them take longer than one
                    // timeout in all.
                    tokio::time::sleep(Duration::from_secs(29)).await;
                }
            });
            let mut reader = BufReader::new(server);
            let mut line = Vec::new();
            let found = read_line(&mut reader, &mut line, 100, PROGRESS)
                .await
                .unwrap();
            assert_eq!(found, Some(Line::Complete));
            assert_eq!(line, b"abc");
            writer.await.unwrap();
        });
    }

    #[test]
    fn an_idle_connection_between_lines_never_times_out() {
        paused_runtime().block_on(async {
            let (mut producer, server) = tokio::io::duplex(64);
            let writer = tokio::spawn(async move {
                // Idle far longer than the progress timeout, then send a whole line.
                tokio::time::sleep(PROGRESS * 1000).await;
                producer.write_all(b"late\n").await.unwrap();
            });
            let mut reader = BufReader::new(server);
            let mut line = Vec::new();
            let begun = tokio::time::Instant::now();
            let found = read_line(&mut reader, &mut line, 100, PROGRESS)
                .await
                .unwrap();
            assert_eq!(found, Some(Line::Complete));
            assert_eq!(line, b"late");
            assert!(begun.elapsed() >= PROGRESS * 1000);
            writer.await.unwrap();
        });
    }
}
