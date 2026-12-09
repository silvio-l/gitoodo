//! Picking a worker's agent session up again (#965). A worker that outlived its dispatcher is
//! normally re-attached; when its host is gone (a reboot, a killed process tree, a platform that
//! could not detach it), the issue continues in the kept worktree with the agent's own resume:
//!
//! * Claude Code gets a known session id at every start (`--session-id <uuid>`) and continues
//!   with `--resume <id>`.
//! * Codex names its session itself; it is found as the newest session log whose working
//!   directory is the worktree and that began after the worker started, and continues with
//!   `codex resume <id>`.
//! * Antigravity names its conversation itself and notes the last one per folder
//!   (`cache/last_conversations.json`); it continues with `--conversation <id>` when that
//!   conversation was written since the worker started.
//! * Gemini CLI runs headless without a session to continue: it starts afresh in the same
//!   worktree, where the previous work is still on disk.

use super::AgentKind;
use super::cleanup::is_session_id;
use std::path::{Path, PathBuf};

/// The prompt a resumed agent gets instead of the original brief.
pub const RESUME_PROMPT: &str = "Gitoodo was updated or restarted while you worked on this \
issue, and your session was resumed in the same worktree. Check the worktree's state (git status, \
the last commits, files you were editing), then continue the task from where you left off. Do \
not start over.";

/// The flag that presets Claude Code's session id.
const CLAUDE_SESSION_FLAG: &str = "--session-id";
const CLAUDE_RESUME_FLAG: &str = "--resume";

fn stem_is(program: &str, name: &str) -> bool {
    Path::new(program)
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case(name))
}

/// Whether `program` is Claude Code by its file name (a custom worker program is not).
#[must_use]
pub fn is_claude(program: &str) -> bool {
    stem_is(program, "claude")
}

/// Whether `program` is Antigravity by its file name.
#[must_use]
pub fn is_antigravity(program: &str) -> bool {
    stem_is(program, "agy")
}

/// Antigravity's flags that pick a conversation to continue.
const ANTIGRAVITY_RESUME_FLAGS: [&str; 4] = ["--conversation", "--resume", "-r", "--continue"];

/// Whether `program` is Codex by its file name.
#[must_use]
pub fn is_codex(program: &str) -> bool {
    stem_is(program, "codex")
}

/// A new random session id in the UUID form Claude Code requires (version 4).
#[must_use]
pub fn new_session_id() -> Option<String> {
    let mut b = [0_u8; 16];
    getrandom::fill(&mut b).ok()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

/// The arguments of one start of `program` with the known session `id`: Claude Code gets
/// `--session-id <id>` in front, unless it already resumes a session or has an id. `None` for
/// every other program (its session, if any, is found afterwards).
#[must_use]
pub fn with_session(program: &str, args: &[String], id: &str) -> Option<Vec<String>> {
    if !is_claude(program)
        || args
            .iter()
            .any(|a| a == CLAUDE_SESSION_FLAG || a == CLAUDE_RESUME_FLAG)
    {
        return None;
    }
    let mut out = vec![CLAUDE_SESSION_FLAG.to_owned(), id.to_owned()];
    out.extend(args.iter().cloned());
    Some(out)
}

/// `args` of a start of Claude Code with a fresh preset session id in place of one that is used
/// already: Claude Code refuses `--session-id <id>` once a transcript of `id` exists ("Session
/// ID … is already in use"), so a start again with the same arguments (a restart that could not
/// resume) exits at once. `None` when the start has no preset id, the id is unused in
/// `worktree`, or it is not Claude Code (`agent` or its file name).
#[must_use]
pub fn fresh_session(
    home: &Path,
    agent: AgentKind,
    program: &str,
    args: &[String],
    worktree: &Path,
) -> Option<Vec<String>> {
    if !(is_claude(program) || agent == AgentKind::ClaudeCode && !is_codex(program)) {
        return None;
    }
    let at = args.iter().position(|a| a == CLAUDE_SESSION_FLAG)? + 1;
    claude_transcript(home, worktree, args.get(at)?)?;
    let mut out = args.to_vec();
    out[at] = new_session_id()?;
    Some(out)
}

/// The session id a start of Claude Code was given, if any (`--session-id` or `--resume`).
#[must_use]
pub fn session_in(args: &[String]) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == CLAUDE_SESSION_FLAG || w[0] == CLAUDE_RESUME_FLAG)
        .map(|w| w[1].clone())
}

/// The arguments that resume the session `id` of a worker started with `args`, with
/// [`RESUME_PROMPT`] (or the order the brief ends with) in place of the brief (the last argument). `None` when the agent has no
/// resume Gitoodo can drive.
#[must_use]
pub fn resume_args(
    agent: AgentKind,
    program: &str,
    args: &[String],
    id: &str,
) -> Option<Vec<String>> {
    if !is_session_id(id) || args.is_empty() {
        return None;
    }
    let options = &args[..args.len() - 1];
    // A worker sent back for promise checks (#3002) keeps that order in its resumed session.
    let prompt = args
        .last()
        .and_then(|last| crate::promises::order_of(last))
        .unwrap_or(RESUME_PROMPT)
        .to_owned();
    if is_claude(program) || (agent == AgentKind::ClaudeCode && !is_codex(program)) {
        let mut out = vec![CLAUDE_RESUME_FLAG.to_owned(), id.to_owned()];
        let mut rest = options.iter();
        while let Some(a) = rest.next() {
            if a == CLAUDE_SESSION_FLAG || a == CLAUDE_RESUME_FLAG {
                rest.next();
                continue;
            }
            out.push(a.clone());
        }
        out.push(prompt);
        return Some(out);
    }
    if agent == AgentKind::Antigravity && is_antigravity(program) {
        // `agy [options] -i <brief>` becomes `agy [options] --conversation <id> -i <prompt>`.
        let mut out = Vec::new();
        let mut rest = options.iter();
        while let Some(a) = rest.next() {
            if ANTIGRAVITY_RESUME_FLAGS.contains(&a.as_str()) || a == "-i" {
                if a != "-i" {
                    rest.next();
                }
                continue;
            }
            if ANTIGRAVITY_RESUME_FLAGS
                .iter()
                .any(|f| a.strip_prefix(f).is_some_and(|v| v.starts_with('=')))
            {
                continue;
            }
            out.push(a.clone());
        }
        out.extend([
            "--conversation".to_owned(),
            id.to_owned(),
            "-i".to_owned(),
            prompt,
        ]);
        return Some(out);
    }
    if agent == AgentKind::Codex && is_codex(program) {
        // `codex [options] -- <prompt>` becomes `codex resume [options] -- <id> <prompt>`.
        let end = args.iter().position(|a| a == "--").unwrap_or(options.len());
        let options: Vec<&String> = args[..end]
            .iter()
            .enumerate()
            .filter(|(i, a)| !(*i == 0 && a.as_str() == "resume"))
            .map(|(_, a)| a)
            .collect();
        let mut out = vec!["resume".to_owned()];
        out.extend(options.into_iter().cloned());
        out.extend(["--".to_owned(), id.to_owned(), prompt]);
        return Some(out);
    }
    None
}

/// Claude Code's transcript of session `id` for a worker in `worktree`, when it exists: the
/// session can be resumed only then.
#[must_use]
pub fn claude_transcript(home: &Path, worktree: &Path, id: &str) -> Option<PathBuf> {
    if !is_session_id(id) {
        return None;
    }
    let names: Vec<String> = [Some(worktree.to_path_buf()), worktree.canonicalize().ok()]
        .into_iter()
        .flatten()
        .filter_map(|p| super::cleanup::claude::project_name(&p.display().to_string()))
        .collect();
    names
        .into_iter()
        .map(|name| home.join("projects").join(name).join(format!("{id}.jsonl")))
        .find(|p| p.is_file())
}

/// Claude Code's newest session in `worktree` written since `since` (unix seconds): the
/// session of a worker that was started without a preset id (an earlier build did so on the
/// worker machines). A worktree is one worker's, so its newest session is that worker's.
#[must_use]
pub fn claude_latest(home: &Path, worktree: &Path, since: i64) -> Option<String> {
    let since = std::time::UNIX_EPOCH
        + std::time::Duration::from_secs(u64::try_from(since.saturating_sub(5)).unwrap_or(0));
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for p in [Some(worktree.to_path_buf()), worktree.canonicalize().ok()]
        .into_iter()
        .flatten()
    {
        let Some(name) = super::cleanup::claude::project_name(&p.display().to_string()) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(home.join("projects").join(name)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".jsonl"))
                .filter(|id| is_session_id(id))
                .map(str::to_owned)
            else {
                continue;
            };
            let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
                continue;
            };
            if modified >= since && best.as_ref().is_none_or(|(t, _)| modified > *t) {
                best = Some((modified, id));
            }
        }
    }
    best.map(|(_, id)| id)
}

/// The arguments that resume the worker started with `program args` in `worktree` (a restart
/// after an update of its machine or a switch of the account), or `None` when its session is
/// not found there (the caller starts afresh in the same worktree). Claude Code's preset
/// session counts when its transcript exists, else its newest session in the worktree since
/// `since`; Codex's newest session log there since `since`.
#[must_use]
pub fn resume_in(
    homes: &super::cleanup::Homes,
    agent: AgentKind,
    program: &str,
    args: &[String],
    worktree: &Path,
    since: i64,
) -> Option<Vec<String>> {
    let id = if agent == AgentKind::Codex {
        codex_session(homes.codex.as_deref()?, worktree, since)?
    } else if agent == AgentKind::Antigravity {
        antigravity_session(homes.antigravity.as_deref()?, worktree, since)?
    } else if agent == AgentKind::ClaudeCode {
        let home = homes.claude.as_deref()?;
        session_in(args)
            .filter(|id| claude_transcript(home, worktree, id).is_some())
            .or_else(|| claude_latest(home, worktree, since))?
    } else {
        return None;
    };
    resume_args(agent, program, args, &id)
}

/// The newest session of `agent` in `folder` written since `since` (unix seconds): Claude
/// Code's and Codex's, else `None`. An own session the person reconnects after an update resumes
/// it (`agent_session::launch::resumed_command`).
#[must_use]
pub fn latest_in(
    homes: &super::cleanup::Homes,
    agent: AgentKind,
    folder: &Path,
    since: i64,
) -> Option<String> {
    match agent {
        AgentKind::ClaudeCode => claude_latest(homes.claude.as_deref()?, folder, since),
        AgentKind::Codex => codex_session(homes.codex.as_deref()?, folder, since),
        AgentKind::Antigravity => antigravity_session(homes.antigravity.as_deref()?, folder, since),
        AgentKind::Gemini | AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => None,
    }
}

/// Antigravity's note of the last conversation per folder, below its folder.
pub const ANTIGRAVITY_LAST: &str = "cache/last_conversations.json";

/// Antigravity's conversation of a worker in `worktree` that started at `since` (unix seconds):
/// the last one it noted for the folder, when its store exists and was written since then.
#[must_use]
pub fn antigravity_session(home: &Path, worktree: &Path, since: i64) -> Option<String> {
    let text = std::fs::read_to_string(home.join(ANTIGRAVITY_LAST)).ok()?;
    let last: std::collections::HashMap<String, String> = serde_json::from_str(&text).ok()?;
    let trees: Vec<PathBuf> = [Some(worktree.to_path_buf()), worktree.canonicalize().ok()]
        .into_iter()
        .flatten()
        .collect();
    let same = |key: &str| {
        let key = key.strip_prefix(r"\\?\").unwrap_or(key);
        trees.iter().any(|t| {
            let t = t.to_string_lossy();
            let t = t.strip_prefix(r"\\?\").unwrap_or(&t);
            Path::new(key) == Path::new(t) || (cfg!(windows) && key.eq_ignore_ascii_case(t))
        })
    };
    let id = last
        .into_iter()
        .find(|(key, id)| same(key) && is_session_id(id))
        .map(|(_, id)| id)?;
    let since = std::time::UNIX_EPOCH
        + std::time::Duration::from_secs(u64::try_from(since.saturating_sub(5)).unwrap_or(0));
    let modified = std::fs::metadata(home.join("conversations").join(format!("{id}.db")))
        .and_then(|m| m.modified())
        .ok()?;
    (modified >= since).then_some(id)
}

#[derive(serde::Deserialize)]
struct CodexFirst {
    #[serde(rename = "type")]
    kind: String,
    payload: CodexMeta,
}

#[derive(serde::Deserialize)]
struct CodexMeta {
    id: String,
    cwd: String,
}

/// Codex's session of a worker in `worktree` that started at `since` (unix seconds): the newest
/// session log whose working directory is the worktree and that was written since then.
#[must_use]
pub fn codex_session(home: &Path, worktree: &Path, since: i64) -> Option<String> {
    codex_newest(home, worktree, since).map(|(_, id)| id)
}

/// The session log ([`codex_session`]'s) of a Codex worker in `worktree` that started at `since`
/// (unix seconds), for how its turns ended (`codex_turns`).
#[must_use]
pub fn codex_rollout(home: &Path, worktree: &Path, since: i64) -> Option<PathBuf> {
    codex_newest(home, worktree, since).map(|(path, _)| path)
}

/// The newest Codex session log in `worktree` written since `since`, with its session id.
fn codex_newest(home: &Path, worktree: &Path, since: i64) -> Option<(PathBuf, String)> {
    let trees: Vec<PathBuf> = [Some(worktree.to_path_buf()), worktree.canonicalize().ok()]
        .into_iter()
        .flatten()
        .collect();
    let since = std::time::UNIX_EPOCH
        + std::time::Duration::from_secs(u64::try_from(since.saturating_sub(5)).unwrap_or(0));
    let mut best: Option<(std::time::SystemTime, PathBuf, String)> = None;
    let mut stack = vec![(home.join("sessions"), 0_u8)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() && depth < 3 {
                stack.push((entry.path(), depth + 1));
                continue;
            }
            if !(kind.is_file() && super::codex_log::is_log_name(&name)) {
                continue;
            }
            let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
                continue;
            };
            if modified < since || best.as_ref().is_some_and(|(t, _, _)| *t >= modified) {
                continue;
            }
            let Some(first) = super::codex_log::first_line(&entry.path(), 4 * 1024 * 1024) else {
                continue;
            };
            let Ok(first) = serde_json::from_str::<CodexFirst>(&first) else {
                continue;
            };
            if first.kind == "session_meta"
                && is_session_id(&first.payload.id)
                && trees.iter().any(|t| Path::new(&first.payload.cwd) == t)
            {
                best = Some((modified, entry.path(), first.payload.id));
            }
        }
    }
    best.map(|(_, path, id)| (path, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    const ID: &str = "0f8e4a1c-2b3d-4e5f-8a9b-0c1d2e3f4a5b";

    /// #3002: the order a worker was sent back with survives the resume; the same text quoted
    /// inside a brief does not count.
    #[test]
    fn a_resumed_session_gets_the_order_its_prompt_ends_with() {
        let order = crate::promises::order_section(3, "bbbbbbb2", &[]);
        let brief = crate::promises::with_order("The brief.", &order);
        for (agent, program) in [
            (AgentKind::ClaudeCode, "claude"),
            (AgentKind::Codex, "codex"),
            (AgentKind::Antigravity, "agy"),
        ] {
            let args = vec!["--".to_owned(), brief.clone()];
            let out = resume_args(agent, program, &args, ID).unwrap();
            assert_eq!(out.last(), Some(&order), "{program}");
            let args = vec!["--".to_owned(), format!("{order}\nmore of the brief")];
            let out = resume_args(agent, program, &args, ID).unwrap();
            assert_eq!(out.last().unwrap(), RESUME_PROMPT, "{program}");
        }
        assert_eq!(crate::promises::with_order(&brief, &order), brief);
    }

    #[test]
    fn session_ids_are_v4_uuids() {
        let id = new_session_id().unwrap();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert!(is_session_id(&id));
        assert_ne!(id, new_session_id().unwrap());
    }

    #[test]
    fn only_claude_code_gets_a_preset_session_id() {
        let args = s(&["--settings", "{}", "brief"]);
        assert_eq!(
            with_session("/opt/claude", &args, ID).unwrap(),
            s(&["--session-id", ID, "--settings", "{}", "brief"])
        );
        assert_eq!(
            session_in(&with_session("claude", &args, ID).unwrap()),
            Some(ID.into())
        );
        assert!(with_session("/opt/codex", &args, ID).is_none());
        assert!(with_session("/opt/my-agent", &args, ID).is_none());
        // A resumed start keeps its session.
        assert!(with_session("claude", &s(&["--resume", ID, "p"]), ID).is_none());
    }

    #[test]
    fn claude_code_resumes_its_session_with_the_resume_prompt() {
        let args = s(&[
            "--session-id",
            "old",
            "--settings",
            "{}",
            "--model",
            "m",
            "brief",
        ]);
        let out = resume_args(AgentKind::ClaudeCode, "/x/claude", &args, ID).unwrap();
        assert_eq!(
            out,
            s(&[
                "--resume",
                ID,
                "--settings",
                "{}",
                "--model",
                "m",
                RESUME_PROMPT
            ])
        );
        // Resuming a resumed start replaces the id.
        let again = resume_args(AgentKind::ClaudeCode, "claude", &out, ID).unwrap();
        assert_eq!(again, out);
        assert!(resume_args(AgentKind::ClaudeCode, "claude", &args, "not an id!").is_none());
    }

    #[test]
    fn codex_resumes_with_its_subcommand_and_all_options() {
        let args = s(&["--no-daemon", "-c", "a=1", "--model", "m", "--", "brief"]);
        let out = resume_args(AgentKind::Codex, "/x/codex", &args, ID).unwrap();
        assert_eq!(
            out,
            s(&[
                "resume",
                "--no-daemon",
                "-c",
                "a=1",
                "--model",
                "m",
                "--",
                ID,
                RESUME_PROMPT
            ])
        );
        let again = resume_args(AgentKind::Codex, "codex", &out, ID).unwrap();
        assert_eq!(again, out);
        // Gemini and custom programs have no resume Gitoodo drives.
        assert!(resume_args(AgentKind::Gemini, "gemini", &s(&["-p", "x"]), ID).is_none());
        assert!(resume_args(AgentKind::Codex, "/x/my-agent", &args, ID).is_none());
    }

    #[test]
    fn a_claude_session_counts_only_with_its_transcript() {
        let home = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        assert!(claude_transcript(home.path(), tree.path(), ID).is_none());
        let real = tree.path().canonicalize().unwrap();
        let name =
            super::super::cleanup::claude::project_name(&real.display().to_string()).unwrap();
        let dir = home.path().join("projects").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{ID}.jsonl")), "{}\n").unwrap();
        assert!(claude_transcript(home.path(), tree.path(), ID).is_some());
    }

    /// A start again with a preset id whose transcript exists would fail at once ("Session ID …
    /// is already in use"): it gets a fresh id; an unused id, a resume and other agents stay.
    #[test]
    fn a_used_preset_session_gets_a_fresh_id() {
        let home = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        let args = with_session("claude", &s(&["--settings", "{}", "brief"]), ID).unwrap();
        let fresh = |agent, program: &str, args: &[String]| {
            fresh_session(home.path(), agent, program, args, tree.path())
        };
        assert!(
            fresh(AgentKind::ClaudeCode, "claude", &args).is_none(),
            "unused"
        );
        let real = tree.path().canonicalize().unwrap();
        let name =
            super::super::cleanup::claude::project_name(&real.display().to_string()).unwrap();
        let dir = home.path().join("projects").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{ID}.jsonl")), "{}\n").unwrap();
        let out = fresh(AgentKind::ClaudeCode, "/opt/bin/claude", &args).unwrap();
        assert_eq!(out[0], CLAUDE_SESSION_FLAG);
        assert!(is_session_id(&out[1]));
        assert_ne!(out[1], ID);
        assert_eq!(out[2..], args[2..]);
        let resumed = resume_args(AgentKind::ClaudeCode, "claude", &args, ID).unwrap();
        assert!(
            fresh(AgentKind::ClaudeCode, "claude", &resumed).is_none(),
            "a resume"
        );
        assert!(
            fresh(AgentKind::Codex, "codex", &args).is_none(),
            "not Claude Code"
        );
    }

    #[test]
    fn the_codex_session_is_the_newest_log_of_the_worktree() {
        let home = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let day = home.path().join("sessions/2026/11/19");
        std::fs::create_dir_all(&day).unwrap();
        let write = |name: &str, id: &str, cwd: &Path| {
            let line = serde_json::json!({
                "type": "session_meta",
                "payload": {"id": id, "cwd": cwd.display().to_string()},
            });
            std::fs::write(day.join(name), format!("{line}\n")).unwrap();
        };
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        assert!(codex_session(home.path(), tree.path(), now).is_none());
        write("rollout-1-a.jsonl", "aaaaaaaa-1111", other.path());
        write("rollout-2-b.jsonl", ID, tree.path());
        assert_eq!(
            codex_session(home.path(), tree.path(), now).as_deref(),
            Some(ID)
        );
        // Logs older than the worker's start belong to an earlier run.
        assert!(codex_session(home.path(), tree.path(), now + 3600).is_none());
    }

    /// A worker machine restarts a worker started without a preset session (an earlier build):
    /// its newest session in the worktree is resumed; a preset id counts by its transcript; no
    /// session there leaves a fresh start to the caller.
    #[test]
    fn a_restarted_worker_resumes_its_own_session_in_the_worktree() {
        let home = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        let homes = super::super::cleanup::Homes {
            claude: Some(home.path().to_path_buf()),
            codex: Some(home.path().to_path_buf()),
            gemini: None,
            antigravity: None,
        };
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let args = s(&["--settings", "{}", "brief"]);
        let run = |args: &[String]| {
            resume_in(
                &homes,
                AgentKind::ClaudeCode,
                "claude",
                args,
                tree.path(),
                now,
            )
        };
        assert!(run(&args).is_none(), "no session: start afresh");
        let real = tree.path().canonicalize().unwrap();
        let name =
            super::super::cleanup::claude::project_name(&real.display().to_string()).unwrap();
        let dir = home.path().join("projects").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{ID}.jsonl")), "{}\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        assert_eq!(
            run(&args).unwrap(),
            s(&["--resume", ID, "--settings", "{}", RESUME_PROMPT])
        );
        assert_eq!(claude_latest(home.path(), tree.path(), now + 3600), None);
        // A preset session whose transcript is missing falls back to the newest one.
        let preset = with_session("claude", &args, "11111111-2222-4333-8444-555555555555").unwrap();
        assert_eq!(run(&preset).unwrap()[1], ID);
        // Gemini CLI has no session to resume.
        assert!(resume_in(&homes, AgentKind::Gemini, "gemini", &args, tree.path(), now).is_none());
    }

    /// #2251: an Antigravity worker continues its own conversation with `--conversation`.
    #[test]
    fn an_antigravity_worker_resumes_its_conversation_in_the_worktree() {
        let home = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        let homes = super::super::cleanup::Homes {
            claude: None,
            codex: None,
            gemini: None,
            antigravity: Some(home.path().to_path_buf()),
        };
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let args = s(&[
            "--dangerously-skip-permissions",
            "--mode",
            "accept-edits",
            "--model",
            "gemini-3-pro",
            "-i",
            "brief",
        ]);
        let run = |since: i64| {
            resume_in(
                &homes,
                AgentKind::Antigravity,
                "/x/agy",
                &args,
                tree.path(),
                since,
            )
        };
        assert!(run(now).is_none(), "no conversation: start afresh");
        std::fs::create_dir_all(home.path().join("cache")).unwrap();
        let real = tree.path().canonicalize().unwrap();
        std::fs::write(
            home.path().join(ANTIGRAVITY_LAST),
            serde_json::json!({ real.display().to_string(): ID, "/elsewhere": "11111111-2222-4333-8444-555555555555" })
                .to_string(),
        )
        .unwrap();
        assert!(run(now).is_none(), "its store is missing");
        std::fs::create_dir_all(home.path().join("conversations")).unwrap();
        std::fs::write(
            home.path().join("conversations").join(format!("{ID}.db")),
            "",
        )
        .unwrap();
        assert_eq!(
            run(now).unwrap(),
            s(&[
                "--dangerously-skip-permissions",
                "--mode",
                "accept-edits",
                "--model",
                "gemini-3-pro",
                "--conversation",
                ID,
                "-i",
                RESUME_PROMPT
            ])
        );
        assert!(
            run(now + 3600).is_none(),
            "an older conversation is not this worker's"
        );
        assert_eq!(
            latest_in(&homes, AgentKind::Antigravity, tree.path(), now).as_deref(),
            Some(ID)
        );
        // A resumed worker resumes again without piling up flags.
        let again = resume_args(AgentKind::Antigravity, "agy", &run(now).unwrap(), ID).unwrap();
        assert_eq!(again, run(now).unwrap());
    }
}
