// Build time of the About page: shared by `build.rs` (`include!`) and the unit tests of
// `src/build_identity.rs` (`#[path]`), so the date arithmetic is tested without a build script.
// No dependencies: build scripts only have `tauri-build`.

/// Seconds since the Unix epoch the build is stamped with: a valid `SOURCE_DATE_EPOCH` wins
/// (reproducible builds), otherwise `now`. An invalid value yields `None`, never a guess.
pub fn stamp(source_date_epoch: Option<&str>, now: Option<i64>) -> Option<i64> {
    match source_date_epoch.map(str::trim) {
        Some(value) if !value.is_empty() => value.parse::<i64>().ok().filter(|s| *s >= 0),
        _ => now,
    }
}

/// UTC ISO-8601 with seconds, e.g. `2026-11-16T09:41:07Z` (proleptic Gregorian calendar).
pub fn iso_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant, `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}
