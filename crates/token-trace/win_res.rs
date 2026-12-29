//! Pure-Rust Win32 32-bit binary resource (`.res`) packer for `.ico` icon files.
//!
//! Shared between `build.rs` and unit tests in `src/icon.rs` so the exact byte-level
//! resource format linked into `token-trace.exe` is covered by `cargo test`.

/// Standard 32-byte leading null resource header required at offset 0 of a 32-bit `.res` file.
pub const EMPTY_RES_HEADER: [u8; 32] = [
    0x00, 0x00, 0x00, 0x00, // DataSize = 0
    0x20, 0x00, 0x00, 0x00, // HeaderSize = 32
    0xFF, 0xFF, 0x00, 0x00, // TYPE = ordinal 0
    0xFF, 0xFF, 0x00, 0x00, // NAME = ordinal 0
    0x00, 0x00, 0x00, 0x00, // DataVersion = 0
    0x00, 0x00, // MemoryFlags = 0
    0x00, 0x00, // LanguageId = 0
    0x00, 0x00, 0x00, 0x00, // Version = 0
    0x00, 0x00, 0x00, 0x00, // Characteristics = 0
];

/// Win32 resource type ordinal for `RT_ICON`.
pub const RT_ICON: u16 = 3;
/// Win32 resource type ordinal for `RT_GROUP_ICON`.
pub const RT_GROUP_ICON: u16 = 14;

/// Standard `rc.exe` memory flags for `RT_ICON` (`MOVEABLE | DISCARDABLE`).
pub const RT_ICON_MEMORY_FLAGS: u16 = 0x1010;
/// Standard `rc.exe` memory flags for `RT_GROUP_ICON` (`MOVEABLE | PURE | DISCARDABLE`).
pub const RT_GROUP_ICON_MEMORY_FLAGS: u16 = 0x1030;
/// US English language ID (`MAKELANGID(LANG_ENGLISH, SUBLANG_ENGLISH_US)`).
pub const LANG_EN_US: u16 = 0x0409;

/// Packs a validated `.ico` byte slice into a 4-byte-aligned 32-bit Win32 `.res` byte vector
/// containing `RT_ICON` ordinals `1..=N` and `RT_GROUP_ICON` ordinal `1`.
pub fn pack_ico_to_res(ico: &[u8]) -> Result<Vec<u8>, String> {
    if ico.len() < 6 {
        return Err(format!(
            "invalid .ico: header truncated ({} bytes < 6)",
            ico.len()
        ));
    }

    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let id_type = u16::from_le_bytes([ico[2], ico[3]]);
    let id_count = u16::from_le_bytes([ico[4], ico[5]]);

    if reserved != 0 {
        return Err(format!(
            "invalid .ico: idReserved must be 0, got {reserved}"
        ));
    }
    if id_type != 1 {
        return Err(format!("invalid .ico: idType must be 1, got {id_type}"));
    }
    if id_count == 0 {
        return Err("invalid .ico: idCount must be >= 1".to_string());
    }

    let dir_end = 6usize
        .checked_add(usize::from(id_count) * 16)
        .ok_or_else(|| "invalid .ico: directory size overflow".to_string())?;
    if ico.len() < dir_end {
        return Err(format!(
            "invalid .ico: directory truncated ({} bytes < {dir_end})",
            ico.len()
        ));
    }

    let mut out =
        Vec::with_capacity(EMPTY_RES_HEADER.len() + ico.len() + usize::from(id_count) * 48 + 128);
    out.extend_from_slice(&EMPTY_RES_HEADER);

    // GRPICONDIR payload: 6-byte header + N * 14-byte packed GRPICONDIRENTRY records.
    let mut group_icon = Vec::with_capacity(6 + usize::from(id_count) * 14);
    group_icon.extend_from_slice(&0u16.to_le_bytes()); // idReserved = 0
    group_icon.extend_from_slice(&1u16.to_le_bytes()); // idType = 1
    group_icon.extend_from_slice(&id_count.to_le_bytes()); // idCount = N

    for idx in 0..usize::from(id_count) {
        let entry_off = 6 + idx * 16;
        let entry = &ico[entry_off..entry_off + 16];

        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let image_offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);

        if bytes_in_res == 0 {
            return Err(format!(
                "invalid .ico: entry #{} has zero byte size",
                idx + 1
            ));
        }

        let start = usize::try_from(image_offset)
            .map_err(|_| format!("invalid .ico: entry #{} offset overflow", idx + 1))?;
        let len = usize::try_from(bytes_in_res)
            .map_err(|_| format!("invalid .ico: entry #{} size overflow", idx + 1))?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| format!("invalid .ico: entry #{} end offset overflow", idx + 1))?;

        if start < dir_end || end > ico.len() {
            return Err(format!(
                "invalid .ico: entry #{} data slice {start}..{end} out of bounds (dir_end={dir_end}, len={})",
                idx + 1,
                ico.len()
            ));
        }

        let icon_ordinal = (idx + 1) as u16;
        write_res_record(
            &mut out,
            RT_ICON,
            icon_ordinal,
            RT_ICON_MEMORY_FLAGS,
            LANG_EN_US,
            &ico[start..end],
        )?;

        // GRPICONDIRENTRY: first 12 bytes of ICONDIRENTRY + 2-byte nID ordinal.
        group_icon.extend_from_slice(&entry[..12]);
        group_icon.extend_from_slice(&icon_ordinal.to_le_bytes());
    }

    write_res_record(
        &mut out,
        RT_GROUP_ICON,
        1,
        RT_GROUP_ICON_MEMORY_FLAGS,
        LANG_EN_US,
        &group_icon,
    )?;

    Ok(out)
}

fn write_res_record(
    out: &mut Vec<u8>,
    type_ordinal: u16,
    name_ordinal: u16,
    memory_flags: u16,
    language_id: u16,
    data: &[u8],
) -> Result<(), String> {
    let data_size = u32::try_from(data.len())
        .map_err(|_| "Win32 resource record exceeds u32::MAX bytes".to_string())?;
    let header_size: u32 = 32;

    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&header_size.to_le_bytes());
    // Ordinal TYPE: 0xFFFF followed by 16-bit resource type ID.
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&type_ordinal.to_le_bytes());
    // Ordinal NAME: 0xFFFF followed by 16-bit resource name ID.
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&name_ordinal.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&memory_flags.to_le_bytes()); // MemoryFlags
    out.extend_from_slice(&language_id.to_le_bytes()); // LanguageId
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics

    out.extend_from_slice(data);

    // Pad payload to 4-byte DWORD boundary so the next RESOURCEHEADER is aligned.
    let pad = (4 - (data.len() % 4)) % 4;
    for _ in 0..pad {
        out.push(0);
    }

    Ok(())
}
