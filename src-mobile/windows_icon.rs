// Windows resource icon for workspace `cargo check`, `cargo clippy` and `cargo test` runs:
// shared by `build.rs` (`include!`) and `src/tests.rs` (`#[path]`). `gitoodo-mobile` only ships on
// iOS and Android and carries no `icons/icon.ico`, whereas `tauri-build` always compiles a Windows
// resource file with an `.ico` icon when targeting Windows. Wrapping `icons/32x32.png` into
// `$OUT_DIR/windows-check.ico` keeps `src-mobile/icons` PNG-only.

use std::io;
use std::path::{Path, PathBuf};

const PNG_IHDR_PREFIX: &[u8; 16] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
const ICO_HEADER_LEN: u32 = 6 + 16;

fn ico_side(px: u32) -> io::Result<u8> {
    match px {
        1..=255 => u8::try_from(px).map_err(|_| io::Error::from(io::ErrorKind::InvalidData)),
        256 => Ok(0),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ICO PNG side must be 1..=256 px",
        )),
    }
}

/// Wraps a PNG image (1..=256 px on each side) in a single-entry Windows `.ico` container.
pub fn png_to_ico(png: &[u8]) -> io::Result<Vec<u8>> {
    let Some(ihdr) = png.get(..24) else {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated PNG"));
    };
    if &ihdr[..16] != PNG_IHDR_PREFIX {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a PNG"));
    }
    let width = ico_side(u32::from_be_bytes([ihdr[16], ihdr[17], ihdr[18], ihdr[19]]))?;
    let height = ico_side(u32::from_be_bytes([ihdr[20], ihdr[21], ihdr[22], ihdr[23]]))?;
    let len = u32::try_from(png.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "PNG too large for ICO"))?;
    let mut ico = Vec::with_capacity(22 + png.len());
    // ICONDIR: reserved (0), type (1 = icon), count (1).
    ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    // ICONDIRENTRY: width, height, palette (0), reserved (0), planes (1), bpp (32), size, offset.
    ico.extend_from_slice(&[width, height, 0, 0, 1, 0, 32, 0]);
    ico.extend_from_slice(&len.to_le_bytes());
    ico.extend_from_slice(&ICO_HEADER_LEN.to_le_bytes());
    ico.extend_from_slice(png);
    Ok(ico)
}

/// Writes `$OUT_DIR/windows-check.ico` from `icons/32x32.png` when missing or changed.
pub fn write_windows_icon(manifest_dir: &Path, out_dir: &Path) -> io::Result<PathBuf> {
    let png = std::fs::read(manifest_dir.join("icons").join("32x32.png"))?;
    let ico = png_to_ico(&png)?;
    let out = out_dir.join("windows-check.ico");
    if std::fs::read(&out).ok().as_deref() != Some(ico.as_slice()) {
        std::fs::create_dir_all(out_dir)?;
        std::fs::write(&out, ico)?;
    }
    Ok(out)
}
