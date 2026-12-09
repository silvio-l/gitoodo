use std::path::Path;

use super::windows_icon::{png_to_ico, write_windows_icon};

fn fake_png_header(width: u32, height: u32) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    png.extend_from_slice(&width.to_be_bytes());
    png.extend_from_slice(&height.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png
}

#[test]
fn writes_windows_check_icon_from_32x32_png_without_checked_in_ico() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !manifest.join("icons").join("icon.ico").exists(),
        "src-mobile keeps only PNG icons in icons/"
    );
    let png = std::fs::read(manifest.join("icons").join("32x32.png")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = write_windows_icon(manifest, dir.path()).unwrap();
    assert_eq!(path, dir.path().join("windows-check.ico"));

    let ico = std::fs::read(&path).unwrap();
    assert_eq!(&ico[..6], &[0, 0, 1, 0, 1, 0], "ICONDIR with one icon");
    assert_eq!(
        &ico[6..14],
        &[32, 32, 0, 0, 1, 0, 32, 0],
        "32x32 entry, 1 plane, 32 bpp"
    );
    assert_eq!(
        u32::from_le_bytes(ico[14..18].try_into().unwrap()) as usize,
        png.len()
    );
    assert_eq!(u32::from_le_bytes(ico[18..22].try_into().unwrap()), 22);
    assert_eq!(&ico[22..], png.as_slice());

    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(write_windows_icon(manifest, dir.path()).unwrap(), path);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );
}

#[test]
fn png_to_ico_encodes_256px_as_zero_and_rejects_invalid_pngs() {
    let png_256 = fake_png_header(256, 256);
    let ico = png_to_ico(&png_256).unwrap();
    assert_eq!(ico[6], 0);
    assert_eq!(ico[7], 0);
    assert_eq!(&ico[22..], png_256.as_slice());

    assert!(png_to_ico(b"not a png").is_err());
    assert!(png_to_ico(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"[..]).is_err());
    assert!(png_to_ico(&fake_png_header(0, 32)).is_err());
    assert!(png_to_ico(&fake_png_header(512, 32)).is_err());
}

#[cfg(target_os = "windows")]
#[test]
fn build_script_provides_windows_check_icon_in_out_dir() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let png = std::fs::read(manifest.join("icons").join("32x32.png")).unwrap();
    let built = std::fs::read(Path::new(env!("OUT_DIR")).join("windows-check.ico")).unwrap();
    assert_eq!(built, png_to_ico(&png).unwrap());
}
