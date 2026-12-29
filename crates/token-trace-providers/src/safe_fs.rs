use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;

/// Windows sharing flags (`FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`).
#[cfg(windows)]
pub const WIN_SHARE_ALL: u32 = 0x01 | 0x02 | 0x04;

/// Opens a file strictly for reading with full shared access on Windows
/// (`FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`) so running AI Harnesses
/// can concurrently write, flush, rename, or unlink without `ERROR_SHARING_VIOLATION`.
pub fn open_read_shared(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        opts.share_mode(WIN_SHARE_ALL);
    }
    opts.open(path)
}

/// Reads an entire file using a shared handle, enforcing a hard upper byte bound.
pub fn read_bytes_bounded(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let file = open_read_shared(path)?;
    let meta_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if meta_len > max_bytes as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds max size bound ({meta_len} > {max_bytes})"),
        ));
    }
    let cap = (meta_len as usize).min(max_bytes);
    let mut buf = Vec::with_capacity(cap);
    let mut limited = file.take((max_bytes as u64).saturating_add(1));
    limited.read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file grew past max size bound ({max_bytes}) while reading"),
        ));
    }
    Ok(buf)
}

/// Reads up to `max_bytes` from the start of a file using a shared handle.
pub fn read_prefix_bytes(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let file = open_read_shared(path)?;
    let mut buf = Vec::with_capacity(max_bytes);
    file.take(max_bytes as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Copies a source file to `dst` in `64 KiB` chunks using shared read access, enforcing `max_bytes`.
pub fn copy_file_chunked_shared(src: &Path, dst: &Path, max_bytes: u64) -> io::Result<u64> {
    let mut reader = open_read_shared(src)?;
    let mut writer = File::create(dst)?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total: u64 = 0;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("source file exceeded staging cap of {max_bytes} bytes during copy"),
            ));
        }
        writer.write_all(&buf[..n])?;
    }
    writer.flush()?;
    Ok(total)
}

/// Strips the Windows extended-length path prefix (`\\?\` or `\\?\UNC\`) produced by `fs::canonicalize`.
pub fn strip_windows_verbatim_prefix(path_str: &str) -> String {
    if let Some(rest) = path_str.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path_str.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path_str.to_string()
    }
}

/// Canonicalizes a path if it exists and strips Windows `\\?\` verbatim prefixes.
pub fn canonical_path_clean(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    PathBuf::from(strip_windows_verbatim_prefix(&resolved.to_string_lossy()))
}

/// Returns a clean canonical string key for a path (strips `\\?\`).
pub fn canonical_path_string(path: &Path) -> String {
    canonical_path_clean(path).to_string_lossy().into_owned()
}

/// Builds a SQLite `file:` URI safe for `SQLITE_OPEN_URI` on both Windows and Unix.
///
/// Specifically:
/// - Strips Windows `\\?\` prefixes returned by `std::fs::canonicalize`.
/// - Normalizes `\` separators to `/`.
/// - Percent-encodes `%`, `?`, `#`, spaces, and control characters.
/// - Prepends `file:///` for Windows drive paths (`C:/...`) and `file://` for POSIX absolute paths (`/...`).
pub fn path_to_sqlite_file_uri(path: &Path, immutable: bool) -> String {
    let raw = strip_windows_verbatim_prefix(&path.to_string_lossy());
    let forward = raw.replace('\\', "/");

    let mut encoded = String::with_capacity(forward.len() + 32);
    if forward.starts_with("//") {
        // UNC path //server/share/...
        encoded.push_str("file:");
        percent_encode_uri_path(&forward, &mut encoded);
    } else if forward.starts_with('/') {
        // Unix absolute path
        encoded.push_str("file://");
        percent_encode_uri_path(&forward, &mut encoded);
    } else {
        // Windows drive path (e.g. C:/Users/...)
        encoded.push_str("file:///");
        percent_encode_uri_path(&forward, &mut encoded);
    }

    if immutable {
        encoded.push_str("?mode=ro&immutable=1");
    } else {
        encoded.push_str("?mode=ro");
    }
    encoded
}

fn percent_encode_uri_path(input: &str, out: &mut String) {
    for b in input.bytes() {
        let should_encode = matches!(b, b'%' | b'?' | b'#' | b' ' | b';' | b'"' | b'<' | b'>')
            || b < 0x20
            || b == 0x7f;
        if should_encode {
            use std::fmt::Write as _;
            let _ = write!(out, "%{b:02X}");
        } else {
            out.push(b as char);
        }
    }
}

/// Percent-decodes a `file:///` workspace URI into a clean native filesystem path.
pub fn decode_file_uri_to_native_path(uri: &str) -> String {
    let trimmed = uri.trim();
    let stripped = if let Some(rest) = trimmed.strip_prefix("file:///") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        rest
    } else {
        trimmed
    };

    let decoded = percent_decode_utf8(stripped);
    // On Windows, `c:/workspace/foo` or `/c:/workspace/foo` -> `C:\workspace\foo`
    let cleaned = decoded.strip_prefix('/').unwrap_or(&decoded);
    let bytes = cleaned.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_uppercase();
        let rest = &cleaned[1..];
        let mut native = format!("{drive}{rest}");
        #[cfg(windows)]
        {
            native = native.replace('/', "\\");
        }
        return native;
    }

    if trimmed.starts_with("file:///") && !decoded.starts_with('/') {
        format!("/{decoded}")
    } else {
        decoded
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Extracts `(byte_size, mtime_nanos)` from a file path if it exists.
pub fn file_size_and_mtime_ns(path: &Path) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let size = meta.len();
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0);
    Some((size, mtime_ns))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_uri_strips_windows_verbatim_prefix_and_encodes_special_chars() {
        let p = Path::new(r"\\?\C:\Users\alice\My Folder\conv #1%?.db");
        let uri = path_to_sqlite_file_uri(p, true);
        assert_eq!(
            uri,
            "file:///C:/Users/alice/My%20Folder/conv%20%231%25%3F.db?mode=ro&immutable=1"
        );

        let unc = Path::new(r"\\?\UNC\server\share\test.db");
        assert_eq!(
            path_to_sqlite_file_uri(unc, false),
            "file://server/share/test.db?mode=ro"
        );
    }

    #[test]
    fn decodes_antigravity_workspace_file_uri() {
        let decoded = decode_file_uri_to_native_path("file:///c%3A/workspace/token-trace");
        #[cfg(windows)]
        assert_eq!(decoded, r"C:\workspace\token-trace");
        #[cfg(not(windows))]
        assert_eq!(decoded, "C:/workspace/token-trace");
    }

    #[test]
    fn shared_read_coexists_with_concurrent_writer() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("active.log");
        let mut writer = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&file_path)
            .unwrap();
        writer.write_all(b"hello world").unwrap();
        writer.flush().unwrap();

        // Reading while writer keeps an open handle must succeed without sharing violation
        let data = read_bytes_bounded(&file_path, 1024).unwrap();
        assert_eq!(data, b"hello world");
    }
}
