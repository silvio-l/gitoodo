//! What an issue body names as local input (pure).

/// One input the issue names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// A path relative to the repository, as written (no leading `./`, no trailing `/`).
    Path(String),
    /// An agent session transcript by its id (lower-case UUID).
    Session(String),
    /// One of Gitoodo's own log files on the main host by its file name (`log:dispatcher.jsonl`,
    /// a rotated `log:dispatcher.jsonl.1`, `log:gitoodo.log`), see [`log_name`].
    Log(String),
}

/// How a log file of Gitoodo is named as an input: `log:<file name>`.
pub const LOG_PREFIX: &str = "log:";

/// Longest log file name an input may name.
const MAX_LOG_NAME: usize = 100;

/// The log file `name` names (after [`LOG_PREFIX`]): a plain file name in Gitoodo's log folder
/// (`<process>.jsonl`, `<process>-<pid>.jsonl`, the app's `gitoodo.log`, each also rotated with
/// `.1` … `.N`); a bare process name means its `.jsonl` (`dispatcher` → `dispatcher.jsonl`).
/// `None` for anything else: a folder, a path, a lock or stderr file.
#[must_use]
pub fn log_name(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty()
        || name.len() > MAX_LOG_NAME
        || name.starts_with('.')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return None;
    }
    let name = if name.contains('.') {
        name.to_owned()
    } else {
        format!("{name}.jsonl")
    };
    let base = name
        .rsplit_once('.')
        .filter(|(_, tail)| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()))
        .map_or(name.as_str(), |(base, _)| base);
    let stem = base
        .strip_suffix(".jsonl")
        .or_else(|| (base == "gitoodo.log").then_some("gitoodo"))?;
    (!stem.is_empty() && !stem.contains('.')).then_some(name)
}

/// Longest path an issue may name.
const MAX_PATH: usize = 300;
/// Most inputs one issue names.
const MAX_NAMED: usize = 64;

/// Whether `text` is a UUID (`8-4-4-4-12` hex digits).
fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// The session ids of `<uuid>.jsonl` anywhere in `body`.
fn sessions(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = body[from..].find(".jsonl") {
        let end = from + at;
        if end >= 36 && body.is_char_boundary(end - 36) {
            let id = &body[end - 36..end];
            if is_uuid(id) {
                out.push(id.to_ascii_lowercase());
            }
        }
        from = end + ".jsonl".len();
    }
    out
}

/// The inline code spans of `body` outside fenced blocks (single backticks only).
fn code_spans(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut rest = line;
        while let Some(open) = rest.find('`') {
            let after = &rest[open + 1..];
            if after.starts_with('`') {
                // A double-backtick span or an empty one: skip the run.
                rest = after.trim_start_matches('`');
                continue;
            }
            let Some(close) = after.find('`') else { break };
            out.push(&after[..close]);
            rest = &after[close + 1..];
        }
    }
    out
}

/// A repository-relative path in `span`, or `None` when it is no such path (a command, an
/// absolute or home path, a URL, a glob, a path leaving the repository).
fn repo_path(span: &str) -> Option<String> {
    let span = span.trim();
    if !(span.contains('/') || span.contains('.')) {
        return None;
    }
    plain_path(span)
}

/// `span` as a path relative to the repository, also a bare name (`fixtures`); `None` for an
/// absolute or home path, a URL, a glob or a path leaving the repository.
fn plain_path(span: &str) -> Option<String> {
    let span = span.trim();
    if span.is_empty()
        || span.len() > MAX_PATH
        || span.chars().any(|c| c.is_whitespace() || c.is_control())
        || span.starts_with(['/', '~', '-', '$', '\\'])
        || span.contains("://")
        || span.contains([
            '*', '?', '[', ']', '{', '}', '<', '>', '|', '"', '\'', ':', '\\', '#',
        ])
    {
        return None;
    }
    let path = span.strip_prefix("./").unwrap_or(span);
    let path = path.trim_end_matches('/');
    if path.is_empty()
        || path.split('/').any(|part| {
            part.is_empty() || part == "." || part == ".." || part.eq_ignore_ascii_case(".git")
        })
    {
        return None;
    }
    Some(path.to_owned())
}

/// The inputs `body` names: every session transcript id (`<uuid>.jsonl`), then each path in
/// inline code, in order, each once, at most [`MAX_NAMED`].
#[must_use]
pub fn named(body: &str) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    for id in sessions(body) {
        let item = Named::Session(id);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    for span in code_spans(body) {
        if let Some(name) = span.trim().strip_prefix(LOG_PREFIX) {
            if let Some(name) = log_name(name) {
                let item = Named::Log(name);
                if !out.contains(&item) {
                    out.push(item);
                }
            }
            continue;
        }
        // A transcript is named by its id; its path belongs to the machine that wrote it.
        if span.trim_end().ends_with(".jsonl") && !sessions(span).is_empty() {
            continue;
        }
        if let Some(path) = repo_path(span) {
            let item = Named::Path(path);
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out.truncate(MAX_NAMED);
    out
}

/// Most paths one `gitoodo worker needs --data` names.
pub const MAX_DATA: usize = 8;

/// The input one argument names (`gitoodo worker input <path>`): a repository-relative path, a
/// session transcript (`<uuid>.jsonl`, with or without its folder) or a log file of Gitoodo
/// (`log:dispatcher.jsonl`), by the same rules as in an issue body.
#[must_use]
pub fn requested(arg: &str) -> Option<Named> {
    let arg = arg.trim();
    if arg.is_empty() || arg.contains('`') || arg.contains('\n') {
        return None;
    }
    named(&format!("`{arg}`")).into_iter().next()
}

/// How a named input reads in a message (`notes/plan.md`, `<uuid>.jsonl`).
#[must_use]
pub fn shown(named: &Named) -> String {
    match named {
        Named::Path(path) => path.clone(),
        Named::Session(id) => format!("{id}.jsonl"),
        Named::Log(name) => format!("{LOG_PREFIX}{name}"),
    }
}

/// Why an argument is no input (`gitoodo worker input`, `needs --data`).
#[must_use]
pub fn not_requested(arg: &str) -> String {
    let arg: String = arg.trim().chars().take(MAX_PATH).collect();
    format!(
        "`{arg}` is no path in the repository, no session transcript (`<id>.jsonl`) and no log \
         file of Gitoodo (`log:dispatcher.jsonl`)"
    )
}

/// A file outside the repository in the home folder of the person's main machine, as a worker
/// names it for `gitoodo worker needs --data` (`~/.config/tool/run.py`): `~/` and a relative
/// path below it, no glob, no `..`. Only a name: nothing is copied, the issue goes to the main
/// machine, where its worker reads and changes the file in place.
#[must_use]
pub fn home_path(arg: &str) -> Option<String> {
    let rest = arg.trim().strip_prefix("~/")?;
    plain_path(rest).map(|path| format!("~/{path}"))
}

/// The local files of a `--data` value: split at commas and spaces, each a path, transcript or
/// log file [`requested`] accepts or a [`home_path`], each once.
///
/// # Errors
/// No path, one that is none, or more than [`MAX_DATA`].
pub fn parse_data(value: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for part in value
        .split([',', ' '])
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let item = requested(part)
            .map(|found| shown(&found))
            .or_else(|| home_path(part))
            .ok_or_else(|| {
                format!(
                    "{}, and no file in the home folder of the main machine (`~/path`)",
                    not_requested(part)
                )
            })?;
        if !out.contains(&item) {
            out.push(item);
        }
    }
    if out.is_empty() {
        return Err("name the missing files with --data PATH".into());
    }
    if out.len() > MAX_DATA {
        return Err(format!("at most {MAX_DATA} paths"));
    }
    Ok(out)
}

/// Most paths a repository's list of files for every worktree holds (#1583).
pub const MAX_REPO_FILES: usize = 32;

/// A repository's files for every worktree (#1583), as stored: each a path relative to the
/// repository (a bare name like `fixtures` too, no glob), trimmed, without `./` and a trailing
/// `/`, each once.
///
/// # Errors
/// A path that is none, or more than [`MAX_REPO_FILES`].
pub fn normalize_repo_files(paths: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in paths.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let path = plain_path(raw).ok_or_else(|| {
            let shown: String = raw.chars().take(MAX_PATH).collect();
            format!("`{shown}` is no path inside the repository")
        })?;
        if !out.contains(&path) {
            out.push(path);
        }
    }
    if out.len() > MAX_REPO_FILES {
        return Err(format!("at most {MAX_REPO_FILES} paths"));
    }
    Ok(out)
}

/// The stored files for every worktree (#1583) that are not in the working copy `copy`, in
/// order: the settings say so, since a worker only gets what lies there. A listed symlink counts
/// as present when it leads somewhere (the lookup follows it to a plain file, #2542).
#[must_use]
pub fn missing_repo_files(copy: &std::path::Path, paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter(|path| copy.join(path).metadata().is_err())
        .cloned()
        .collect()
}
