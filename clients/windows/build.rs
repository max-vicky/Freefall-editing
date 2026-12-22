//! Repack the original AppIcon.icns as the Windows executable's icon.
//! The .res layout is a sequence of DWORD-aligned RESOURCEHEADER records.
//! Writing them here needs no new dependency, installed rc.exe, or generated
//! binary in the checkout, including on the non-Windows CI builders.
//! https://learn.microsoft.com/windows/win32/menurc/resource-file-formats

use std::{env, fs, path::PathBuf};

const APP_ICON: &str = "../../app/Resources/AppIcon.icns";

fn main() {
    println!("cargo:rerun-if-changed={APP_ICON}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let icon = fs::read(APP_ICON).expect("Freefall app icon");
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app-icon.res");
    fs::write(&path, resources(&icon)).expect("write the Freefall icon resource");
    println!("cargo:rustc-link-arg-bin=freefall-app={}", path.display());
}

fn read_be(bytes: &[u8]) -> usize {
    u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize
}

fn resources(icns: &[u8]) -> Vec<u8> {
    assert_eq!(&icns[..4], b"icns");
    assert_eq!(read_be(&icns[4..]), icns.len());
    let mut entries = Vec::new();
    let mut rest = &icns[8..];
    while !rest.is_empty() {
        let size = read_be(&rest[4..]);
        let data = &rest[8..size];
        match &rest[..4] {
            b"ic04" => entries.push((16, small_icon(data))),
            // These are the exact PNGs shipped by the Mac app, including
            // transparency. Windows icon dimensions are capped at 256.
            b"ic11" | b"ic12" | b"ic07" | b"ic08" => {
                assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
                let side = read_be(&data[16..]);
                assert_eq!(side, read_be(&data[20..]));
                entries.push((side, data.to_vec()));
            }
            _ => {}
        }
        rest = &rest[size..];
    }
    entries.sort_by_key(|(side, _)| *side);
    assert_eq!(entries.iter().map(|v| v.0).collect::<Vec<_>>(), [16, 32, 64, 128, 256]);
    let mut out = Vec::new();
    // Required empty prefix, then RT_ICONs followed by their RT_GROUP_ICON.
    resource(&mut out, 0, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0, entries.len() as u8, 0];
    for (index, (side, data)) in entries.iter().enumerate() {
        let id = index as u16 + 1;
        resource(&mut out, 3, id, 0x1010, data);
        let dim = *side as u8; // 256 is represented by zero.
        group.extend([dim, dim, 0, 0, 1, 0, 32, 0]);
        group.extend((data.len() as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    resource(&mut out, 14, 1, 0x1030, &group);
    out
}

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32_u32.to_le_bytes());
    // Integer type and name, data version, flags, neutral language,
    // version and characteristics.
    for word in [0xffff, kind, 0xffff, id, 0, 0, flags, 0, 0, 0, 0, 0] {
        out.extend(word.to_le_bytes());
    }
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// The 16px image uses ICNS planar ARGB run lengths. Preserve every sample
/// in a bottom-up 32bpp Windows DIB with a DWORD-aligned transparency mask.
fn small_icon(packed: &[u8]) -> Vec<u8> {
    let mut packed = packed.strip_prefix(b"ARGB").expect("16px ICNS ARGB");
    let mut planes = Vec::with_capacity(1024);
    while let Some((&n, tail)) = packed.split_first() {
        if n < 128 {
            let count = usize::from(n) + 1;
            planes.extend_from_slice(&tail[..count]);
            packed = &tail[count..];
        } else {
            planes.extend(std::iter::repeat_n(tail[0], usize::from(n) - 125));
            packed = &tail[1..];
        }
        assert!(planes.len() <= 1024);
    }
    assert_eq!(planes.len(), 1024);
    let mut dib = Vec::with_capacity(40 + 1024 + 64);
    for field in [40_u32, 16, 32, (32 << 16) | 1, 0, 1024, 0, 0, 0, 0] {
        dib.extend(field.to_le_bytes());
    }
    let mut mask = [0_u8; 64];
    for y in 0..16 {
        for x in 0..16 {
            let i = (15 - y) * 16 + x;
            let a = planes[i];
            dib.extend([planes[768 + i], planes[512 + i], planes[256 + i], a]);
            if a == 0 {
                mask[y * 4 + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    dib.extend(mask);
    dib
}
