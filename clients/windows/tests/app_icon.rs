//! The actual executable, mapped as data. This never launches the GUI.
#![cfg(all(windows, target_env = "msvc"))]

use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::LibraryLoader::{
    FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW, LoadResource, LockResource, SizeofResource,
};
use windows::core::{HSTRING, PCWSTR};

#[test]
fn executable_contains_the_original_mac_images() {
    let icns = include_bytes!("../../../app/Resources/AppIcon.icns");
    let path = HSTRING::from(env!("CARGO_BIN_EXE_freefall-app"));
    // SAFETY: the resources are read only while the mapped module is live.
    unsafe {
        let module = LoadLibraryExW(&path, None, LOAD_LIBRARY_AS_DATAFILE).unwrap();
        let ordinal = |n: usize| PCWSTR(n as *const u16);
        let read = |kind, id| {
            let res = FindResourceW(Some(module), ordinal(id), ordinal(kind));
            assert!(!res.is_invalid());
            let size = SizeofResource(Some(module), res) as usize;
            let bytes = LockResource(LoadResource(Some(module), res).unwrap()).cast::<u8>();
            assert!(!bytes.is_null());
            std::slice::from_raw_parts(bytes, size)
        };
        let group = read(14, 1);
        assert_eq!(&group[..6], &[0, 0, 1, 0, 5, 0]);
        for (i, size) in [16_u32, 32, 64, 128, 256].into_iter().enumerate() {
            let image = read(3, i + 1);
            let entry = &group[6 + 14 * i..];
            assert_eq!(entry[..2], [size as u8; 2]);
            assert_eq!(entry[12], i as u8 + 1);
            if size == 16 {
                // The small icon is decoded from ICNS planar RLE as a 32-bit DIB.
                assert_eq!(image.len(), 40 + 16 * 16 * 4 + 16 * 4);
                assert_eq!(image[14], 32);
                assert_eq!(image[43], 0);
                assert_eq!(image[43 + (8 * 16 + 8) * 4], 255);
            } else {
                assert_eq!(image[16..20], size.to_be_bytes());
                assert!(icns.windows(image.len()).any(|bytes| bytes == image));
            }
        }
        FreeLibrary(module).unwrap();
    }
}
