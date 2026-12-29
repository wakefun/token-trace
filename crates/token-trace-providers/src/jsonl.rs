use std::io::{BufRead, BufReader};
use std::ops::ControlFlow;
use std::path::Path;

use crate::safe_fs::open_read_shared;

/// Maximum bytes read for a single JSONL line (`2 MiB`).
pub const MAX_JSONL_LINE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum total bytes scanned from a single JSONL file (`64 MiB`).
pub const MAX_JSONL_FILE_BYTES: usize = 64 * 1024 * 1024;

/// Summary returned after scanning a JSONL file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JsonlScanStats {
    pub parsed_lines: usize,
    pub skipped_malformed_lines: usize,
    pub skipped_oversized_lines: usize,
}

/// Fault-tolerant, bounded JSONL line scanner using Windows shared read handles.
///
/// Survives truncated trailing lines (common during live harness writes) and skips
/// lines exceeding `MAX_JSONL_LINE_BYTES` without panicking or aborting the scan.
pub fn scan_jsonl_file<F>(path: &Path, mut on_value: F) -> std::io::Result<JsonlScanStats>
where
    F: FnMut(serde_json::Value) -> ControlFlow<()>,
{
    let file = open_read_shared(path)?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut stats = JsonlScanStats::default();
    let mut buf = Vec::with_capacity(4096);
    let mut total_bytes: usize = 0;

    loop {
        buf.clear();
        let n = read_bounded_line(&mut reader, &mut buf, MAX_JSONL_LINE_BYTES)?;
        if n == 0 {
            break;
        }
        total_bytes = total_bytes.saturating_add(n);
        if total_bytes > MAX_JSONL_FILE_BYTES {
            break;
        }

        if buf.len() > MAX_JSONL_LINE_BYTES {
            stats.skipped_oversized_lines += 1;
            continue;
        }

        let trimmed = trim_ascii_whitespace(&buf);
        if trimmed.is_empty() {
            continue;
        }

        match serde_json::from_slice::<serde_json::Value>(trimmed) {
            Ok(val) => {
                stats.parsed_lines += 1;
                if matches!(on_value(val), ControlFlow::Break(())) {
                    break;
                }
            }
            Err(_) => {
                stats.skipped_malformed_lines += 1;
            }
        }
    }

    Ok(stats)
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_line_bytes: usize,
) -> std::io::Result<usize> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        let newline_pos = available.iter().position(|&b| b == b'\n');
        let take_len = newline_pos.map_or(available.len(), |idx| idx + 1);
        total += take_len;
        if buf.len() <= max_line_bytes {
            let room = (max_line_bytes + 1).saturating_sub(buf.len());
            let copy_len = take_len.min(room);
            buf.extend_from_slice(&available[..copy_len]);
        }
        reader.consume(take_len);
        if newline_pos.is_some() {
            return Ok(total);
        }
    }
}

fn trim_ascii_whitespace(mut slice: &[u8]) -> &[u8] {
    while let Some(&first) = slice.first() {
        if first.is_ascii_whitespace() {
            slice = &slice[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = slice.last() {
        if last.is_ascii_whitespace() {
            slice = &slice[..slice.len() - 1];
        } else {
            break;
        }
    }
    slice
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn jsonl_scanner_survives_truncated_trailing_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transcript.jsonl");
        {
            let mut f = std::fs::File::create(&path).unwrap();
            writeln!(f, r#"{{"type":"USER_INPUT","text":"hello"}}"#).unwrap();
            writeln!(f, r#"{{"type":"LLM_CALL","tokens":123}}"#).unwrap();
            write!(f, r#"{{"type":"TRUNCATED","partial":"#).unwrap();
        }

        let mut types = Vec::new();
        let stats = scan_jsonl_file(&path, |val| {
            if let Some(t) = val.get("type").and_then(|v| v.as_str()) {
                types.push(t.to_string());
            }
            ControlFlow::Continue(())
        })
        .unwrap();

        assert_eq!(types, vec!["USER_INPUT", "LLM_CALL"]);
        assert_eq!(stats.parsed_lines, 2);
        assert_eq!(stats.skipped_malformed_lines, 1);
    }
}
