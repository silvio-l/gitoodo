//! Origin rewriting for URLs reported by a forge.

use url::Url;

/// Replace scheme, host and port of `reported` with those of `account_base` and keep path, query
/// and fragment. Forges report URLs from their own `ROOT_URL`, which can be an internal hostname
/// or a wrong scheme; the user reaches the forge through the configured origin.
///
/// Sub-path installs: when `account_base` has a path prefix (`https://h/git`) and the reported
/// path does not start with it, the prefix is prepended.
///
/// # Errors
/// Fails when either URL cannot be parsed or has no host.
pub fn rewrite_origin(reported: &str, account_base: &str) -> Result<String, url::ParseError> {
    let mut out = Url::parse(reported)?;
    let base = Url::parse(account_base)?;
    let prefix = base.path().trim_end_matches('/');
    if !prefix.is_empty() {
        let path = out.path();
        let has_prefix = path == prefix || path.starts_with(&format!("{prefix}/"));
        if !has_prefix {
            let joined = format!("{prefix}{path}");
            out.set_path(&joined);
        }
    }
    out.set_scheme(base.scheme())
        .map_err(|()| url::ParseError::RelativeUrlWithoutBase)?;
    out.set_host(base.host_str())?;
    out.set_port(base.port())
        .map_err(|()| url::ParseError::InvalidPort)?;
    Ok(out.into())
}

/// Web page below `base` (a repo's `html_url`): appends path segments and query pairs, encoded.
/// Returns `base` unchanged when it is not a valid URL.
#[must_use]
pub fn web_url(base: &str, segments: &[&str], query: &[(&str, &str)]) -> String {
    let Ok(mut url) = Url::parse(base) else {
        return base.to_owned();
    };
    if let Ok(mut path) = url.path_segments_mut() {
        path.pop_if_empty().extend(segments);
    }
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    url.into()
}

#[cfg(test)]
mod tests {
    use super::{rewrite_origin, web_url};

    #[test]
    fn web_url_appends_segments_and_encodes_query() {
        assert_eq!(
            web_url(
                "https://h/o/r/",
                &["-", "issues"],
                &[("label_name[]", "an:mensch")]
            ),
            "https://h/o/r/-/issues?label_name%5B%5D=an%3Amensch"
        );
        assert_eq!(web_url("not a url", &["issues"], &[]), "not a url");
    }

    #[test]
    fn replaces_host_and_keeps_path_query_fragment() {
        let out = rewrite_origin(
            "http://internal:3000/o/r/issues/4?x=1#c2",
            "https://forge.example.com",
        );
        assert_eq!(
            out.unwrap(),
            "https://forge.example.com/o/r/issues/4?x=1#c2"
        );
    }

    #[test]
    fn takes_port_from_account() {
        let out = rewrite_origin("https://a.example/o/r", "http://192.168.1.20:3000/");
        assert_eq!(out.unwrap(), "http://192.168.1.20:3000/o/r");
    }

    #[test]
    fn drops_reported_port_when_account_has_none() {
        let out = rewrite_origin("http://internal:3000/o/r", "https://forge.example.com");
        assert_eq!(out.unwrap(), "https://forge.example.com/o/r");
    }

    #[test]
    fn prepends_missing_sub_path() {
        let out = rewrite_origin("http://internal/o/r", "https://h.example/git/");
        assert_eq!(out.unwrap(), "https://h.example/git/o/r");
    }

    #[test]
    fn keeps_existing_sub_path() {
        let out = rewrite_origin("http://internal/git/o/r", "https://h.example/git");
        assert_eq!(out.unwrap(), "https://h.example/git/o/r");
    }

    #[test]
    fn sub_path_prefix_must_match_whole_segment() {
        let out = rewrite_origin("http://internal/gitlab/o", "https://h.example/git");
        assert_eq!(out.unwrap(), "https://h.example/git/gitlab/o");
    }

    #[test]
    fn rejects_garbage() {
        assert!(rewrite_origin("not a url", "https://h.example").is_err());
    }
}
