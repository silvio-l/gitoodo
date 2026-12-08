//! The "needs you" number on the app icon (#2092, docs/counters.md): the Dock badge on macOS, an
//! overlay on the task bar button on Windows ("9+" from ten on) and the launcher count on Linux
//! desktops that follow the launcher entry protocol (`com.canonical.Unity.LauncherEntry`: the
//! Ubuntu Dock, KDE Plasma and other docks). Zero shows no badge. The badge is shown wherever the
//! app has an icon in Dock or task bar; setting it never fails the caller: a system without
//! badges, a missing session bus or a refused call leaves it off, and the sidebar is unaffected.
//! Quitting removes it: the system drops Dock badge and overlay with the process, and Linux docks
//! drop the count when the app's bus connection ends (also cleared on exit, see [`clear`]).

use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(any(target_os = "macos", windows))]
use tauri::Manager;
use tauri::{AppHandle, Runtime};

/// The count last shown, so a window that gets its task bar button again shows it at once.
static SHOWN: AtomicU32 = AtomicU32::new(0);

/// Shows `count` on the app icon; zero removes the badge.
pub fn show<R: Runtime>(app: &AppHandle<R>, count: u32) {
    SHOWN.store(count, Ordering::Relaxed);
    apply(app, count);
}

/// Shows the last count again: Windows forgets the overlay when the task bar button is created
/// anew (the window got its button back when it was detached).
pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
    apply(app, SHOWN.load(Ordering::Relaxed));
}

/// Removes the badge as the app quits.
pub fn clear<R: Runtime>(app: &AppHandle<R>) {
    apply(app, 0);
}

#[cfg(target_os = "macos")]
fn apply<R: Runtime>(app: &AppHandle<R>, count: u32) {
    if let Some(window) = app.get_webview_window(crate::tray::MAIN_WINDOW) {
        window
            .set_badge_count((count > 0).then_some(i64::from(count)))
            .ok();
    }
}

#[cfg(windows)]
fn apply<R: Runtime>(app: &AppHandle<R>, count: u32) {
    let Some(window) = app.get_webview_window(crate::tray::MAIN_WINDOW) else {
        return;
    };
    let icon = overlay::overlay_text(count).map(|text| {
        let (rgba, size) = overlay::overlay_rgba(&text);
        tauri::image::Image::new_owned(rgba, size, size)
    });
    window.set_overlay_icon(icon).ok();
}

#[cfg(target_os = "linux")]
fn apply<R: Runtime>(app: &AppHandle<R>, count: u32) {
    // The installed launcher file is named after the product (`Gitoodo.desktop`, bundler).
    let uri = format!("application://{}.desktop", app.package_info().name);
    linux::update(&uri, count);
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn apply<R: Runtime>(_app: &AppHandle<R>, _count: u32) {}

/// The launcher entry signal on the session bus (Linux).
#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Mutex, PoisonError};
    use zbus::{Connection, Variant};

    /// Object path of the signal; docks read only its arguments.
    const PATH: &str = "/de/gitoodo/app/LauncherEntry";

    /// The thread that keeps the session bus connection: docks tie the count to it and remove the
    /// count when it ends (the app quit). Started at the first count above zero.
    static WORKER: Mutex<Option<Sender<(String, u32)>>> = Mutex::new(None);

    pub fn update(uri: &str, count: u32) {
        let mut worker = WORKER.lock().unwrap_or_else(PoisonError::into_inner);
        if worker.is_none() {
            if count == 0 {
                // Nothing shown yet: no reason to open a connection.
                return;
            }
            let (send, receive) = channel::<(String, u32)>();
            let started = std::thread::Builder::new()
                .name("app-badge".into())
                .spawn(move || {
                    // No session bus (a server, a plain console): no badge, nothing else changes.
                    let Ok(connection) = zbus::block_on(Connection::session()) else {
                        return;
                    };
                    while let Ok((uri, count)) = receive.recv() {
                        zbus::block_on(emit(&connection, &uri, count)).ok();
                    }
                });
            if started.is_err() {
                return;
            }
            *worker = Some(send);
        }
        if let Some(send) = worker.as_ref()
            && send.send((uri.to_owned(), count)).is_err()
        {
            // A previous session-bus connection failed. Retry on the next update.
            *worker = None;
        }
    }

    /// `Update(app_uri, {count, count-visible})`; a desktop without a listening dock ignores it.
    async fn emit(connection: &Connection, uri: &str, count: u32) -> zbus::Result<()> {
        let properties: HashMap<&str, Variant<'_>> = HashMap::from([
            ("count", Variant::from(i64::from(count))),
            ("count-visible", Variant::from(count > 0)),
        ]);
        connection
            .emit_signal(
                None::<&str>,
                PATH,
                "com.canonical.Unity.LauncherEntry",
                "Update",
                &(uri, properties),
            )
            .await
    }
}

/// The Windows overlay's image; built elsewhere only for its tests.
#[cfg(any(windows, test))]
mod overlay {
    /// The overlay's text: nothing for zero, the digit up to nine, "9+" from ten on (Windows).
    #[must_use]
    pub fn overlay_text(count: u32) -> Option<String> {
        match count {
            0 => None,
            1..=9 => Some(count.to_string()),
            _ => Some("9+".to_owned()),
        }
    }

    /// Edge of the square overlay image in pixels; Windows scales it to the task bar's 16 points.
    pub const OVERLAY_SIZE: u32 = 32;

    /// The overlay's disc: the `waiting` colour of DESIGN.md, the colour of the sidebar's badge.
    const DISC: [u8; 3] = [0x9a, 0x2a, 0x9e];

    /// 5×7 glyphs of the overlay's characters, one row per byte, the left column in bit 4.
    fn glyph(c: char) -> Option<[u8; 7]> {
        Some(match c {
            '0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
            '1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
            '2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
            '3' => [0x1f, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0e],
            '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
            '5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
            '6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
            '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
            '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
            '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
            '+' => [0x00, 0x04, 0x04, 0x1f, 0x04, 0x04, 0x00],
            _ => return None,
        })
    }

    /// The overlay image (RGBA, [`OVERLAY_SIZE`] square): a magenta disc with `text` in white, one
    /// digit large, two characters ("9+") smaller.
    #[must_use]
    pub fn overlay_rgba(text: &str) -> (Vec<u8>, u32) {
        let size = OVERLAY_SIZE;
        let mut rgba = vec![0u8; (size * size * 4) as usize];
        let centre = f64::from(size) / 2.0;
        for y in 0..size {
            for x in 0..size {
                let dx = f64::from(x) + 0.5 - centre;
                let dy = f64::from(y) + 0.5 - centre;
                // Antialiased edge: coverage of the pixel by the disc.
                let coverage = (centre - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                let i = ((y * size + x) * 4) as usize;
                rgba[i..i + 3].copy_from_slice(&DISC);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "coverage is within 0..=1, so the alpha fits a byte"
                )]
                let alpha = (coverage * 255.0).round() as u8;
                rgba[i + 3] = alpha;
            }
        }
        let glyphs: Vec<[u8; 7]> = text.chars().filter_map(glyph).collect();
        let count = u32::try_from(glyphs.len()).unwrap_or(u32::MAX);
        if count == 0 {
            return (rgba, size);
        }
        let scale = if count == 1 { 3 } else { 2 };
        let width = (count * 6 - 1) * scale;
        let height = 7 * scale;
        let left = (size - width.min(size)) / 2;
        let top = (size - height) / 2;
        for (n, rows) in (0u32..).zip(&glyphs) {
            for (row, bits) in (0u32..).zip(rows) {
                for col in 0..5u32 {
                    if bits & (0x10 >> col) == 0 {
                        continue;
                    }
                    for py in 0..scale {
                        for px in 0..scale {
                            let x = left + (n * 6 + col) * scale + px;
                            let y = top + row * scale + py;
                            if x < size && y < size {
                                let i = ((y * size + x) * 4) as usize;
                                rgba[i..i + 4].copy_from_slice(&[0xff, 0xff, 0xff, 0xff]);
                            }
                        }
                    }
                }
            }
        }
        (rgba, size)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn zero_shows_no_overlay_and_ten_reads_nine_plus() {
            assert_eq!(overlay_text(0), None);
            assert_eq!(overlay_text(1).as_deref(), Some("1"));
            assert_eq!(overlay_text(9).as_deref(), Some("9"));
            assert_eq!(overlay_text(10).as_deref(), Some("9+"));
            assert_eq!(overlay_text(250).as_deref(), Some("9+"));
        }

        fn pixel(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
            let i = ((y * OVERLAY_SIZE + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        }

        #[test]
        fn overlay_is_a_disc_with_white_text() {
            for text in ["1", "5", "8", "9+"] {
                let (rgba, size) = overlay_rgba(text);
                assert_eq!(size, OVERLAY_SIZE);
                assert_eq!(rgba.len(), (size * size * 4) as usize);
                // Corners stay transparent, the disc is opaque magenta or white text.
                assert_eq!(pixel(&rgba, 0, 0)[3], 0, "{text}");
                assert_eq!(pixel(&rgba, size - 1, size - 1)[3], 0, "{text}");
                let white = (0..size)
                    .flat_map(|y| (0..size).map(move |x| (x, y)))
                    .filter(|&(x, y)| pixel(&rgba, x, y) == [0xff; 4])
                    .count();
                assert!(white > 20, "{text}: {white} white pixels");
                // A disc pixel next to the edge, away from the text.
                assert_eq!(pixel(&rgba, size / 2, 2), [DISC[0], DISC[1], DISC[2], 0xff]);
            }
        }

        #[test]
        fn every_overlay_character_has_a_glyph() {
            for text in (1..=10).filter_map(overlay_text) {
                assert!(text.chars().all(|c| glyph(c).is_some()), "{text}");
            }
        }

        #[test]
        fn nine_plus_stays_inside_the_disc() {
            let (rgba, size) = overlay_rgba("9+");
            let centre = f64::from(size) / 2.0;
            for y in 0..size {
                for x in 0..size {
                    if pixel(&rgba, x, y) == [0xff; 4] {
                        let d = (f64::from(x) + 0.5 - centre).hypot(f64::from(y) + 0.5 - centre);
                        assert!(d < centre - 1.0, "white pixel at {x},{y} near the edge");
                    }
                }
            }
        }
    }
}
