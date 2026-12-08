//! State of the voluntary support ask (`support.json`): counters and the user's choice. Local
//! only: never exported (see `transfer`), never sent. The rules that read and change it live in
//! the frontend (`src/views/support/logic.ts`, `docs/support.md`); this module only keeps the
//! numbers safe across restarts and updates.
//!
//! Every field is read leniently: a number stored as text (or a float) is accepted, anything
//! unusable falls back to its default instead of discarding the whole file. A counter that fails
//! to load must never turn into a crash or a reset of "Nicht mehr fragen".

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::path::Path;

pub const SUPPORT_FILE: &str = "support.json";
const SCHEMA_VERSION: u32 = 1;

/// Upper bound for the counters; far above any threshold, keeps arithmetic in the UI safe.
const MAX_COUNT: u32 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SupportState {
    pub schema_version: u32,
    /// Successful answers posted from the app.
    #[serde(deserialize_with = "lenient_count")]
    pub successes: u32,
    /// Distinct local calendar days with at least one success.
    #[serde(deserialize_with = "lenient_count")]
    pub days: u32,
    /// Local day number (days since 1970-01-01 in local time) of the last success, 0 = none.
    #[serde(deserialize_with = "lenient_int")]
    pub last_day: i64,
    /// How often the ask card was shown.
    #[serde(deserialize_with = "lenient_count")]
    pub asks: u32,
    /// No ask before this time (unix milliseconds), 0 = no pause.
    #[serde(deserialize_with = "lenient_int")]
    pub paused_until: i64,
    /// "Nicht mehr fragen": no ask ever again; the settings page stays reachable.
    #[serde(deserialize_with = "lenient_bool")]
    pub declined: bool,
}

impl Default for SupportState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            successes: 0,
            days: 0,
            last_day: 0,
            asks: 0,
            paused_until: 0,
            declined: false,
        }
    }
}

impl SupportState {
    /// Clamps the values into their valid ranges and stamps the current schema version.
    pub fn normalize(&mut self) {
        self.schema_version = SCHEMA_VERSION;
        self.successes = self.successes.min(MAX_COUNT);
        self.days = self.days.min(self.successes);
        self.asks = self.asks.min(MAX_COUNT);
        self.last_day = self.last_day.max(0);
        self.paused_until = self.paused_until.max(0);
    }
}

fn as_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().map(|u| i64::try_from(u).unwrap_or(i64::MAX)))
            .or_else(|| float_to_int(n.as_f64()?)),
        Value::String(s) => {
            let s = s.trim();
            s.parse::<i64>()
                .ok()
                .or_else(|| float_to_int(s.parse::<f64>().ok()?))
        }
        _ => None,
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "`as` saturates at the i64 bounds; NaN and infinities are refused first"
)]
fn float_to_int(f: f64) -> Option<i64> {
    f.is_finite().then(|| f.trunc() as i64)
}

fn lenient_int<'de, D: Deserializer<'de>>(de: D) -> Result<i64, D::Error> {
    Ok(as_int(&Value::deserialize(de)?).unwrap_or(0))
}

fn lenient_count<'de, D: Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    let n = as_int(&Value::deserialize(de)?).unwrap_or(0);
    Ok(u32::try_from(n.clamp(0, i64::from(MAX_COUNT))).unwrap_or(0))
}

fn lenient_bool<'de, D: Deserializer<'de>>(de: D) -> Result<bool, D::Error> {
    Ok(match Value::deserialize(de)? {
        Value::Bool(b) => b,
        Value::String(s) => matches!(s.trim(), "true" | "1"),
        other => as_int(&other).is_some_and(|n| n != 0),
    })
}

fn v0_to_v1(value: Value) -> Value {
    value
}

const STEPS: &[MigrationStep] = &[v0_to_v1];

/// Loads the state; a missing or corrupt file yields the defaults.
///
/// # Errors
/// I/O failure or a file from a newer app version.
pub fn load_support(dir: &Path) -> Result<SupportState, StoreError> {
    let (mut state, _recovered): (SupportState, bool) =
        load_versioned(&dir.join(SUPPORT_FILE), STEPS)?;
    state.normalize();
    Ok(state)
}

/// Saves the state after normalizing it; returns what was written.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_support(dir: &Path, mut state: SupportState) -> Result<SupportState, StoreError> {
    state.normalize();
    write_atomic(&dir.join(SUPPORT_FILE), &serde_json::to_vec(&state)?)?;
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SupportState {
        SupportState {
            successes: 4,
            days: 2,
            last_day: 20_400,
            asks: 1,
            paused_until: 1_800_000_000_000,
            declined: true,
            ..SupportState::default()
        }
    }

    #[test]
    fn survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let saved = save_support(dir.path(), sample()).unwrap();
        assert_eq!(load_support(dir.path()).unwrap(), saved);
        assert_eq!(saved, sample());
    }

    #[test]
    fn stores_counters_as_numbers() {
        let dir = tempfile::tempdir().unwrap();
        save_support(dir.path(), sample()).unwrap();
        let raw: Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(SUPPORT_FILE)).unwrap()).unwrap();
        for key in ["successes", "days", "last_day", "asks", "paused_until"] {
            assert!(raw[key].is_number(), "{key} must be stored as a number");
        }
        assert_eq!(raw["declined"], Value::Bool(true));
    }

    #[test]
    fn reads_counters_stored_as_text_or_float() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SUPPORT_FILE),
            br#"{"schema_version":1,"successes":"5","days":2.0,"last_day":" 20400 ",
                "asks":"1.7","paused_until":"1800000000000","declined":"true"}"#,
        )
        .unwrap();
        let state = load_support(dir.path()).unwrap();
        assert_eq!(state.successes, 5);
        assert_eq!(state.days, 2);
        assert_eq!(state.last_day, 20_400);
        assert_eq!(state.asks, 1);
        assert_eq!(state.paused_until, 1_800_000_000_000);
        assert!(state.declined);
    }

    #[test]
    fn unusable_field_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SUPPORT_FILE),
            br#"{"successes":{"x":1},"days":null,"asks":-3,"declined":true,"extra":1}"#,
        )
        .unwrap();
        let state = load_support(dir.path()).unwrap();
        assert_eq!(state.successes, 0);
        assert_eq!(state.days, 0);
        assert_eq!(state.asks, 0);
        assert!(state.declined, "a broken counter must not undo the decline");
    }

    #[test]
    fn missing_or_corrupt_file_starts_fresh() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_support(dir.path()).unwrap(), SupportState::default());
        std::fs::write(dir.path().join(SUPPORT_FILE), b"{not json").unwrap();
        assert_eq!(load_support(dir.path()).unwrap(), SupportState::default());
    }

    #[test]
    fn normalize_clamps() {
        let mut state = SupportState {
            successes: 2,
            days: 9,
            last_day: -1,
            paused_until: -5,
            ..SupportState::default()
        };
        state.normalize();
        assert_eq!(state.days, 2);
        assert_eq!(state.last_day, 0);
        assert_eq!(state.paused_until, 0);
    }
}
