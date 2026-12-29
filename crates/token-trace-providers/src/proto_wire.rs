//! Bounded, zero-dependency Protobuf wire decoder supporting varints, fixed 32/64,
//! length-delimited bytes/submessages, and both unpacked and packed repeated varint arrays.

/// Maximum Protobuf message size decoded (`16 MiB`).
pub const MAX_PROTO_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum submessage recursion depth.
pub const MAX_PROTO_DEPTH: usize = 16;

/// Decoded Protobuf wire value referencing the underlying byte slice without copying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireValue<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

impl<'a> WireValue<'a> {
    #[inline]
    pub fn as_u64(self) -> Option<u64> {
        match self {
            WireValue::Varint(v) => Some(v),
            WireValue::Fixed64(v) => Some(v),
            WireValue::Fixed32(v) => Some(v as u64),
            WireValue::Bytes(_) => None,
        }
    }

    #[inline]
    pub fn as_i64(self) -> Option<i64> {
        self.as_u64().map(|v| v as i64)
    }

    #[inline]
    pub fn as_bytes(self) -> Option<&'a [u8]> {
        match self {
            WireValue::Bytes(b) => Some(b),
            _ => None,
        }
    }

    #[inline]
    pub fn as_str(self) -> Option<&'a str> {
        self.as_bytes().and_then(|b| std::str::from_utf8(b).ok())
    }

    #[inline]
    pub fn as_string_lossy(self) -> Option<String> {
        self.as_bytes()
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

/// One decoded Protobuf wire field `(field_number, value)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireField<'a> {
    pub field_number: u32,
    pub value: WireValue<'a>,
}

/// Fault-tolerant bounded iterator over raw Protobuf wire fields.
/// Stops cleanly without panicking if bytes are truncated or wire types are unsupported.
pub struct WireIter<'a> {
    data: &'a [u8],
    pos: usize,
}

/// Creates a bounded `WireIter` over `bytes`. Returns an empty iterator if size or depth exceeds bounds.
pub fn iter_fields(bytes: &[u8], depth: usize) -> WireIter<'_> {
    if depth > MAX_PROTO_DEPTH || bytes.len() > MAX_PROTO_MESSAGE_BYTES {
        WireIter { data: &[], pos: 0 }
    } else {
        WireIter {
            data: bytes,
            pos: 0,
        }
    }
}

impl<'a> Iterator for WireIter<'a> {
    type Item = WireField<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.data.len() {
            return None;
        }
        let (tag, next_pos) = read_varint(self.data, self.pos)?;
        self.pos = next_pos;

        let field_number = (tag >> 3) as u32;
        let wire_type = (tag & 0x07) as u8;
        if field_number == 0 {
            self.pos = self.data.len();
            return None;
        }

        let value = match wire_type {
            0 => {
                let (v, p) = read_varint(self.data, self.pos)?;
                self.pos = p;
                WireValue::Varint(v)
            }
            1 => {
                if self.pos.saturating_add(8) > self.data.len() {
                    self.pos = self.data.len();
                    return None;
                }
                let slice: [u8; 8] = self.data[self.pos..self.pos + 8].try_into().ok()?;
                self.pos += 8;
                WireValue::Fixed64(u64::from_le_bytes(slice))
            }
            2 => {
                let (len_u64, p) = read_varint(self.data, self.pos)?;
                let len = usize::try_from(len_u64).ok()?;
                if len > MAX_PROTO_MESSAGE_BYTES || p.saturating_add(len) > self.data.len() {
                    self.pos = self.data.len();
                    return None;
                }
                let bytes = &self.data[p..p + len];
                self.pos = p + len;
                WireValue::Bytes(bytes)
            }
            5 => {
                if self.pos.saturating_add(4) > self.data.len() {
                    self.pos = self.data.len();
                    return None;
                }
                let slice: [u8; 4] = self.data[self.pos..self.pos + 4].try_into().ok()?;
                self.pos += 4;
                WireValue::Fixed32(u32::from_le_bytes(slice))
            }
            _ => {
                // Unknown or deprecated group wire type; terminate cleanly without panicking.
                self.pos = self.data.len();
                return None;
            }
        };

        Some(WireField {
            field_number,
            value,
        })
    }
}

/// Reads an unsigned LEB128 varint starting at `pos` (at most 10 bytes).
pub fn read_varint(data: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    for _ in 0..10 {
        let byte = *data.get(pos)?;
        pos += 1;
        result |= ((byte & 0x7f) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Some((result, pos));
        }
        shift += 7;
    }
    None
}

/// Decodes a packed repeated varint buffer (wire type 2) into individual `u64` values,
/// tolerating trailing truncation safely.
pub fn decode_packed_varints(bytes: &[u8]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        let Some((val, next_pos)) = read_varint(bytes, pos) else {
            break;
        };
        out.push(val);
        pos = next_pos;
    }
    out
}

/// Decodes a standard `google.protobuf.Timestamp` message (`.1` seconds, `.2` nanos) into epoch milliseconds.
pub fn decode_timestamp_ms(bytes: &[u8], depth: usize) -> Option<i64> {
    let mut seconds: Option<i64> = None;
    let mut nanos: i64 = 0;
    for f in iter_fields(bytes, depth) {
        match f.field_number {
            1 => seconds = f.value.as_i64(),
            2 => nanos = f.value.as_i64().unwrap_or(0),
            _ => {}
        }
    }
    let sec = seconds?;
    sec.checked_mul(1000)
        .and_then(|ms| ms.checked_add(nanos / 1_000_000))
}

/// Decodes a standard `google.protobuf.Duration` message (`.1` seconds, `.2` nanos) into non-negative milliseconds.
pub fn decode_duration_ms(bytes: &[u8], depth: usize) -> Option<u64> {
    let mut saw_any = false;
    let mut seconds: i64 = 0;
    let mut nanos: i64 = 0;
    for f in iter_fields(bytes, depth) {
        match f.field_number {
            1 => {
                if let Some(s) = f.value.as_i64() {
                    seconds = s;
                    saw_any = true;
                }
            }
            2 => {
                if let Some(n) = f.value.as_i64() {
                    nanos = n;
                    saw_any = true;
                }
            }
            _ => {}
        }
    }
    if !saw_any {
        return None;
    }
    let total_ms = seconds
        .saturating_mul(1000)
        .saturating_add(nanos / 1_000_000);
    if total_ms < 0 {
        None
    } else {
        Some(total_ms as u64)
    }
}

/// Encoding helpers primarily used by fixture tests across crates.
pub mod encode {
    pub fn push_varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    pub fn push_varint_field(out: &mut Vec<u8>, field_number: u32, v: u64) {
        push_varint(out, (field_number as u64) << 3);
        push_varint(out, v);
    }

    pub fn push_bytes_field(out: &mut Vec<u8>, field_number: u32, data: &[u8]) {
        push_varint(out, ((field_number as u64) << 3) | 2);
        push_varint(out, data.len() as u64);
        out.extend_from_slice(data);
    }

    pub fn push_string_field(out: &mut Vec<u8>, field_number: u32, s: &str) {
        push_bytes_field(out, field_number, s.as_bytes());
    }

    pub fn push_packed_varints_field(out: &mut Vec<u8>, field_number: u32, vals: &[u64]) {
        let mut buf = Vec::new();
        for &v in vals {
            push_varint(&mut buf, v);
        }
        push_bytes_field(out, field_number, &buf);
    }

    pub fn encode_timestamp(seconds: i64, nanos: i32) -> Vec<u8> {
        let mut buf = Vec::new();
        push_varint_field(&mut buf, 1, seconds as u64);
        if nanos != 0 {
            push_varint_field(&mut buf, 2, nanos as u64);
        }
        buf
    }

    pub fn encode_duration(seconds: i64, nanos: i32) -> Vec<u8> {
        encode_timestamp(seconds, nanos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_both_packed_and_unpacked_repeated_varints() {
        let mut unpacked = Vec::new();
        encode::push_varint_field(&mut unpacked, 2, 10);
        encode::push_varint_field(&mut unpacked, 2, 11);
        encode::push_varint_field(&mut unpacked, 2, 300);

        let mut packed = Vec::new();
        encode::push_packed_varints_field(&mut packed, 2, &[10, 11, 300]);

        let extract = |buf: &[u8]| -> Vec<u64> {
            let mut out = Vec::new();
            for f in iter_fields(buf, 0) {
                if f.field_number == 2 {
                    match f.value {
                        WireValue::Varint(v) => out.push(v),
                        WireValue::Bytes(b) => out.extend(decode_packed_varints(b)),
                        _ => {}
                    }
                }
            }
            out
        };

        assert_eq!(extract(&unpacked), vec![10, 11, 300]);
        assert_eq!(extract(&packed), vec![10, 11, 300]);
    }

    #[test]
    fn survives_truncated_and_excessive_depth_messages() {
        let mut msg = Vec::new();
        encode::push_string_field(&mut msg, 1, "valid-title");
        // Append a truncated length-delimited field claiming 999 bytes
        encode::push_varint(&mut msg, (2 << 3) | 2);
        encode::push_varint(&mut msg, 999);
        msg.extend_from_slice(&[1, 2, 3]);

        let fields: Vec<_> = iter_fields(&msg, 0).collect();
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].field_number, 1);
        assert_eq!(fields[0].value.as_str(), Some("valid-title"));

        // Depth cap enforced
        assert_eq!(iter_fields(&msg, MAX_PROTO_DEPTH + 1).count(), 0);
    }

    #[test]
    fn decodes_timestamp_and_duration_ms() {
        let ts = encode::encode_timestamp(1_778_400_000, 250_000_000);
        assert_eq!(decode_timestamp_ms(&ts, 0), Some(1_778_400_000_250));

        let dur = encode::encode_duration(2, 450_000_000);
        assert_eq!(decode_duration_ms(&dur, 0), Some(2_450));
    }
}
