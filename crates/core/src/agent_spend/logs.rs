//! The tokens of one run, from the agent's own session log in the run's worktree (#1713). Each
//! reader takes the agent's home folder, the worktree and the run's start (unix milliseconds) and
//! counts every model call written since then:
//!
//! * Claude Code: every transcript in the worktree's project folder (sub-agent transcripts
//!   included); per assistant message `message.model` and `message.usage` (input, output, cache
//!   reads, cache writes split by `cache_creation.ephemeral_1h_input_tokens`). A message is
//!   written once per content block with the same usage, so each message id counts once.
//! * Codex: every session log whose `session_meta.cwd` is the worktree; the model of the latest
//!   `turn_context`, the tokens as the growth of `token_count`'s `total_token_usage` (its
//!   `input_tokens` hold the cached ones, which are taken out).
//! * Gemini CLI: its chat records in `tmp/<project>/chats/`; per `gemini` message `model` and
//!   `tokens` (`input` holds the cached ones; `thoughts` count as output, `tool` as input).
//! * Antigravity: the conversations whose workspace (`cache/conversation_metadata.json`) is the
//!   worktree; per `PLANNER_RESPONSE` line of `brain/<id>/.system_generated/logs/
//!   transcript_full.jsonl` its `model`, `input_tokens` (holding the cached ones),
//!   `cache_read_tokens` and `output_tokens`, each step once.
//!
//! A line or file that does not read is skipped: the figures are an estimate's base, never a
//! reason to fail a run. Only counts leave a log, never its text.

use super::{Tokens, band, merge};
use crate::agent::cleanup::{claude::project_name, gemini::project_hash};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Largest log read; longer ones are read up to here.
const MAX_BYTES: u64 = 256 * 1024 * 1024;

/// The forms a worktree may be recorded under: as given and resolved.
fn forms(worktree: &Path) -> Vec<PathBuf> {
    let mut out = vec![worktree.to_path_buf()];
    if let Ok(real) = worktree.canonicalize()
        && real != worktree
    {
        out.push(real);
    }
    out
}

/// Unix milliseconds of an RFC 3339 time.
fn ms_of(value: Option<&Value>) -> Option<i64> {
    let text = value?.as_str()?;
    let at =
        time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).ok()?;
    i64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()
}

fn count(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Files below `dir` (at most `depth` folders down) whose name passes `wanted` and that changed
/// since `since_ms`.
fn files_since(
    dir: &Path,
    depth: u8,
    since_ms: i64,
    wanted: &dyn Fn(&str) -> bool,
) -> Vec<PathBuf> {
    let since = std::time::UNIX_EPOCH
        + std::time::Duration::from_millis(
            u64::try_from(since_ms.saturating_sub(5_000)).unwrap_or(0),
        );
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0_u8)];
    while let Some((dir, level)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && level < depth {
                stack.push((entry.path(), level + 1));
                continue;
            }
            let name = entry.file_name();
            if !kind.is_file() || !wanted(&name.to_string_lossy()) {
                continue;
            }
            if entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|m| m >= since)
            {
                out.push(entry.path());
            }
        }
    }
    out.sort();
    out
}

fn read(path: &Path) -> Option<String> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    file.take(MAX_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

fn json_lines(text: &str) -> impl Iterator<Item = Value> + '_ {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
}

/// Claude Code's tokens of the runs in `worktree` since `since_ms`; `home` is `~/.claude`.
#[must_use]
pub fn claude(home: &Path, worktree: &Path, since_ms: i64) -> Vec<Tokens> {
    let mut seen: HashMap<String, Tokens> = HashMap::new();
    let mut out = Vec::new();
    let names: Vec<String> = forms(worktree)
        .iter()
        .filter_map(|p| project_name(&p.display().to_string()))
        .collect();
    let mut dirs: Vec<PathBuf> = names
        .iter()
        .map(|n| home.join("projects").join(n))
        .collect();
    dirs.dedup();
    for dir in dirs {
        for file in files_since(&dir, 2, since_ms, &|n| n.ends_with(".jsonl")) {
            let Some(text) = read(&file) else { continue };
            for line in json_lines(&text) {
                if line.get("type").and_then(Value::as_str) != Some("assistant") {
                    continue;
                }
                if ms_of(line.get("timestamp")).is_some_and(|at| at < since_ms) {
                    continue;
                }
                let Some(message) = line.get("message") else {
                    continue;
                };
                let Some(tokens) = claude_tokens(message) else {
                    continue;
                };
                match message.get("id").and_then(Value::as_str) {
                    // The last line of a message carries its final usage.
                    Some(id) => {
                        seen.insert(id.to_owned(), tokens);
                    }
                    None => merge(&mut out, &tokens),
                }
            }
        }
    }
    let mut ids: Vec<_> = seen.into_iter().collect();
    ids.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, tokens) in ids {
        merge(&mut out, &tokens);
    }
    out
}

/// The tokens of one Claude API message.
fn claude_tokens(message: &Value) -> Option<Tokens> {
    let model = message.get("model")?.as_str()?;
    // Claude Code's own notes ("<synthetic>") reach no model.
    if model.starts_with('<') {
        return None;
    }
    let usage = message.get("usage")?;
    let input = count(usage, "input_tokens");
    let cache_read = count(usage, "cache_read_input_tokens");
    let written = count(usage, "cache_creation_input_tokens");
    let long = usage
        .get("cache_creation")
        .map_or(0, |c| count(c, "ephemeral_1h_input_tokens"))
        .min(written);
    Some(Tokens {
        model: model.to_owned(),
        over: band(input + cache_read + written),
        input,
        output: count(usage, "output_tokens"),
        cache_read,
        cache_write: written - long,
        cache_write_long: long,
    })
}

/// Codex's tokens of the runs in `worktree` since `since_ms`; `home` is `~/.codex`.
#[must_use]
pub fn codex(home: &Path, worktree: &Path, since_ms: i64) -> Vec<Tokens> {
    let trees: Vec<String> = forms(worktree)
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    let mut out = Vec::new();
    let wanted = |n: &str| n.starts_with("rollout-") && n.ends_with(".jsonl");
    for file in files_since(&home.join("sessions"), 3, since_ms, &wanted) {
        let Some(text) = read(&file) else { continue };
        let mut lines = json_lines(&text).peekable();
        let ours = lines.peek().is_some_and(|first| {
            first.get("type").and_then(Value::as_str) == Some("session_meta")
                && first
                    .pointer("/payload/cwd")
                    .and_then(Value::as_str)
                    .is_some_and(|cwd| trees.iter().any(|t| t == cwd))
        });
        if !ours {
            continue;
        }
        codex_file(lines, since_ms, &mut out);
    }
    out
}

/// The tokens of one Codex session log.
fn codex_file(lines: impl Iterator<Item = Value>, since_ms: i64, out: &mut Vec<Tokens>) {
    let mut model = String::new();
    let mut before = Tokens::default();
    for line in lines {
        let payload = line.get("payload");
        match line.get("type").and_then(Value::as_str) {
            Some("turn_context") => {
                if let Some(m) = payload.and_then(|p| p.get("model")).and_then(Value::as_str) {
                    m.clone_into(&mut model);
                }
            }
            Some("event_msg")
                if payload.and_then(|p| p.get("type")).and_then(Value::as_str)
                    == Some("token_count") =>
            {
                let Some(info) = payload.and_then(|p| p.get("info")) else {
                    continue;
                };
                let Some(total) = info.get("total_token_usage") else {
                    continue;
                };
                let cached = count(total, "cached_input_tokens");
                let now = Tokens {
                    model: model.clone(),
                    over: 0,
                    input: count(total, "input_tokens").saturating_sub(cached),
                    output: count(total, "output_tokens"),
                    cache_read: cached,
                    cache_write: count(total, "cache_write_input_tokens"),
                    cache_write_long: 0,
                };
                let grown = Tokens {
                    model: model.clone(),
                    over: info
                        .get("last_token_usage")
                        .map_or(0, |l| band(count(l, "input_tokens"))),
                    input: now.input.saturating_sub(before.input),
                    output: now.output.saturating_sub(before.output),
                    cache_read: now.cache_read.saturating_sub(before.cache_read),
                    cache_write: now.cache_write.saturating_sub(before.cache_write),
                    cache_write_long: 0,
                };
                before = now;
                if ms_of(line.get("timestamp")).is_none_or(|at| at >= since_ms) {
                    merge(out, &grown);
                }
            }
            _ => {}
        }
    }
}

/// Gemini CLI's tokens of the runs in `worktree` since `since_ms`; `home` is `~/.gemini`.
#[must_use]
pub fn gemini(home: &Path, worktree: &Path, since_ms: i64) -> Vec<Tokens> {
    let trees = forms(worktree);
    let tmp = home.join("tmp");
    let mut dirs: Vec<PathBuf> = trees.iter().map(|t| tmp.join(project_hash(t))).collect();
    // Newer versions name the folder briefly and write the project into `.project_root`.
    if let Ok(entries) = std::fs::read_dir(&tmp) {
        for entry in entries.flatten() {
            let path = entry.path();
            let named = std::fs::read_to_string(path.join(".project_root")).ok();
            if named.is_some_and(|n| trees.iter().any(|t| Path::new(n.trim()) == t)) {
                dirs.push(path);
            }
        }
    }
    dirs.sort();
    dirs.dedup();
    let mut seen: HashMap<String, Tokens> = HashMap::new();
    let mut out = Vec::new();
    let wanted = |n: &str| n.ends_with(".json") || n.ends_with(".jsonl");
    for dir in dirs {
        for file in files_since(&dir.join("chats"), 0, since_ms, &wanted) {
            let Some(text) = read(&file) else { continue };
            // One record with its messages, or (newer versions) one message per line.
            let record = serde_json::from_str::<Value>(&text).ok();
            let messages: Vec<Value> = match record
                .as_ref()
                .and_then(|r| r.get("messages"))
                .and_then(Value::as_array)
            {
                Some(list) => list.clone(),
                None => json_lines(&text).collect(),
            };
            for message in messages {
                if message.get("type").and_then(Value::as_str) != Some("gemini") {
                    continue;
                }
                if ms_of(message.get("timestamp")).is_some_and(|at| at < since_ms) {
                    continue;
                }
                let Some(tokens) = gemini_tokens(&message) else {
                    continue;
                };
                match message.get("id").and_then(Value::as_str) {
                    Some(id) => {
                        seen.insert(id.to_owned(), tokens);
                    }
                    None => merge(&mut out, &tokens),
                }
            }
        }
    }
    let mut ids: Vec<_> = seen.into_iter().collect();
    ids.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, tokens) in ids {
        merge(&mut out, &tokens);
    }
    out
}

/// The local path a `file://` URI names (percent escapes decoded; `/C:/x` read as `C:/x`).
pub(crate) fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(rest.get(i + 1..i + 3)?, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let text = String::from_utf8(out).ok()?;
    let drive = text.len() > 3 && text.as_bytes()[2] == b':' && text.starts_with('/');
    Some(PathBuf::from(if drive { &text[1..] } else { &text }))
}

/// Whether two paths name the same folder as written (case folded and either slash on Windows).
fn same_tree(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        let key = |p: &Path| {
            p.to_string_lossy()
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_lowercase()
        };
        key(a) == key(b)
    } else {
        a == b
    }
}

/// Antigravity's tokens of the runs in `worktree` since `since_ms`; `home` is
/// `~/.gemini/antigravity-cli`.
#[must_use]
pub fn antigravity(home: &Path, worktree: &Path, since_ms: i64) -> Vec<Tokens> {
    let trees = forms(worktree);
    let Some(meta) = read(&home.join("cache").join("conversation_metadata.json"))
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return Vec::new();
    };
    let Some(conversations) = meta.get("conversations").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut ids: Vec<&str> = conversations
        .iter()
        .filter(|(_, entry)| {
            entry
                .pointer("/summary/WorkspaceURIs")
                .and_then(Value::as_array)
                .is_some_and(|uris| {
                    uris.iter()
                        .filter_map(Value::as_str)
                        .filter_map(file_uri_path)
                        .any(|p| trees.iter().any(|t| same_tree(&p, t)))
                })
        })
        .map(|(id, _)| id.as_str())
        .filter(|id| {
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .collect();
    ids.sort_unstable();
    let mut out = Vec::new();
    for id in ids {
        let file = home
            .join("brain")
            .join(id)
            .join(".system_generated")
            .join("logs")
            .join("transcript_full.jsonl");
        let mut steps: HashMap<u64, Tokens> = HashMap::new();
        for file in files_since(file.parent().unwrap_or(&file), 0, since_ms, &|n: &str| {
            n == "transcript_full.jsonl"
        }) {
            let Some(text) = read(&file) else { continue };
            for line in json_lines(&text) {
                if line.get("type").and_then(Value::as_str) != Some("PLANNER_RESPONSE") {
                    continue;
                }
                if ms_of(line.get("created_at")).is_some_and(|at| at < since_ms) {
                    continue;
                }
                let Some(model) = line.get("model").and_then(Value::as_str) else {
                    continue;
                };
                let prompt = count(&line, "input_tokens");
                let cached = count(&line, "cache_read_tokens").min(prompt);
                let tokens = Tokens {
                    model: model.to_owned(),
                    over: band(prompt),
                    input: prompt - cached,
                    output: count(&line, "output_tokens"),
                    cache_read: cached,
                    cache_write: 0,
                    cache_write_long: 0,
                };
                match line.get("step_index").and_then(Value::as_u64) {
                    Some(step) => {
                        steps.insert(step, tokens);
                    }
                    None => merge(&mut out, &tokens),
                }
            }
        }
        let mut steps: Vec<_> = steps.into_iter().collect();
        steps.sort_by_key(|(step, _)| *step);
        for (_, tokens) in steps {
            merge(&mut out, &tokens);
        }
    }
    out
}

/// The tokens of one Gemini message.
fn gemini_tokens(message: &Value) -> Option<Tokens> {
    let model = message.get("model")?.as_str()?;
    let tokens = message.get("tokens")?;
    let prompt = count(tokens, "input");
    let cached = count(tokens, "cached").min(prompt);
    Some(Tokens {
        model: model.to_owned(),
        over: band(prompt),
        input: prompt - cached + count(tokens, "tool"),
        output: count(tokens, "output") + count(tokens, "thoughts"),
        cache_read: cached,
        cache_write: 0,
        cache_write_long: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_795_000_000_000;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn claude_counts_each_message_once_and_splits_the_cache_writes() {
        let home = tempfile::tempdir().unwrap();
        let tree = Path::new("/w/gitoodo/app/7");
        let dir = home
            .path()
            .join("projects")
            .join(project_name("/w/gitoodo/app/7").unwrap());
        let msg = |id: &str, ts: &str| {
            format!(
                r#"{{"type":"assistant","timestamp":"{ts}","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"input_tokens":2,"cache_creation_input_tokens":300,"cache_read_input_tokens":1000,"output_tokens":50,"cache_creation":{{"ephemeral_1h_input_tokens":200}}}}}}}}"#
            )
        };
        let text = [
            msg("m1", "2026-11-19T09:00:00Z"),
            msg("m1", "2026-11-19T09:00:00Z"),
            msg("m2", "2026-11-19T09:01:00Z"),
            // Before the run: not counted.
            msg("m0", "2020-01-01T00:00:00Z"),
            r#"{"type":"assistant","message":{"id":"s","model":"<synthetic>","usage":{"output_tokens":9}}}"#.into(),
            r#"{"type":"user","message":{"content":"hi"}}"#.into(),
            "not json".into(),
        ]
        .join("\n");
        write(&dir.join("abc.jsonl"), &text);
        write(
            &dir.join("abc/subagents/agent-1.jsonl"),
            &msg("m3", "2026-11-19T09:02:00Z"),
        );
        let got = claude(home.path(), tree, START);
        assert_eq!(got.len(), 1);
        let t = &got[0];
        assert_eq!(t.model, "claude-opus-5-5");
        assert_eq!((t.input, t.output, t.cache_read), (6, 150, 3000));
        assert_eq!((t.cache_write, t.cache_write_long), (300, 600));
    }

    #[test]
    fn codex_counts_the_growth_of_its_totals_for_its_own_worktree_only() {
        let home = tempfile::tempdir().unwrap();
        let total = |input: u64, cached: u64, output: u64| {
            format!(
                r#"{{"timestamp":"2026-11-19T09:00:00Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{input},"cached_input_tokens":{cached},"output_tokens":{output}}},"last_token_usage":{{"input_tokens":300000}}}}}}}}"#
            )
        };
        let log = [
            r#"{"type":"session_meta","payload":{"id":"x","cwd":"/w/app/7"}}"#.to_owned(),
            r#"{"type":"turn_context","payload":{"model":"gpt-6-astra"}}"#.to_owned(),
            total(1000, 600, 10),
            // The same totals again (a limits update): nothing new.
            total(1000, 600, 10),
            total(1500, 900, 30),
            r#"{"type":"event_msg","payload":{"type":"token_count","info":null}}"#.to_owned(),
        ]
        .join("\n");
        write(
            &home.path().join("sessions/2026/11/19/rollout-a.jsonl"),
            &log,
        );
        write(
            &home.path().join("sessions/2026/11/19/rollout-b.jsonl"),
            &log.replace("/w/app/7", "/elsewhere"),
        );
        let got = codex(home.path(), Path::new("/w/app/7"), START);
        assert_eq!(got.len(), 1);
        let t = &got[0];
        assert_eq!(t.model, "gpt-6-astra");
        assert_eq!(t.over, 272_000);
        assert_eq!((t.input, t.cache_read, t.output), (600, 900, 30));
    }

    #[test]
    fn gemini_reads_its_chat_records_by_project_hash_and_short_name() {
        let home = tempfile::tempdir().unwrap();
        let tree = Path::new("/w/app/9");
        let record = r#"{"messages":[
            {"id":"u","type":"user","content":"x"},
            {"id":"g1","type":"gemini","timestamp":"2026-11-19T09:00:00Z","model":"gemini-3.1-pro-preview",
             "tokens":{"input":1000,"output":20,"cached":400,"thoughts":5,"tool":3,"total":1028}}]}"#;
        write(
            &home
                .path()
                .join("tmp")
                .join(project_hash(tree))
                .join("chats/session-1.json"),
            record,
        );
        let short = home.path().join("tmp/app-9");
        write(&short.join(".project_root"), "/w/app/9\n");
        write(
            &short.join("chats/session-2.jsonl"),
            r#"{"id":"g2","type":"gemini","model":"gemini-3.1-pro-preview","tokens":{"input":10,"output":1}}"#,
        );
        let got = gemini(home.path(), tree, START);
        assert_eq!(got.len(), 1);
        let t = &got[0];
        assert_eq!((t.input, t.cache_read, t.output), (613, 400, 26));
    }
}
