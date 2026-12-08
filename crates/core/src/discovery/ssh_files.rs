//! Machines this computer already knows from its SSH setup (#440): host aliases of
//! `~/.ssh/config` (with `Include`) and plain-text entries of `~/.ssh/known_hosts`. Nothing here
//! opens a connection; wildcard patterns are skipped and hashed `known_hosts` entries only answer
//! "was this machine connected before?".

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit as _, Mac as _};
use sha1::Sha1;

/// How deep `Include` may nest before the rest is ignored (OpenSSH uses 16 as well).
const MAX_INCLUDE_DEPTH: usize = 16;

/// One concrete `Host` alias with the settings `ssh` would use for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigHost {
    pub alias: String,
    /// `HostName`, or the alias itself when none is set.
    pub host_name: String,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub identity_file: Option<String>,
    /// `HostKeyAlias`: the name `ssh` looks the host key up under in `known_hosts`.
    pub host_key_alias: Option<String>,
}

/// One `Host`/`Match` block in file order.
#[derive(Debug, Default)]
struct Block {
    patterns: Vec<String>,
    /// `Match` blocks depend on runtime conditions and never apply here.
    is_match: bool,
    options: Vec<(String, String)>,
}

/// Splits `Keyword value`, `Keyword=value` and `Keyword "quoted value"`.
fn split_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let cut = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..cut].to_ascii_lowercase();
    let rest = line[cut..].trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    Some((key, rest.trim().to_owned()))
}

/// Words of a value, honouring double quotes.
fn words(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for c in value.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// `*` and `?` glob match, case-insensitive like OpenSSH host patterns.
fn wildcard(pattern: &str, text: &str) -> bool {
    fn go(p: &[u8], t: &[u8]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some((b'*', rest)) => {
                (0..=t.len()).any(|i| t.get(i..).is_some_and(|tail| go(rest, tail)))
            }
            Some((b'?', rest)) => t.split_first().is_some_and(|(_, tail)| go(rest, tail)),
            Some((c, rest)) => t
                .split_first()
                .is_some_and(|(d, tail)| c.eq_ignore_ascii_case(d) && go(rest, tail)),
        }
    }
    go(pattern.as_bytes(), text.as_bytes())
}

fn is_pattern(word: &str) -> bool {
    word.contains(['*', '?', '!'])
}

/// Whether a `Host` line's patterns select `alias` (a negated match wins over everything).
fn block_matches(patterns: &[String], alias: &str) -> bool {
    let mut hit = false;
    for p in patterns {
        if let Some(neg) = p.strip_prefix('!') {
            if wildcard(neg, alias) {
                return false;
            }
        } else if wildcard(p, alias) {
            hit = true;
        }
    }
    hit
}

fn expand_tilde(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if path == "~" => home.to_path_buf(),
        None => PathBuf::from(path),
    }
}

/// Files an `Include` word names: `~` expanded, relative paths below `~/.ssh`, globs sorted.
fn include_files(word: &str, home: &Path) -> Vec<PathBuf> {
    let path = expand_tilde(word, home);
    let path = if path.is_absolute() {
        path
    } else {
        home.join(".ssh").join(path)
    };
    let Some(text) = path.to_str() else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = glob::glob(text)
        .map(|paths| {
            paths
                .filter_map(Result::ok)
                .filter(|p| p.is_file())
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

/// Reads one config file into `blocks`, following `Include` lines in place.
fn read_into(path: &Path, home: &Path, depth: usize, blocks: &mut Vec<Block>) {
    if depth > MAX_INCLUDE_DEPTH {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    for line in text.lines() {
        let Some((key, value)) = split_line(line) else {
            continue;
        };
        match key.as_str() {
            "host" => blocks.push(Block {
                patterns: words(&value),
                ..Block::default()
            }),
            "match" => blocks.push(Block {
                is_match: true,
                ..Block::default()
            }),
            "include" => {
                for word in words(&value) {
                    for file in include_files(&word, home) {
                        read_into(&file, home, depth + 1, blocks);
                    }
                }
            }
            _ => {
                if let Some(block) = blocks.last_mut() {
                    block.options.push((key, value));
                } else {
                    // Options before the first `Host` apply to every host.
                    blocks.push(Block {
                        patterns: vec!["*".to_owned()],
                        options: vec![(key, value)],
                        ..Block::default()
                    });
                }
            }
        }
    }
}

/// The first value of `key` over all blocks that select `alias` (OpenSSH: first one wins).
fn first_value(blocks: &[Block], alias: &str, key: &str) -> Option<String> {
    blocks
        .iter()
        .filter(|b| !b.is_match && block_matches(&b.patterns, alias))
        .flat_map(|b| b.options.iter())
        .find(|(k, _)| k == key)
        .and_then(|(_, v)| words(v).into_iter().next())
}

/// Every concrete alias of the config at `path` (usually `~/.ssh/config`), in file order.
#[must_use]
pub fn config_hosts(path: &Path, home: &Path) -> Vec<ConfigHost> {
    let mut blocks = Vec::new();
    read_into(path, home, 0, &mut blocks);
    let mut seen = HashSet::new();
    let mut hosts = Vec::new();
    for block in blocks.iter().filter(|b| !b.is_match) {
        for alias in block.patterns.iter().filter(|p| !is_pattern(p)) {
            if !seen.insert(alias.to_ascii_lowercase()) {
                continue;
            }
            let value = |key: &str| first_value(&blocks, alias, key);
            hosts.push(ConfigHost {
                alias: alias.clone(),
                host_name: value("hostname")
                    .map_or_else(|| alias.clone(), |h| h.replace("%h", alias)),
                port: value("port").and_then(|p| p.parse().ok()),
                user: value("user"),
                identity_file: value("identityfile"),
                host_key_alias: value("hostkeyalias"),
            });
        }
    }
    hosts
}

/// One plain-text `known_hosts` name with its port (22 unless written as `[host]:port`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownHost {
    pub host: String,
    pub port: u16,
}

/// `known_hosts` split into readable names and the salted hashes of hidden ones.
#[derive(Debug, Default)]
pub struct KnownHosts {
    pub plain: Vec<KnownHost>,
    hashed: Vec<(Vec<u8>, Vec<u8>)>,
}

fn parse_name(word: &str) -> Option<KnownHost> {
    if word.is_empty() || is_pattern(word) {
        return None;
    }
    if let Some(rest) = word.strip_prefix('[') {
        let (host, port) = rest.split_once("]:")?;
        return Some(KnownHost {
            host: host.to_owned(),
            port: port.parse().ok()?,
        });
    }
    Some(KnownHost {
        host: word.to_owned(),
        port: 22,
    })
}

fn parse_hashed(word: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut parts = word.strip_prefix("|1|")?.split('|');
    let salt = STANDARD.decode(parts.next()?).ok()?;
    let hash = STANDARD.decode(parts.next()?).ok()?;
    Some((salt, hash))
}

/// Parses `known_hosts` text; markers (`@cert-authority`, `@revoked`) and patterns are skipped.
#[must_use]
pub fn parse_known_hosts(text: &str) -> KnownHosts {
    let mut out = KnownHosts::default();
    let mut seen = HashSet::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('@') {
            continue;
        }
        let Some(names) = line.split_whitespace().next() else {
            continue;
        };
        if names.starts_with('|') {
            out.hashed.extend(parse_hashed(names));
            continue;
        }
        for host in names.split(',').filter_map(parse_name) {
            if seen.insert((host.host.to_ascii_lowercase(), host.port)) {
                out.plain.push(host);
            }
        }
    }
    out
}

impl KnownHosts {
    /// Whether `host` on `port` appears in the file, readable or hashed.
    #[must_use]
    pub fn contains(&self, host: &str, port: u16) -> bool {
        if self
            .plain
            .iter()
            .any(|k| k.port == port && k.host.eq_ignore_ascii_case(host))
        {
            return true;
        }
        let name = if port == 22 {
            host.to_owned()
        } else {
            format!("[{host}]:{port}")
        };
        self.hashed.iter().any(|(salt, hash)| {
            Hmac::<Sha1>::new_from_slice(salt).is_ok_and(|mut mac| {
                mac.update(name.as_bytes());
                mac.verify_slice(hash).is_ok()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_follow_openssh() {
        assert!(wildcard("*.lan", "nas.lan"));
        assert!(wildcard("h?st", "HOST"));
        assert!(!wildcard("*.lan", "nas.local"));
        assert!(block_matches(&["*".into(), "!secret".into()], "nas"));
        assert!(!block_matches(&["*".into(), "!secret".into()], "secret"));
    }

    #[test]
    fn hashed_entries_match_only_their_name() {
        // `ssh-keygen -H` output for "build.lan" with a fixed salt.
        let salt = b"0123456789abcdefghij";
        let mut mac = Hmac::<Sha1>::new_from_slice(salt).unwrap();
        mac.update(b"[build.lan]:2222");
        let hash = mac.finalize().into_bytes();
        let line = format!(
            "|1|{}|{} ssh-ed25519 AAAA\n",
            STANDARD.encode(salt),
            STANDARD.encode(hash)
        );
        let known = parse_known_hosts(&line);
        assert!(known.plain.is_empty());
        assert!(known.contains("build.lan", 2222));
        assert!(!known.contains("build.lan", 22));
        assert!(!known.contains("other.lan", 2222));
    }
}
