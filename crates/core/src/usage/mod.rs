//! Anonymous usage statistics (on by default, switchable off) through the Matomo HTTP Tracking API.
//!
//! - [`taxonomy`]: the only list of what may be sent (closed identifiers and buckets).
//! - [`context`]: the visit dimensions (version, channel, platform, coarse setup facts).
//! - [`tracker`]: consent, install id, counting, held setup events, the offline queue.
//! - [`payload`]: the request builder with its parameter whitelist.
//! - [`client`]: the network part (bulk POST, Forgejo probe).
//!
//! Fail closed: without a site id at build time (`GITOODO_MATOMO_SITE_ID`) nothing is recorded or
//! sent. See `docs/privacy.md` and `docs/privacy-network-inventory.md`.

pub mod buffer;
pub mod client;
pub mod context;
pub mod payload;
pub mod taxonomy;
pub mod tracker;

pub use context::{Context, Variant};
pub use taxonomy::Event;
pub use tracker::Tracker;

/// The Matomo server (the GbR's own instance in the EU).
pub const ENDPOINT: &str = "https://matomo.silvio-und-maik.de/matomo.php";

const fn parse_site(text: Option<&str>) -> Option<u32> {
    let Some(text) = text else {
        return None;
    };
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 6 {
        return None;
    }
    let mut value: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !b.is_ascii_digit() {
            return None;
        }
        value = value * 10 + (b - b'0') as u32;
        i += 1;
    }
    if value == 0 { None } else { Some(value) }
}

/// The Matomo site ("Gitoodo App"), set at build time; `None` switches the statistics off.
pub const SITE_ID: Option<u32> = parse_site(option_env!("GITOODO_MATOMO_SITE_ID"));

/// Whether this process may record and send at all: a site id exists and no hard stop applies
/// (UI automation, the test access build).
#[must_use]
pub const fn allowed(site: Option<u32>, hard_stop: bool) -> bool {
    site.is_some() && !hard_stop
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_id_fails_closed() {
        assert_eq!(parse_site(None), None);
        assert_eq!(parse_site(Some("")), None);
        assert_eq!(parse_site(Some("0")), None);
        assert_eq!(parse_site(Some("8a")), None);
        assert_eq!(parse_site(Some("15")), Some(15));
        assert!(!allowed(None, false));
        assert!(!allowed(Some(15), true));
        assert!(allowed(Some(15), false));
    }
}
