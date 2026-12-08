//! Frame of the detached app window (`detached-window.json`): position and size in logical
//! points of the desktop. Local to this installation like `window.json`: never exported, never
//! sent.
//!
//! [`place_detached`] decides where the window opens: the stored frame when enough of it lies on
//! one of the current screens (the title bar stays reachable), otherwise a default frame centred
//! on the first screen.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub const DETACHED_FILE: &str = "detached-window.json";
const SCHEMA_VERSION: u32 = 1;

/// Smallest size of the detached window in logical points.
pub const DETACHED_MIN_WIDTH: f64 = 400.0;
pub const DETACHED_MIN_HEIGHT: f64 = 320.0;
/// Size of a detached window opened for the first time.
pub const DETACHED_DEFAULT_WIDTH: f64 = 900.0;
pub const DETACHED_DEFAULT_HEIGHT: f64 = 700.0;
/// How much of the window must overlap a screen to count as reachable.
const VISIBLE_WIDTH: f64 = 100.0;
const VISIBLE_HEIGHT: f64 = 40.0;
/// Sanity bound for a stored value; far beyond any desktop.
const MAX_COORD: f64 = 100_000.0;

/// Rectangle in logical points of the desktop (a window frame or a screen's work area).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    fn usable(self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_COORD)
            && self.width > 0.0
            && self.height > 0.0
    }

    fn overlap(self, other: Self) -> (f64, f64) {
        let w = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let h = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        (w.max(0.0), h.max(0.0))
    }
}

/// Stored frame; `frame` is `None` until the window was detached once.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetachedWindow {
    pub schema_version: u32,
    pub frame: Option<Rect>,
}

impl Default for DetachedWindow {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            frame: None,
        }
    }
}

/// Where the detached window opens on screens with the work areas `areas` (the first one is the
/// main screen): the stored `frame` when it overlaps a screen enough, shrunk to that screen;
/// otherwise the default size centred on the main screen. Without any screen the stored frame
/// (or the default at the origin) is returned as is.
#[must_use]
pub fn place_detached(frame: Option<Rect>, areas: &[Rect]) -> Rect {
    let frame = frame.filter(|f| f.usable());
    let areas: Vec<Rect> = areas.iter().copied().filter(|a| a.usable()).collect();
    let Some(&main) = areas.first() else {
        return frame.unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            width: DETACHED_DEFAULT_WIDTH,
            height: DETACHED_DEFAULT_HEIGHT,
        });
    };
    if let Some(frame) = frame {
        let best = areas
            .iter()
            .copied()
            .map(|area| (area, frame.overlap(area)))
            .filter(|(_, (w, h))| {
                *w >= VISIBLE_WIDTH.min(frame.width) && *h >= VISIBLE_HEIGHT.min(frame.height)
            })
            .max_by(|(_, a), (_, b)| (a.0 * a.1).total_cmp(&(b.0 * b.1)));
        if let Some((area, _)) = best {
            return fit_into(frame, area);
        }
    }
    let width = DETACHED_DEFAULT_WIDTH
        .min(main.width)
        .max(DETACHED_MIN_WIDTH);
    let height = DETACHED_DEFAULT_HEIGHT
        .min(main.height)
        .max(DETACHED_MIN_HEIGHT);
    fit_into(
        Rect {
            x: main.x + (main.width - width) / 2.0,
            y: main.y + (main.height - height) / 2.0,
            width,
            height,
        },
        main,
    )
}

/// The parts of the work areas `areas` the window's inner size may fill when its decoration
/// (title bar, borders, Windows' invisible resize borders) adds `decoration` = (width, height)
/// logical points around it. Frames place the outer position but size the inner area, so without
/// this the decorated window would reach past the work area (under the Windows task bar, #426).
#[must_use]
pub fn inner_areas(areas: &[Rect], decoration: (f64, f64)) -> Vec<Rect> {
    let extra = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let (dw, dh) = (extra(decoration.0), extra(decoration.1));
    areas
        .iter()
        .map(|area| Rect {
            width: (area.width - dw).max(0.0),
            height: (area.height - dh).max(0.0),
            ..*area
        })
        .collect()
}

/// Shrinks `frame` to `area` (never below the minimum) and moves it inside, top-left edge first.
fn fit_into(frame: Rect, area: Rect) -> Rect {
    let width = frame.width.min(area.width).max(DETACHED_MIN_WIDTH).round();
    let height = frame
        .height
        .min(area.height)
        .max(DETACHED_MIN_HEIGHT)
        .round();
    let clamp =
        |pos: f64, len: f64, start: f64, total: f64| pos.min(start + total - len).max(start);
    Rect {
        x: clamp(frame.x, width, area.x, area.width).round(),
        y: clamp(frame.y, height, area.y, area.height).round(),
        width,
        height,
    }
}

fn v0_to_v1(value: Value) -> Value {
    value
}

const STEPS: &[MigrationStep] = &[v0_to_v1];

/// Loads the stored frame; a missing or corrupt file yields no frame.
///
/// # Errors
/// I/O failure or a file from a newer app version.
pub fn load_detached_window(dir: &Path) -> Result<DetachedWindow, StoreError> {
    let (mut state, _recovered): (DetachedWindow, bool) =
        load_versioned(&dir.join(DETACHED_FILE), STEPS)?;
    state.schema_version = SCHEMA_VERSION;
    state.frame = state.frame.filter(|f| f.usable());
    Ok(state)
}

/// Saves `frame` as the detached window's frame.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_detached_window(dir: &Path, frame: Rect) -> Result<(), StoreError> {
    let state = DetachedWindow {
        schema_version: SCHEMA_VERSION,
        frame: Some(frame).filter(|f| f.usable()),
    };
    write_atomic(&dir.join(DETACHED_FILE), &serde_json::to_vec(&state)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Rect = Rect {
        x: 0.0,
        y: 25.0,
        width: 1440.0,
        height: 875.0,
    };
    const RIGHT: Rect = Rect {
        x: 1440.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    };

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        save_detached_window(dir.path(), rect(100.0, 80.0, 1000.0, 760.0)).unwrap();
        assert_eq!(
            load_detached_window(dir.path()).unwrap().frame,
            Some(rect(100.0, 80.0, 1000.0, 760.0))
        );
    }

    #[test]
    fn missing_or_corrupt_file_gives_no_frame() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_detached_window(dir.path()).unwrap().frame, None);
        std::fs::write(dir.path().join(DETACHED_FILE), b"{not json").unwrap();
        assert_eq!(load_detached_window(dir.path()).unwrap().frame, None);
        std::fs::write(
            dir.path().join(DETACHED_FILE),
            br#"{"schema_version":1,"frame":{"x":1e300,"y":0,"width":900,"height":700}}"#,
        )
        .unwrap();
        assert_eq!(load_detached_window(dir.path()).unwrap().frame, None);
    }

    #[test]
    fn first_detach_centres_the_default_size_on_the_main_screen() {
        let placed = place_detached(None, &[MAIN, RIGHT]);
        assert_eq!(placed, rect(270.0, 113.0, 900.0, 700.0));
    }

    #[test]
    fn a_stored_frame_on_a_screen_is_kept() {
        let frame = rect(1600.0, 100.0, 1200.0, 800.0);
        assert_eq!(place_detached(Some(frame), &[MAIN, RIGHT]), frame);
    }

    #[test]
    fn a_frame_on_a_screen_that_is_gone_moves_to_the_main_screen() {
        let frame = rect(1600.0, 100.0, 1200.0, 800.0);
        assert_eq!(
            place_detached(Some(frame), &[MAIN]),
            rect(270.0, 113.0, 900.0, 700.0)
        );
    }

    #[test]
    fn a_frame_hanging_off_the_screen_is_pulled_inside_and_shrunk() {
        let frame = rect(1200.0, -50.0, 2000.0, 1200.0);
        assert_eq!(
            place_detached(Some(frame), &[MAIN]),
            rect(0.0, 25.0, 1440.0, 875.0)
        );
    }

    #[test]
    fn without_screens_the_frame_stays_as_stored() {
        let frame = rect(10.0, 20.0, 800.0, 600.0);
        assert_eq!(place_detached(Some(frame), &[]), frame);
        assert_eq!(place_detached(None, &[]), rect(0.0, 0.0, 900.0, 700.0));
    }

    #[test]
    fn the_decoration_stays_inside_the_work_area() {
        // Windows 11, 1920 x 1080 with the task bar at the bottom: 1032 points of work area,
        // 16 x 39 points of title bar and borders around the page.
        let area = rect(0.0, 0.0, 1920.0, 1032.0);
        let areas = inner_areas(&[area], (16.0, 39.0));
        let placed = place_detached(Some(rect(400.0, 0.0, 1060.0, 1055.0)), &areas);
        assert_eq!(placed, rect(400.0, 0.0, 1060.0, 993.0));
        assert!(placed.y + placed.height + 39.0 <= area.y + area.height);
        // Unknown decoration changes nothing.
        assert_eq!(inner_areas(&[area], (f64::NAN, -3.0)), vec![area]);
    }
}
