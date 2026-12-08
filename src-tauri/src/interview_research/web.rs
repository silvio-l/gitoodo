//! Anonymous, bounded HTTPS reads for interview research. Pin validated DNS answers on every hop.
use kuchikiki::traits::TendrilSink;
use std::net::IpAddr;
use std::time::Duration;
use url::Url;

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let [x, y, z, _] = a.octets();
            !matches!(x, 0 | 10 | 127 | 224..=255)
                && !matches!(
                    (x, y),
                    (100, 64..=127) | (169, 254) | (172, 16..=31) | (192, 168) | (198, 18..=19)
                )
                && !matches!(
                    (x, y, z),
                    (192, 0, 0 | 2) | (192, 88, 99) | (198, 51, 100) | (203, 0, 113)
                )
        }
        IpAddr::V6(a) => {
            let [x, y, ..] = a.segments();
            (0x2000..=0x3fff).contains(&x)
                && x != 0x2002
                && !(x == 0x2001 && (y < 0x200 || y == 0xdb8))
                && !(x == 0x3fff && y < 0x1000)
        }
    }
}

async fn download(mut url: Url) -> Result<(Url, String, String), String> {
    for _ in 0..5 {
        if url.scheme() != "https"
            || url.port_or_known_default() != Some(443)
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("Only public HTTPS pages are available".into());
        }
        let host = url.host_str().ok_or("Missing host")?;
        let addrs: Vec<_> = tokio::net::lookup_host((host, 443))
            .await
            .map_err(|_| "DNS failed")?
            .collect();
        if addrs.is_empty() || addrs.iter().any(|a| !public(a.ip())) {
            return Err("Private or reserved destination".into());
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .resolve_to_addrs(host, &addrs)
            .user_agent("Gitoodo interview research")
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| "HTTP client unavailable")?;
        let mut response = client
            .get(url.clone())
            .send()
            .await
            .map_err(|_| "Could not reach the public page")?;
        if response.status().is_redirection() {
            url = url
                .join(
                    response
                        .headers()
                        .get("location")
                        .and_then(|h| h.to_str().ok())
                        .ok_or("Missing redirect destination")?,
                )
                .map_err(|_| "Invalid redirect")?;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        let mime = response
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !mime.starts_with("text/")
            && !matches!(
                mime.as_str(),
                "application/xhtml+xml"
                    | "application/json"
                    | "application/xml"
                    | "application/rss+xml"
            )
        {
            return Err("Page is not text".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "Incomplete response")? {
            if bytes.len() + chunk.len() > 2_000_000 {
                return Err("Page exceeds the reading limit".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok((url, String::from_utf8_lossy(&bytes).into_owned(), mime));
    }
    Err("Redirect limit reached".into())
}
fn text(html: &str) -> String {
    let doc = kuchikiki::parse_html().one(html).document_node;
    if let Ok(nodes) = doc.select("script,style,nav,footer,header,noscript,svg,template") {
        for node in nodes {
            node.as_node().detach();
        }
    }
    let root = ["main", "article", "body"]
        .iter()
        .find_map(|s| doc.select_first(s).ok())
        .map_or(doc, |n| n.as_node().clone());
    root.descendants()
        .filter_map(|n| n.as_text().map(|t| t.borrow().to_string()))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub(super) async fn fetch(target: &str, offset: usize) -> Result<String, String> {
    let (url, raw, mime) = download(Url::parse(target).map_err(|_| "Invalid URL")?).await?;
    let body = if mime.contains("html") {
        text(&raw)
    } else {
        raw
    };
    Ok(format!("{url}\n{}", super::excerpt(&body, offset)))
}
/// Public queries use the anonymous Exa MCP search tool. Only return source links to the
/// interview, which can then read a chosen primary source through the bounded page reader.
pub(super) async fn search(query: &str) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Search client unavailable")?;
    let mut response = client
        .post("https://mcp.exa.ai/mcp")
        .header("Accept", "application/json, text/event-stream")
        .json(
            &serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"web_search_exa","arguments":{"query":query,"numResults":6}}}),
        )
        .send()
        .await
        .map_err(|_| "Public search unavailable")?
        .error_for_status()
        .map_err(|e| format!("Public search failed ({:?})", e.status()))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Incomplete search response")?
    {
        if bytes.len() + chunk.len() > 2_000_000 {
            return Err("Search response exceeds the reading limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let raw = String::from_utf8_lossy(&bytes);
    let envelope: serde_json::Value = serde_json::from_str(&raw)
        .ok()
        .or_else(|| {
            raw.lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .find_map(|line| serde_json::from_str(line.trim()).ok())
        })
        .ok_or("Invalid public search response")?;
    let mut links = Vec::new();
    for item in envelope
        .pointer("/result/content")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let mut title = "";
        for line in item["text"].as_str().unwrap_or_default().lines() {
            if let Some(name) = line.strip_prefix("Title: ") {
                title = name;
            }
            if let Some(href) = line.strip_prefix("URL: ")
                && let Ok(url) = Url::parse(href.trim())
                && url.scheme() == "https"
            {
                links.push(format!("{title} — {url}"));
            }
        }
    }
    if links.is_empty() {
        return Err(
            "No public search results. Refine the public query or fetch a known official URL."
                .into(),
        );
    }
    Ok(links.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_public_addresses_and_visible_page_text() {
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.169.254",
            "::ffff:127.0.0.1",
            "::1",
            "fd00::1",
            "2002:7f00:1::",
            "64:ff9b::7f00:1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        assert!(public("8.8.8.8".parse().unwrap()));
        assert_eq!(
            text("<main><script>hidden</script><p>public</p><p>evidence</p></main>"),
            "public evidence"
        );
    }
}
