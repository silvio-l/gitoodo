//! A worker's command line on Windows (#1561). An agent installed by npm is a `.cmd` shim there,
//! which Windows runs through `cmd.exe`: its command line ends at 8191 characters, and a longer one
//! fails at once with "The command line is too long" before the agent ever starts. A process
//! started directly ends at 32767. A long prompt (the resolver's, with the end of the last screen,
//! the brief and its comments) goes over the first bound easily, so a starting host moves it into a
//! file only the user can read and hands the agent a short pointer to it instead.

use std::path::{Path, PathBuf};

/// The command line `cmd.exe` takes, with room for its own `/d /s /c "…"` wrapping.
pub const CMD_SHIM_BOUND: usize = 8000;
/// The command line `CreateProcessW` takes (32767), with the same room.
pub const PROCESS_BOUND: usize = 32_000;
/// How long a stored prompt is kept: long enough for any run that reads it.
const KEEP_SECS: u64 = 7 * 24 * 3600;

/// The bound of the command line for a program with extension `ext` (without the dot).
#[must_use]
pub fn bound_for(ext: Option<&str>) -> usize {
    match ext.map(str::to_ascii_lowercase).as_deref() {
        Some("cmd" | "bat") => CMD_SHIM_BOUND,
        _ => PROCESS_BOUND,
    }
}

/// The length of the command line Windows builds for `program` with `args` (each quoted, quotes
/// and the backslashes before them escaped), counted generously.
#[must_use]
pub fn windows_length(program: &str, args: &[String]) -> usize {
    std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .map(|part| part.chars().count() + 3 + part.matches(['"', '\\']).count())
        .sum()
}

/// The argument of `args` that is the prompt: the longest positional one (not an option, or the
/// one right after `--`) that holds whitespace. `None` without one.
#[must_use]
pub fn prompt_index(args: &[String]) -> Option<usize> {
    args.iter()
        .enumerate()
        .filter(|(i, arg)| {
            let positional = !arg.starts_with('-') || (*i > 0 && args[i - 1] == "--");
            positional && arg.contains(char::is_whitespace)
        })
        .max_by_key(|(_, arg)| arg.len())
        .map(|(i, _)| i)
}

/// Which argument a start on Windows moves into a file: `None` on another system, when the
/// command line fits the bound of the program's extension `ext`, or without a prompt among
/// `args`.
#[must_use]
pub fn to_move(windows: bool, program: &str, ext: Option<&str>, args: &[String]) -> Option<usize> {
    if !windows || windows_length(program, args) <= bound_for(ext) {
        return None;
    }
    prompt_index(args)
}

/// The short message the agent gets instead of its prompt stored at `file`.
#[must_use]
pub fn pointer(file: &Path) -> String {
    format!(
        "Your full task is in the file {}. Read all of it first and follow it exactly as if it \
         were written here.",
        file.display()
    )
}

/// The extension of the file Windows starts for `program` (lower case, without the dot): its own,
/// else the first of `pathext` (`PATHEXT`, `.COM;.EXE;.BAT;.CMD` when unset) under which a bare
/// name lies in one of `dirs`. `None` when nothing is found.
#[must_use]
pub fn start_extension(program: &str, dirs: &[PathBuf], pathext: Option<&str>) -> Option<String> {
    let path = Path::new(program);
    if let Some(ext) = path.extension() {
        return Some(ext.to_string_lossy().to_ascii_lowercase());
    }
    let exts: Vec<String> = pathext
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD")
        .split(';')
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    let bare = path.components().count() == 1;
    let places: Vec<PathBuf> = if bare {
        dirs.iter().map(|d| d.join(program)).collect()
    } else {
        vec![path.to_path_buf()]
    };
    places.iter().find_map(|place| {
        exts.iter()
            .find(|ext| place.with_extension(ext.as_str()).is_file())
            .cloned()
    })
}

/// Stores `text` as a new prompt file in `dir`, readable only by the user, and removes the ones
/// older than a week. Returns the file.
///
/// # Errors
/// The folder or the file cannot be written.
pub fn store(dir: &Path, text: &str) -> std::io::Result<PathBuf> {
    store_as(dir, "prompt", "md", text)
}

/// [`store`] for a file named `<prefix>-<stamp>-<pid>.<ext>` (a settings file, a batch file).
///
/// # Errors
/// The folder or the file cannot be written.
pub fn store_as(dir: &Path, prefix: &str, ext: &str, text: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    prune(dir);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let file = dir.join(format!("{prefix}-{stamp}-{}.{ext}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&file)?;
    std::io::Write::write_all(&mut out, text.as_bytes())?;
    Ok(file)
}

fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() > KEEP_SECS);
        let ours = {
            let name = entry.file_name().to_string_lossy().into_owned();
            ["prompt-", "settings-", "shim-"]
                .iter()
                .any(|p| name.starts_with(p))
        };
        if old && ours {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `args` with a prompt that makes the command line too long for Windows moved into a file in
/// `dir` ([`to_move`], [`store`]); unchanged otherwise, also when the file cannot be written (the
/// start then fails as before, with the agent's own reason).
#[must_use]
pub fn fit(
    windows: bool,
    program: &str,
    ext: Option<&str>,
    mut args: Vec<String>,
    dir: &Path,
) -> Vec<String> {
    let Some(index) = to_move(windows, program, ext, &args) else {
        return args;
    };
    match store(dir, &args[index]) {
        Ok(file) => args[index] = pointer(&file),
        Err(e) => {
            tracing::warn!(event = "worker.prompt_file_failed", error = %e, "cannot store the long prompt in a file; the worker starts with it on its command line");
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(prompt: &str) -> Vec<String> {
        vec![
            "-c".into(),
            "model=x".into(),
            "--".into(),
            prompt.to_owned(),
        ]
    }

    #[test]
    fn a_long_prompt_for_a_cmd_shim_moves_into_a_file() {
        let prompt = format!("Fix the issue.\n{}", "word ".repeat(2000));
        let list = args(&prompt);
        assert_eq!(
            to_move(true, r"C:\npm\codex.cmd", Some("cmd"), &list),
            Some(3)
        );
        // The same line fits a program started directly.
        assert_eq!(to_move(true, r"C:\bin\codex.exe", Some("exe"), &list), None);
        // Never on another system.
        assert_eq!(to_move(false, "/usr/bin/codex", None, &list), None);
    }

    #[test]
    fn a_short_prompt_stays_on_the_command_line() {
        let list = args("Fix the issue in one sentence.");
        assert_eq!(to_move(true, r"C:\npm\codex.cmd", Some("cmd"), &list), None);
    }

    #[test]
    fn the_prompt_is_the_longest_positional_argument_with_spaces() {
        let list: Vec<String> = vec![
            "--settings".into(),
            "{\"a\":1}".into(),
            "--model".into(),
            "opus".into(),
            "the task with spaces".into(),
        ];
        assert_eq!(prompt_index(&list), Some(4));
        // After `--` even a text that looks like an option.
        let list: Vec<String> = vec!["--".into(), "- a list item first".into()];
        assert_eq!(prompt_index(&list), Some(1));
        let list: Vec<String> = vec!["--yolo".into(), "--model".into(), "x".into()];
        assert_eq!(prompt_index(&list), None);
    }

    #[test]
    fn a_process_line_over_its_bound_also_moves() {
        let list = args(&"a b ".repeat(9000));
        assert_eq!(
            to_move(true, r"C:\bin\agent.exe", Some("exe"), &list),
            Some(3)
        );
    }

    #[test]
    fn the_file_holds_the_whole_prompt_and_the_agent_gets_a_pointer() {
        let dir = tempfile::tempdir().unwrap();
        let prompt = format!(
            "Fix it: \"quoted\" and 100% ^done & more\n{}",
            "x y ".repeat(3000)
        );
        let fitted = fit(true, "codex.cmd", Some("cmd"), args(&prompt), dir.path());
        assert_eq!(&fitted[..3], &args("")[..3]);
        assert!(fitted[3].starts_with("Your full task is in the file "));
        assert!(windows_length("codex.cmd", &fitted) < CMD_SHIM_BOUND);
        let file = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(fitted[3].contains(&file.display().to_string()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), prompt);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Unchanged on another system.
        let same = fit(false, "codex", None, args(&prompt), dir.path());
        assert_eq!(same[3], prompt);
    }

    #[test]
    fn a_bare_name_starts_as_the_first_extension_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("codex.cmd"), "").unwrap();
        std::fs::write(dir.path().join("codex"), "").unwrap();
        let dirs = vec![PathBuf::from("/nowhere"), dir.path().to_path_buf()];
        assert_eq!(
            start_extension("codex", &dirs, Some(".COM;.EXE;.BAT;.CMD")).as_deref(),
            Some("cmd")
        );
        std::fs::write(dir.path().join("codex.exe"), "").unwrap();
        assert_eq!(
            start_extension("codex", &dirs, None).as_deref(),
            Some("exe")
        );
        assert_eq!(
            start_extension(r"C:\npm\claude.CMD", &dirs, None).as_deref(),
            Some("cmd")
        );
        assert_eq!(start_extension("missing", &dirs, None), None);
        // A path without an extension is looked up where it is.
        let full = dir.path().join("codex").display().to_string();
        assert_eq!(start_extension(&full, &[], None).as_deref(), Some("exe"));
    }
}
