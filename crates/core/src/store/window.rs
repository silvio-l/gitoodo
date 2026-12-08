//! Size of the popover window (`window.json`), in logical points so it survives a change of
//! display scale. Local to this installation: never exported (see `transfer`), never sent.
//!
//! The window is at least [`MIN_WIDTH`] x [`MIN_HEIGHT`] and at most the work area of the screen
//! it opens on; [`fit_size`] applies both bounds. The popover always opens in the stored size
//! (the default until the user resizes it), never in a size derived from its content.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::path::Path;

pub const WINDOW_FILE: &str = "window.json";
const SCHEMA_VERSION: u32 = 1;

/// Smallest and default width in logical points.
pub const MIN_WIDTH: f64 = 400.0;
/// Smallest height in logical points (a popover with little content).
pub const MIN_HEIGHT: f64 = 320.0;
/// Default height in logical points: tall enough for the three-column layout.
pub const DEFAULT_HEIGHT: f64 = 680.0;
/// Sanity bound for a stored value; far beyond any screen.
const MAX_SIDE: f64 = 100_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSize {
    pub schema_version: u32,
    #[serde(deserialize_with = "lenient_width")]
    pub width: f64,
    #[serde(deserialize_with = "lenient_height")]
    pub height: f64,
}

impl Default for WindowSize {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            width: MIN_WIDTH,
            height: DEFAULT_HEIGHT,
        }
    }
}

impl WindowSize {
    #[must_use]
    pub fn new(width: f64, height: f64) -> Self {
        let mut size = Self {
            schema_version: SCHEMA_VERSION,
            width,
            height,
        };
        size.normalize();
        size
    }

    /// Replaces unusable values by the default and enforces the minimum.
    pub fn normalize(&mut self) {
        self.schema_version = SCHEMA_VERSION;
        self.width = side(self.width, MIN_WIDTH, MIN_WIDTH);
        self.height = side(self.height, MIN_HEIGHT, DEFAULT_HEIGHT);
    }

    /// Whether both sides match within half a point (rounding of physical pixels).
    #[must_use]
    pub fn same_as(self, other: Self) -> bool {
        (self.width - other.width).abs() < 0.5 && (self.height - other.height).abs() < 0.5
    }
}

fn side(value: f64, min: f64, default: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, MAX_SIDE).round()
    } else {
        default
    }
}

/// The size the window gets on a screen whose work area is `area` (logical points): the wanted
/// size, at most the work area, at least the minimum. On a screen smaller than the minimum the
/// minimum wins; the placement then keeps the top-left corner on screen.
#[must_use]
pub fn fit_size(want: WindowSize, area: (f64, f64)) -> WindowSize {
    let fit = |value: f64, max: f64, min: f64| {
        if max.is_finite() && max > 0.0 {
            value.min(max).max(min)
        } else {
            value.max(min)
        }
    };
    WindowSize {
        schema_version: SCHEMA_VERSION,
        width: fit(want.width, area.0, MIN_WIDTH),
        height: fit(want.height, area.1, MIN_HEIGHT),
    }
}

fn as_float(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
    .filter(|f| f.is_finite())
}

fn lenient_width<'de, D: Deserializer<'de>>(de: D) -> Result<f64, D::Error> {
    Ok(as_float(&Value::deserialize(de)?).unwrap_or(MIN_WIDTH))
}

fn lenient_height<'de, D: Deserializer<'de>>(de: D) -> Result<f64, D::Error> {
    Ok(as_float(&Value::deserialize(de)?).unwrap_or(DEFAULT_HEIGHT))
}

fn v0_to_v1(value: Value) -> Value {
    value
}

const STEPS: &[MigrationStep] = &[v0_to_v1];

/// Loads the size; a missing or corrupt file yields the default size.
///
/// # Errors
/// I/O failure or a file from a newer app version.
pub fn load_window_size(dir: &Path) -> Result<WindowSize, StoreError> {
    let (mut size, _recovered): (WindowSize, bool) = load_versioned(&dir.join(WINDOW_FILE), STEPS)?;
    size.normalize();
    Ok(size)
}

/// Saves the size after normalizing it; returns what was written.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_window_size(dir: &Path, mut size: WindowSize) -> Result<WindowSize, StoreError> {
    size.normalize();
    write_atomic(&dir.join(WINDOW_FILE), &serde_json::to_vec(&size)?)?;
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let saved = save_window_size(dir.path(), WindowSize::new(720.0, 900.0)).unwrap();
        assert_eq!(load_window_size(dir.path()).unwrap(), saved);
        assert_eq!((saved.width, saved.height), (720.0, 900.0));
    }

    #[test]
    fn missing_or_corrupt_file_gives_the_default_size() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_window_size(dir.path()).unwrap(), WindowSize::default());
        std::fs::write(dir.path().join(WINDOW_FILE), b"{not json").unwrap();
        assert_eq!(load_window_size(dir.path()).unwrap(), WindowSize::default());
    }

    #[test]
    fn unusable_or_too_small_values_fall_back_per_side() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(WINDOW_FILE),
            br#"{"schema_version":1,"width":"810.4","height":{"x":1}}"#,
        )
        .unwrap();
        let size = load_window_size(dir.path()).unwrap();
        assert_eq!((size.width, size.height), (810.0, DEFAULT_HEIGHT));
        assert_eq!(
            WindowSize::new(10.0, -5.0),
            WindowSize::new(MIN_WIDTH, MIN_HEIGHT)
        );
        assert_eq!(
            WindowSize::new(f64::NAN, f64::INFINITY),
            WindowSize::default()
        );
    }

    #[test]
    fn fit_keeps_a_size_that_fits() {
        let size = fit_size(WindowSize::new(700.0, 800.0), (1440.0, 875.0));
        assert_eq!((size.width, size.height), (700.0, 800.0));
    }

    #[test]
    fn fit_shrinks_to_the_work_area() {
        let size = fit_size(WindowSize::new(2000.0, 1500.0), (1440.0, 875.0));
        assert_eq!((size.width, size.height), (1440.0, 875.0));
    }

    #[test]
    fn fit_never_goes_below_the_minimum() {
        let size = fit_size(WindowSize::new(2000.0, 1500.0), (300.0, 200.0));
        assert_eq!((size.width, size.height), (MIN_WIDTH, MIN_HEIGHT));
        let unknown = fit_size(WindowSize::new(900.0, 700.0), (0.0, f64::NAN));
        assert_eq!((unknown.width, unknown.height), (900.0, 700.0));
    }

    #[test]
    fn same_as_ignores_pixel_rounding() {
        let size = WindowSize::new(700.0, 800.0);
        assert!(size.same_as(WindowSize {
            width: 700.3,
            height: 799.6,
            ..size
        }));
        assert!(!size.same_as(WindowSize::new(702.0, 800.0)));
    }
}
