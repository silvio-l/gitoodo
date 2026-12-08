//! Builds the Matomo HTTP Tracking API requests. Only the parameters in [`PARAMS`] are ever set,
//! every value is a taxonomy identifier, a number or a dimension from [`Context`]. No referrer
//! (`urlref`), no resolution, no cookies, no user id.

use super::context::Context;
use super::tracker::{Install, Queued};
use time::OffsetDateTime;

/// Every query parameter a request may carry (plus `dimension1`…`dimension12`).
pub const PARAMS: &[&str] = &[
    "idsite",
    "rec",
    "apiv",
    "send_image",
    "_id",
    "_idts",
    "rand",
    "url",
    "e_c",
    "e_a",
    "e_n",
    "e_v",
    "cdt",
];

/// Prefix of the synthetic page URL.
pub const URL_BASE: &str = "app://gitoodo/";

/// One request of the bulk body (`?idsite=…&…`).
#[must_use]
pub fn request(
    site: u32,
    hit: &Queued,
    ctx: &Context,
    install: &Install,
    now: OffsetDateTime,
    rand: u32,
) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("idsite", &site.to_string())
        .append_pair("rec", "1")
        .append_pair("apiv", "1")
        .append_pair("send_image", "0")
        .append_pair("_id", install.id())
        .append_pair("_idts", &install.since().to_string())
        .append_pair("rand", &rand.to_string())
        .append_pair("url", &format!("{URL_BASE}{}", hit.hit.path()))
        .append_pair("e_c", hit.hit.category)
        .append_pair("e_a", hit.hit.action);
    if let Some(name) = hit.hit.name {
        q.append_pair("e_n", name);
    }
    if let Some(value) = hit.value {
        q.append_pair("e_v", &value.to_string());
    }
    q.append_pair("cdt", &hit.at.to_string());
    let installed = OffsetDateTime::from_unix_timestamp(install.since()).unwrap_or(now);
    for (index, value) in ctx.dimensions(installed, now) {
        q.append_pair(&format!("dimension{index}"), &value);
    }
    format!("?{}", q.finish())
}

/// The bulk body `{"requests":[…]}`.
#[must_use]
pub fn bulk_body(requests: &[String]) -> String {
    serde_json::json!({ "requests": requests }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ForgeKind;
    use crate::store::{AccountConfig, Settings};
    use crate::usage::context::Variant;
    use crate::usage::taxonomy::{Event, Forge};
    use std::collections::BTreeMap;

    fn sample_settings() -> Settings {
        Settings {
            accounts: vec![AccountConfig {
                id: "acct-alice".to_owned(),
                kind: ForgeKind::Gitea,
                label: "Alice at ACME".to_owned(),
                base_url: "https://git.private-acme.example".to_owned(),
                login: "alice.secret".to_owned(),
            }],
            disabled_repos: vec![crate::store::WatchedRepo {
                account_id: "acct-alice".to_owned(),
                full_name: "acme/top-secret-repo".to_owned(),
            }],
            ..Settings::default()
        }
    }

    fn pairs(request: &str) -> Vec<(String, String)> {
        url::form_urlencoded::parse(request.trim_start_matches('?').as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    /// Characters a value may contain: identifiers, numbers, the dimension separators and the
    /// fixed URL prefix. No spaces, no `@`, nothing a sentence or a token is made of beyond that.
    fn plain(value: &str) -> bool {
        value.len() <= 48
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-+.:/".contains(&b))
    }

    #[test]
    fn every_event_becomes_a_whitelisted_payload_without_free_text() {
        let settings = sample_settings();
        let flavors = BTreeMap::from([("acct-alice".to_owned(), Forge::Forgejo)]);
        let ctx = Context::from_settings(&settings, Variant::DirectMac, None, 3, &flavors);
        let install = Install::new("0123456789abcdef".to_owned(), 1_700_000_000);
        let now = OffsetDateTime::from_unix_timestamp(1_700_100_000).unwrap();
        let secrets = [
            "alice",
            "acme",
            "top-secret",
            "private",
            "Alice",
            "acct-",
            "ghp_",
        ];
        for event in Event::all() {
            let queued = Queued::new(event.hit(), 1_700_099_000, event.counted().then_some(4));
            let request = request(8, &queued, &ctx, &install, now, 42);
            for secret in secrets {
                assert!(!request.contains(secret), "{secret} in {request}");
            }
            for (key, value) in pairs(&request) {
                let allowed = PARAMS.contains(&key.as_str())
                    || key
                        .strip_prefix("dimension")
                        .and_then(|n| n.parse::<u8>().ok())
                        .is_some_and(|n| (1..=12).contains(&n));
                assert!(allowed, "parameter {key} is not whitelisted");
                assert!(plain(&value), "{key}={value} is not a plain value");
            }
            assert!(!request.contains("urlref"));
        }
    }

    #[test]
    fn a_request_names_install_time_url_and_count() {
        let ctx = Context::from_settings(
            &Settings::default(),
            Variant::Mas,
            None,
            0,
            &BTreeMap::new(),
        );
        let install = Install::new("00112233aabbccdd".to_owned(), 1_700_000_000);
        let now = OffsetDateTime::from_unix_timestamp(1_700_000_500).unwrap();
        let hit = Event::ViewOpened {
            view: crate::usage::taxonomy::View::Board,
        }
        .hit();
        let r = request(
            8,
            &Queued::new(hit, 1_700_000_400, Some(3)),
            &ctx,
            &install,
            now,
            1,
        );
        let p = pairs(&r);
        let get = |k: &str| p.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
        assert_eq!(get("idsite"), Some("8"));
        assert_eq!(get("_id"), Some("00112233aabbccdd"));
        assert_eq!(get("_idts"), Some("1700000000"));
        assert_eq!(get("url"), Some("app://gitoodo/board"));
        assert_eq!(get("e_c"), Some("view"));
        assert_eq!(get("e_n"), Some("board"));
        assert_eq!(get("e_v"), Some("3"));
        assert_eq!(get("cdt"), Some("1700000400"));
        assert_eq!(get("dimension2"), Some("mas"));
        let body = bulk_body(&[r]);
        assert!(body.starts_with(r#"{"requests":["?idsite=8"#), "{body}");
    }
}
