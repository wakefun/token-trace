//! Embedded Token Trace orbital brand icon loader and cached `256×256` bitmap provider.
//!
//! Decodes `assets/icon.png` (`1024×1024` RGBA) once inside a `OnceLock<Bitmap>` and
//! downscales it via a `4×4` premultiplied-alpha box filter to `256×256` so:
//! - Both native OS window icons and the `24×24` integrated titlebar mark share one cached
//!   `Bitmap` backing buffer and `Bitmap::key()` (keeping `cpui`'s mipmap cache warm).
//! - X11 `_NET_WM_ICON` payloads stay compact (`256×256` = 256 KB vs 4 MB).

use std::sync::OnceLock;

use cpui::Bitmap;

const ICON_PNG_BYTES: &[u8] = include_bytes!("../../../assets/icon.png");
const TARGET_SIZE: u32 = 256;

static BRAND_ICON: OnceLock<Bitmap> = OnceLock::new();

/// Returns the raw embedded `1024×1024` Token Trace brand icon PNG bytes.
pub fn icon_png_bytes() -> &'static [u8] {
    ICON_PNG_BYTES
}

/// Returns a static reference to the cached `256×256` Token Trace orbital brand icon.
pub fn brand_icon_bitmap() -> &'static Bitmap {
    BRAND_ICON.get_or_init(decode_brand_icon)
}

/// Returns a cheap `Arc`-backed clone of the cached `256×256` icon for `cpui::Options::icon`.
pub fn window_icon_bitmap() -> Bitmap {
    brand_icon_bitmap().clone()
}

fn decode_brand_icon() -> Bitmap {
    let decoded =
        Bitmap::from_png(ICON_PNG_BYTES).expect("embedded assets/icon.png must be a valid PNG");
    let (src_w, src_h) = decoded.size();
    assert_eq!(
        (src_w, src_h),
        (1024, 1024),
        "embedded assets/icon.png must be 1024x1024"
    );

    let downscaled = downscale_4x4_premultiplied(decoded.rgba(), src_w, src_h);
    Bitmap::from_rgba(TARGET_SIZE, TARGET_SIZE, downscaled)
        .expect("downscaled 256x256 icon RGBA buffer must match target dimensions")
}

/// Downscales an RGBA image by an exact factor of 4 on each axis using a premultiplied-alpha
/// `4×4` box filter to preserve crisp antialiasing without dark edge halos.
fn downscale_4x4_premultiplied(src: &[u8], src_w: u32, src_h: u32) -> Vec<u8> {
    debug_assert_eq!(src_w % 4, 0);
    debug_assert_eq!(src_h % 4, 0);
    debug_assert_eq!(src.len(), (src_w as usize) * (src_h as usize) * 4);

    let dst_w = (src_w / 4) as usize;
    let dst_h = (src_h / 4) as usize;
    let src_stride = (src_w as usize) * 4;
    let mut dst = vec![0u8; dst_w * dst_h * 4];

    for dy in 0..dst_h {
        let sy0 = dy * 4;
        for dx in 0..dst_w {
            let sx0 = dx * 4;
            let mut sum_r: u32 = 0;
            let mut sum_g: u32 = 0;
            let mut sum_b: u32 = 0;
            let mut sum_a: u32 = 0;

            for ky in 0..4 {
                let row_off = (sy0 + ky) * src_stride + sx0 * 4;
                for kx in 0..4 {
                    let off = row_off + kx * 4;
                    let r = u32::from(src[off]);
                    let g = u32::from(src[off + 1]);
                    let b = u32::from(src[off + 2]);
                    let a = u32::from(src[off + 3]);
                    sum_r += r * a;
                    sum_g += g * a;
                    sum_b += b * a;
                    sum_a += a;
                }
            }

            let out_off = (dy * dst_w + dx) * 4;
            let out_a = ((sum_a + 8) / 16).min(255) as u8;
            if out_a == 0 || sum_a == 0 {
                dst[out_off..out_off + 4].copy_from_slice(&[0, 0, 0, 0]);
            } else {
                let half = sum_a / 2;
                dst[out_off] = ((sum_r + half) / sum_a).min(255) as u8;
                dst[out_off + 1] = ((sum_g + half) / sum_a).min(255) as u8;
                dst[out_off + 2] = ((sum_b + half) / sum_a).min(255) as u8;
                dst[out_off + 3] = out_a;
            }
        }
    }

    dst
}

#[cfg(test)]
mod tests {
    use super::*;

    #[path = "../../../win_res.rs"]
    mod win_res;

    const ICON_ICO_BYTES: &[u8] = include_bytes!("../../../assets/icon.ico");

    #[test]
    fn icon_png_bytes_has_valid_png_signature() {
        let bytes = icon_png_bytes();
        assert!(
            bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "embedded icon must begin with the 8-byte PNG signature"
        );
        assert!(
            bytes.len() > 1024,
            "embedded 1024x1024 PNG icon should have non-trivial byte length"
        );
    }

    #[test]
    fn brand_icon_decodes_to_256x256_with_non_empty_alpha_and_stable_cache() {
        let first = brand_icon_bitmap();
        let second = brand_icon_bitmap();
        let win = window_icon_bitmap();

        assert_eq!(first.size(), (256, 256));
        assert_eq!(win.size(), (256, 256));
        assert_eq!(first.rgba().len(), 256 * 256 * 4);

        // OnceLock returns the exact same static Bitmap reference and Arc pixel buffer.
        assert!(std::ptr::eq(first, second));
        assert!(std::ptr::eq(first.rgba().as_ptr(), win.rgba().as_ptr()));

        // Verify both visible opaque/translucent orbital mark pixels and transparent corners exist.
        let mut opaque_or_visible = 0usize;
        let mut transparent = 0usize;
        for px in first.rgba().as_chunks::<4>().0 {
            if px[3] > 0 {
                opaque_or_visible += 1;
            } else {
                transparent += 1;
            }
        }
        assert!(
            opaque_or_visible > 10_000,
            "expected substantial non-empty alpha coverage in 256x256 icon, got {opaque_or_visible}"
        );
        assert!(
            transparent > 1_000,
            "expected transparent background around orbital mark, got {transparent}"
        );
    }

    #[test]
    fn premultiplied_4x4_downscale_avoids_dark_halos_on_transparent_edges() {
        // Half opaque pure red (255, 0, 0, 255) + half fully transparent black (0, 0, 0, 0)
        let mut block = Vec::with_capacity(16 * 4);
        for i in 0..16 {
            if i < 8 {
                block.extend_from_slice(&[255, 0, 0, 255]);
            } else {
                block.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
        let out = downscale_4x4_premultiplied(&block, 4, 4);
        assert_eq!(out, vec![255, 0, 0, 128]);
    }

    #[test]
    fn win32_res_packer_emits_dword_aligned_icon_and_group_records() {
        let res = win_res::pack_ico_to_res(ICON_ICO_BYTES).expect("assets/icon.ico must pack");
        assert_eq!(res.len() % 4, 0, ".res total length must be 4-byte aligned");
        assert!(res.len() > 32);
        assert_eq!(&res[..32], &win_res::EMPTY_RES_HEADER);

        let ico_count = u16::from_le_bytes([ICON_ICO_BYTES[4], ICON_ICO_BYTES[5]]);
        assert_eq!(ico_count, 7, "assets/icon.ico must contain 7 frames");

        let mut offset = 32usize;
        let mut icon_records = 0usize;
        let mut group_records = 0usize;

        while offset < res.len() {
            assert_eq!(
                offset % 4,
                0,
                "record header at {offset} not 4-byte aligned"
            );
            assert!(offset + 32 <= res.len(), "truncated record header");

            let data_size =
                u32::from_le_bytes(res[offset..offset + 4].try_into().unwrap()) as usize;
            let header_size =
                u32::from_le_bytes(res[offset + 4..offset + 8].try_into().unwrap()) as usize;
            assert_eq!(header_size, 32);

            let type_marker = u16::from_le_bytes([res[offset + 8], res[offset + 9]]);
            let type_ord = u16::from_le_bytes([res[offset + 10], res[offset + 11]]);
            let name_marker = u16::from_le_bytes([res[offset + 12], res[offset + 13]]);
            let name_ord = u16::from_le_bytes([res[offset + 14], res[offset + 15]]);
            let mem_flags = u16::from_le_bytes([res[offset + 20], res[offset + 21]]);
            let lang_id = u16::from_le_bytes([res[offset + 22], res[offset + 23]]);

            assert_eq!(type_marker, 0xFFFF);
            assert_eq!(name_marker, 0xFFFF);
            assert_eq!(lang_id, win_res::LANG_EN_US);

            let data_start = offset + header_size;
            let data_end = data_start + data_size;
            assert!(data_end <= res.len(), "truncated record payload");
            let data = &res[data_start..data_end];

            let pad = (4 - (data_size % 4)) % 4;
            let next_offset = data_end + pad;
            assert!(next_offset <= res.len());
            assert!(
                res[data_end..next_offset].iter().all(|&b| b == 0),
                "padding bytes after record at {offset} must be zero"
            );

            match type_ord {
                win_res::RT_ICON => {
                    icon_records += 1;
                    assert_eq!(name_ord, icon_records as u16);
                    assert_eq!(mem_flags, win_res::RT_ICON_MEMORY_FLAGS);

                    let dir_off = 6 + (icon_records - 1) * 16;
                    let expected_size = u32::from_le_bytes(
                        ICON_ICO_BYTES[dir_off + 8..dir_off + 12]
                            .try_into()
                            .unwrap(),
                    ) as usize;
                    let expected_off = u32::from_le_bytes(
                        ICON_ICO_BYTES[dir_off + 12..dir_off + 16]
                            .try_into()
                            .unwrap(),
                    ) as usize;
                    assert_eq!(
                        data,
                        &ICON_ICO_BYTES[expected_off..expected_off + expected_size]
                    );
                }
                win_res::RT_GROUP_ICON => {
                    group_records += 1;
                    assert_eq!(name_ord, 1);
                    assert_eq!(mem_flags, win_res::RT_GROUP_ICON_MEMORY_FLAGS);
                    assert_eq!(data.len(), 6 + usize::from(ico_count) * 14);
                    assert_eq!(u16::from_le_bytes([data[0], data[1]]), 0);
                    assert_eq!(u16::from_le_bytes([data[2], data[3]]), 1);
                    assert_eq!(u16::from_le_bytes([data[4], data[5]]), ico_count);

                    for idx in 0..usize::from(ico_count) {
                        let ico_entry = &ICON_ICO_BYTES[6 + idx * 16..6 + idx * 16 + 12];
                        let grp_entry = &data[6 + idx * 14..6 + (idx + 1) * 14];
                        assert_eq!(&grp_entry[..12], ico_entry);
                        assert_eq!(
                            u16::from_le_bytes([grp_entry[12], grp_entry[13]]),
                            (idx + 1) as u16
                        );
                    }
                }
                other => panic!("unexpected resource type ordinal: {other}"),
            }

            offset = next_offset;
        }

        assert_eq!(icon_records, usize::from(ico_count));
        assert_eq!(group_records, 1);
    }

    #[test]
    fn win32_res_packer_pads_unaligned_payloads_and_rejects_invalid_ico() {
        // Synthetic 1-frame ICO with 5-byte payload (unaligned mod 4) to exercise DWORD padding.
        let mut synthetic = Vec::new();
        synthetic.extend_from_slice(&0u16.to_le_bytes()); // reserved
        synthetic.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
        synthetic.extend_from_slice(&1u16.to_le_bytes()); // count = 1
        synthetic.extend_from_slice(&[16, 16, 0, 0]);
        synthetic.extend_from_slice(&1u16.to_le_bytes());
        synthetic.extend_from_slice(&32u16.to_le_bytes());
        synthetic.extend_from_slice(&5u32.to_le_bytes()); // dwBytesInRes = 5
        synthetic.extend_from_slice(&22u32.to_le_bytes()); // dwImageOffset = 6 + 16
        synthetic.extend_from_slice(&[1, 2, 3, 4, 5]);

        let res = win_res::pack_ico_to_res(&synthetic).expect("synthetic ICO should pack");
        assert_eq!(res.len() % 4, 0);
        // Header (32) + RT_ICON (32 + 5 + 3 pad = 40) + RT_GROUP_ICON (32 + 20 = 52) = 124
        assert_eq!(res.len(), 32 + 40 + 52);
        assert_eq!(&res[32 + 32 + 5..32 + 40], &[0, 0, 0]);

        // Reject invalid idType (CUR = 2)
        let mut bad_type = synthetic.clone();
        bad_type[2] = 2;
        assert!(win_res::pack_ico_to_res(&bad_type).is_err());

        // Reject truncated payload
        synthetic.pop();
        assert!(win_res::pack_ico_to_res(&synthetic).is_err());
    }
}
