//! Agents behind a `.cmd` shim on Windows (#3011). `cmd.exe` runs such a shim and reads its
//! command line itself: a `|`, `&`, `<` or `>` outside of its own quotes (it does not know the
//! `\"` quoting) is a pipe or a redirection, so a Claude Code started with `--settings
//! {"matcher":"a|b"}` through `claude.cmd` died with exit 255 before it began.
//!
//! So the shim is never run when it can be avoided: [`resolve`] reads it and returns the real
//! program (and the arguments the shim adds), which a start runs directly and which takes every
//! argument unchanged. Two shim forms are read: Gitoodo's own launcher (`worker_setup`: an added
//! `PATH` folder, `call "<target>"<extra> %*`) and the ones npm writes (`"%dp0%\…\x.exe" %*` or
//! node with a `.js` file). Anything else stays a shim; [`batch_file`] then writes a batch file
//! that calls it with every argument quoted for `cmd` (never through a command line `cmd`
//! would read with its own rules), and an argument no quoting can carry through the shim's
//! `call` levels is refused ([`unsafe_arg`]) so the caller moves it into a file or stops.

use std::path::{Path, PathBuf};

/// The program a shim stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The real program: an `.exe`, or `node`'s.
    pub program: PathBuf,
    /// The arguments the shim puts before the caller's (the script of node, Codex's `-c`).
    pub args: Vec<String>,
    /// Folders the shim puts in front of `PATH`.
    pub path_prepend: Vec<PathBuf>,
}

/// Where a shim is read: files, the folders a bare name is looked up in, the user's home.
pub struct Reader<'a> {
    pub read: &'a dyn Fn(&Path) -> Option<String>,
    pub is_file: &'a dyn Fn(&Path) -> bool,
    pub dirs: &'a [PathBuf],
    pub home: Option<&'a Path>,
}

/// A path as written in a shim (backslashes) for this system.
fn native(text: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(text)
    } else {
        PathBuf::from(text.replace('\\', "/"))
    }
}

/// `text` with the variables a shim uses replaced; `None` for any other `%`.
fn expand(text: &str, dp0: &str, home: Option<&Path>) -> Option<String> {
    let dp0 = dp0.trim_end_matches(['\\', '/']);
    let mut out = text.replace("%~dp0", dp0).replace("%dp0%", dp0);
    if out.contains("%USERPROFILE%") {
        out = out.replace("%USERPROFILE%", home?.to_str()?);
    }
    (!out.contains('%')).then_some(out)
}

/// The words of a launch line: quoted words without their quotes, the rest split at spaces.
fn words(line: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c == ' ' || c == '\t' {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut word = String::new();
            loop {
                match chars.next()? {
                    '"' => break,
                    c => word.push(c),
                }
            }
            out.push(word);
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c == ' ' || c == '\t' || c == '"' {
                    break;
                }
                word.push(c);
                chars.next();
            }
            out.push(word);
        }
    }
    Some(out)
}

fn is_batch(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

/// The program the shim at `shim` stands for; `None` when it is no shim of a known form (then it
/// runs as a shim).
#[must_use]
pub fn resolve(shim: &Path, reader: &Reader<'_>) -> Option<Resolved> {
    resolve_at(shim, reader, 0)
}

fn resolve_at(shim: &Path, reader: &Reader<'_>, depth: u8) -> Option<Resolved> {
    if depth > 4 || !is_batch(shim) {
        return None;
    }
    let text = (reader.read)(shim)?;
    let dp0 = shim.parent()?.to_str()?.to_owned();
    let mut path_prepend = Vec::new();
    let mut prog_vars: Vec<String> = Vec::new();
    let mut launch: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('@').trim();
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("set ") {
            if rest.contains("node_path") {
                return None;
            }
            if let Some(value) = line[4..].trim().trim_matches('"').strip_prefix("PATH=") {
                let folder = value.strip_suffix(";%PATH%")?;
                path_prepend.push(native(&expand(folder, &dp0, reader.home)?));
            } else if let Some(value) = line[4..].trim().trim_matches('"').strip_prefix("_prog=") {
                prog_vars.push(value.to_owned());
            }
        } else if lower.starts_with("call \"") || lower.contains("%*") {
            if lower.starts_with("call :") {
                continue;
            }
            launch = Some(line.to_owned());
        }
    }
    let launch = launch?;
    let launch = launch.rsplit("& ").next()?.trim();
    let launch = launch.strip_prefix("call ").unwrap_or(launch);
    let launch = launch.strip_suffix("%*")?.trim_end();
    let mut parts = words(launch)?.into_iter();
    let first = parts.next()?;
    let rest: Vec<String> = parts.collect();
    if rest.iter().any(|w| w.contains('%') || w.contains('"')) && first != "%_prog%" {
        // Words the shim computes: not read.
        if rest.iter().any(|w| w.contains('%')) {
            return None;
        }
    }
    let mut args = Vec::new();
    let program = if first == "%_prog%" {
        prog_vars.iter().find_map(|value| {
            let own = native(&expand(value, &dp0, reader.home)?);
            if (reader.is_file)(&own) {
                Some(own)
            } else if value.contains(['/', '\\']) {
                None
            } else {
                lookup(value, reader)
            }
        })?
    } else {
        native(&expand(&first, &dp0, reader.home)?)
    };
    for word in rest {
        args.push(
            native(&expand(&word, &dp0, reader.home)?)
                .to_string_lossy()
                .into_owned(),
        );
    }
    if !(reader.is_file)(&program) {
        return None;
    }
    if is_batch(&program) {
        // Gitoodo's launcher: its target, then its own extra arguments after the target's.
        let inner = resolve_at(&program, reader, depth + 1)?;
        let mut all = inner.args;
        all.extend(args);
        let mut folders = path_prepend;
        folders.extend(inner.path_prepend);
        return Some(Resolved {
            program: inner.program,
            args: all,
            path_prepend: folders,
        });
    }
    Some(Resolved {
        program,
        args,
        path_prepend,
    })
}

/// A bare program name (`node`) in the folders of `reader`.
fn lookup(name: &str, reader: &Reader<'_>) -> Option<PathBuf> {
    if name.contains(['/', '\\']) && name != "node" {
        let file = Path::new(name).file_name()?.to_str()?;
        return lookup(file, reader);
    }
    reader.dirs.iter().find_map(|dir| {
        [format!("{name}.exe"), name.to_owned()]
            .iter()
            .map(|n| dir.join(n))
            .find(|p| (reader.is_file)(p))
    })
}

/// [`resolve`] on this computer's files, for `program` (a path, or a bare name looked up in
/// `dirs`). `None` on other systems, for anything but a batch file, and for a shim of an
/// unknown form.
#[must_use]
pub fn resolve_here(program: &str, dirs: &[PathBuf]) -> Option<Resolved> {
    if !cfg!(windows) {
        return None;
    }
    let path = Path::new(program);
    let file = if path.components().count() > 1 || path.is_absolute() {
        path.to_path_buf()
    } else {
        first_on_path(program, dirs, std::env::var("PATHEXT").ok().as_deref())?
    };
    let home = super::detect::home_dir();
    let reader = Reader {
        read: &|p| {
            std::fs::read(p)
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned())
        },
        is_file: &|p| p.is_file(),
        dirs,
        home: home.as_deref(),
    };
    resolve(&file, &reader)
}

/// The file Windows starts for the bare name `program`: the first folder of `dirs` that holds
/// it under one of the extensions of `pathext` (`PATHEXT`, `.COM;.EXE;.BAT;.CMD` when unset), in
/// that order. An `.exe` ahead of a shim is what starts, never a shim further down the `PATH`.
#[must_use]
pub fn first_on_path(program: &str, dirs: &[PathBuf], pathext: Option<&str>) -> Option<PathBuf> {
    let exts: Vec<String> = pathext
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD")
        .split(';')
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    dirs.iter().filter(|d| d.is_absolute()).find_map(|dir| {
        exts.iter()
            .map(|ext| dir.join(format!("{program}.{ext}")))
            .find(|p| p.is_file())
    })
}

/// What a start of a program runs: the real program of a shim with the arguments and `PATH`
/// folders the shim adds, else the program itself with none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Direct {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub path_prepend: Vec<PathBuf>,
}

impl Direct {
    /// Puts the shim's folders in front of the `PATH` `command` passes on (its own, else this
    /// process's), as the shim did; nothing without folders.
    pub fn set_path(&self, command: &mut std::process::Command) {
        if self.path_prepend.is_empty() {
            return;
        }
        let set = command
            .get_envs()
            .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
            .map(|(_, value)| value.map(std::ffi::OsStr::to_os_string));
        let base = match set {
            Some(value) => value,
            None => std::env::var_os("PATH"),
        };
        if let Some(path) = prepended(&self.path_prepend, base.as_deref()) {
            command.env("PATH", path);
        }
    }
}

/// `base` (a `PATH`) with `folders` in front; `None` when they cannot be joined.
#[must_use]
pub fn prepended(
    folders: &[PathBuf],
    base: Option<&std::ffi::OsStr>,
) -> Option<std::ffi::OsString> {
    let mut all = folders.to_vec();
    if let Some(base) = base {
        all.extend(std::env::split_paths(base));
    }
    std::env::join_paths(all).ok()
}

/// [`Direct`] for a start of `program`.
#[must_use]
pub fn direct(program: &Path) -> Direct {
    let dirs = super::detect::search_dirs();
    match program.to_str().and_then(|p| resolve_here(p, &dirs)) {
        Some(found) => Direct {
            program: found.program,
            args: found.args,
            path_prepend: found.path_prepend,
        },
        None => Direct {
            program: program.to_path_buf(),
            args: Vec::new(),
            path_prepend: Vec::new(),
        },
    }
}

/// Why `cmd` cannot carry `arg` through a shim (it would read it with its own rules, and a `call`
/// inside the shim reads the line again): `None` when [`quote`] carries it.
#[must_use]
pub fn unsafe_arg(arg: &str) -> Option<&'static str> {
    if arg.contains(['\r', '\n', '\0']) {
        Some("a line break")
    } else if arg.contains('%') {
        Some("a percent sign")
    } else if arg.contains('^') {
        Some("a caret")
    } else if arg.contains('!') {
        Some("an exclamation mark")
    } else {
        None
    }
}

/// `arg` in quotes as `cmd` and the C runtime read them: inside the quotes `| & < >` are text
/// and stay so through `%*` and `call`; a quote is doubled (the pair keeps `cmd` inside its
/// quotes and is one quote for the program), backslashes before a quote double.
///
/// # Errors
/// [`unsafe_arg`] names what no quoting carries.
pub fn quote(arg: &str) -> Result<String, String> {
    if let Some(what) = unsafe_arg(arg) {
        return Err(format!("an argument holds {what}"));
    }
    let mut out = String::from("\"");
    let mut slashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes * 2));
                out.push_str("\"\"");
                slashes = 0;
            }
            c => {
                out.push_str(&"\\".repeat(slashes));
                slashes = 0;
                out.push(c);
            }
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    Ok(out)
}

/// The text of a batch file that runs `shim` with `args` and ends with its exit code. The file is
/// UTF-8 and switches the console to that code page first (`cmd` reads each line of a batch
/// file in the code page of that moment), so a path or an argument with characters outside
/// ASCII (`C:\Users\Jürgen`) arrives unchanged. The console is the worker's own.
///
/// # Errors
/// An argument no quoting carries ([`quote`]).
pub fn batch_file(shim: &Path, args: &[String]) -> Result<String, String> {
    let shim = shim.display().to_string();
    if shim.contains(['%', '^', '!', '"', '&', '\r', '\n']) {
        return Err(format!("the path {shim} holds a character cmd would read"));
    }
    let mut line = format!("call \"{shim}\"");
    for arg in args {
        line.push(' ');
        line.push_str(&quote(arg)?);
    }
    Ok(format!(
        "@echo off\r\nchcp 65001 >nul\r\n{line}\r\nexit /b %ERRORLEVEL%\r\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const LAUNCHER: &str = "@echo off\r\nrem Managed by Gitoodo\r\nsetlocal\r\nset \"PATH=%USERPROFILE%\\.local\\share\\gitoodo\\assistants;%PATH%\"\r\ncall \"%USERPROFILE%\\.local\\share\\gitoodo\\assistants\\codex.cmd\" -c cli_auth_credentials_store=file %*\r\nexit /b %ERRORLEVEL%\r\n";
    const NPM_EXE: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\n\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n";
    const NPM_NODE: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n";

    fn check(files: &[(&str, &str)], shim: &str, home: &str, dirs: &[&str]) -> Option<Resolved> {
        let files: HashMap<PathBuf, String> = files
            .iter()
            .map(|(p, t)| (PathBuf::from(p), (*t).to_owned()))
            .collect();
        let dirs: Vec<PathBuf> = dirs.iter().map(PathBuf::from).collect();
        let read = |p: &Path| files.get(p).cloned();
        let is_file = |p: &Path| files.contains_key(p);
        resolve(
            Path::new(shim),
            &Reader {
                read: &read,
                is_file: &is_file,
                dirs: &dirs,
                home: Some(Path::new(home)),
            },
        )
    }

    #[test]
    fn gitoodos_launcher_resolves_through_npms_shim_to_the_exe() {
        let found = check(
            &[
                ("/h/.local/bin/claude.cmd", &LAUNCHER.replace("codex", "claude").replace(" -c cli_auth_credentials_store=file", "")),
                ("/h/.local/share/gitoodo/assistants/claude.cmd", NPM_EXE),
                ("/h/.local/share/gitoodo/assistants/node_modules/@anthropic-ai/claude-code/bin/claude.exe", ""),
            ],
            "/h/.local/bin/claude.cmd",
            "/h",
            &[],
        )
        .unwrap();
        assert_eq!(
            found.program,
            Path::new(
                "/h/.local/share/gitoodo/assistants/node_modules/@anthropic-ai/claude-code/bin/claude.exe"
            )
        );
        assert!(found.args.is_empty());
        assert_eq!(
            found.path_prepend,
            [PathBuf::from("/h/.local/share/gitoodo/assistants")]
        );
    }

    #[test]
    fn the_launchers_extra_arguments_follow_the_node_script() {
        let found = check(
            &[
                ("/h/.local/bin/codex.cmd", LAUNCHER),
                ("/h/.local/share/gitoodo/assistants/codex.cmd", NPM_NODE),
                ("/h/.local/share/gitoodo/assistants/node.exe", ""),
                (
                    "/h/.local/share/gitoodo/assistants/node_modules/@openai/codex/bin/codex.js",
                    "",
                ),
            ],
            "/h/.local/bin/codex.cmd",
            "/h",
            &[],
        );
        // The script is no file the test lists as program: the first word is node.exe.
        let found = found.unwrap();
        assert_eq!(
            found.program,
            Path::new("/h/.local/share/gitoodo/assistants/node.exe")
        );
        assert_eq!(
            Path::new(&found.args[0]),
            Path::new("/h/.local/share/gitoodo/assistants/node_modules/@openai/codex/bin/codex.js")
        );
        assert_eq!(found.args[1..], ["-c", "cli_auth_credentials_store=file"]);
    }

    #[test]
    fn node_without_its_own_exe_is_found_on_the_path() {
        let found = check(
            &[("/n/codex.cmd", NPM_NODE), ("/bin/node.exe", "")],
            "/n/codex.cmd",
            "/h",
            &["/bin"],
        )
        .unwrap();
        assert_eq!(found.program, Path::new("/bin/node.exe"));
        assert_eq!(found.args.len(), 1);
        assert_eq!(
            Path::new(&found.args[0]),
            Path::new("/n/node_modules/@openai/codex/bin/codex.js")
        );
    }

    #[test]
    fn an_unknown_shim_stays_a_shim() {
        let other = "@echo off\r\nset NODE_PATH=C:\\x\r\n\"%dp0%\\a.exe\" %*\r\n";
        assert_eq!(
            check(
                &[("/n/a.cmd", other), ("/n/a.exe", "")],
                "/n/a.cmd",
                "/h",
                &[]
            ),
            None
        );
        let plain = "@echo off\r\necho hi\r\n";
        assert_eq!(check(&[("/n/a.cmd", plain)], "/n/a.cmd", "/h", &[]), None);
        // A program that is no batch file is nothing to resolve.
        assert_eq!(check(&[("/n/a.exe", "")], "/n/a.exe", "/h", &[]), None);
    }

    #[test]
    fn a_target_that_is_missing_stays_a_shim() {
        assert_eq!(check(&[("/n/a.cmd", NPM_EXE)], "/n/a.cmd", "/h", &[]), None);
    }

    #[test]
    fn the_arguments_that_broke_the_start_are_quoted_for_cmd() {
        let hostile = r#"{"matcher":"a|b&c<d>e","q":"x \"y\" z\\"}"#;
        let quoted = quote(hostile).unwrap();
        assert!(quoted.starts_with('"') && quoted.ends_with('"'));
        // Every quote inside is doubled: cmd stays inside its quotes at each of them.
        let inner = &quoted[1..quoted.len() - 1];
        assert!(!inner.replace("\"\"", "").contains('"'));
        assert!(quoted.contains("a|b&c<d>e"));
        // Backslashes before a quote and at the end double.
        assert_eq!(quote(r"a\").unwrap(), r#""a\\""#);
        assert_eq!(quote(r#"a\"b"#).unwrap(), r#""a\\""b""#);
    }

    #[test]
    fn what_no_quoting_carries_is_refused() {
        for bad in ["a^b", "100%", "a\nb", "!x"] {
            assert!(quote(bad).is_err(), "{bad}");
        }
        assert!(batch_file(Path::new(r"C:\a b\x.cmd"), &["a|b".into()]).is_ok());
        assert!(batch_file(Path::new(r"C:\a&b\x.cmd"), &[]).is_err());
    }

    #[test]
    fn the_batch_file_calls_the_shim_with_every_argument_quoted() {
        let text = batch_file(
            Path::new(r"C:\u\claude.cmd"),
            &["--settings".into(), "{\"m\":\"a|b\"}".into(), "x y".into()],
        )
        .unwrap();
        assert_eq!(
            text,
            "@echo off\r\nchcp 65001 >nul\r\ncall \"C:\\u\\claude.cmd\" \"--settings\" \"{\"\"m\"\":\"\"a|b\"\"}\" \"x y\"\r\nexit /b %ERRORLEVEL%\r\n"
        );
    }

    #[test]
    fn a_bare_name_is_the_first_program_windows_would_start() {
        let first = tempfile::tempdir().unwrap();
        let later = tempfile::tempdir().unwrap();
        std::fs::write(later.path().join("claude.cmd"), "").unwrap();
        let dirs = vec![first.path().to_path_buf(), later.path().to_path_buf()];
        assert_eq!(
            first_on_path("claude", &dirs, None),
            Some(later.path().join("claude.cmd"))
        );
        // An `.exe` in an earlier folder starts, not the shim further down.
        std::fs::write(first.path().join("claude.exe"), "").unwrap();
        assert_eq!(
            first_on_path("claude", &dirs, None),
            Some(first.path().join("claude.exe"))
        );
        // In one folder `PATHEXT` decides: `.EXE` before `.CMD`.
        std::fs::write(later.path().join("codex.cmd"), "").unwrap();
        std::fs::write(later.path().join("codex.exe"), "").unwrap();
        assert_eq!(
            first_on_path("codex", &dirs, Some(".COM;.EXE;.BAT;.CMD")),
            Some(later.path().join("codex.exe"))
        );
        assert_eq!(first_on_path("missing", &dirs, None), None);
    }

    #[test]
    fn the_shims_folders_go_in_front_of_the_path() {
        let shim = Direct {
            program: PathBuf::from("/a/claude.exe"),
            args: Vec::new(),
            path_prepend: vec![PathBuf::from("/h/assistants")],
        };
        let mut command = std::process::Command::new("x");
        command.env("PATH", "/usr/bin");
        shim.set_path(&mut command);
        let path = command
            .get_envs()
            .find(|(k, _)| *k == "PATH")
            .and_then(|(_, v)| v)
            .unwrap()
            .to_owned();
        let sep = if cfg!(windows) { ";" } else { ":" };
        assert_eq!(
            path,
            std::ffi::OsString::from(format!("/h/assistants{sep}/usr/bin"))
        );
        // Without folders the PATH stays as it is.
        let mut plain = std::process::Command::new("x");
        Direct {
            path_prepend: Vec::new(),
            ..shim
        }
        .set_path(&mut plain);
        assert_eq!(plain.get_envs().count(), 0);
    }

    /// Not a test of its own: the program the Windows tests start dumps its arguments.
    #[test]
    fn dump_args() {
        if let Some(file) = std::env::var_os("GITOODO_SHIM_DUMP") {
            let args: Vec<String> = std::env::args().collect();
            let at = args.iter().position(|a| a == "--").unwrap();
            std::fs::write(file, args[at + 1..].join("\u{1f}")).unwrap();
        }
    }

    /// Starts `program` with `lead` and `args` (after `--`, where the test harness ignores them)
    /// and returns what the program received.
    #[cfg(windows)]
    fn received(program: &Path, mut lead: Vec<String>, args: &[String]) -> Vec<String> {
        let dump = program.with_file_name("dump.txt");
        let _ = std::fs::remove_file(&dump);
        lead.extend([
            "agent::win_shim::tests::dump_args".into(),
            "--exact".into(),
            "--".into(),
        ]);
        let status = std::process::Command::new(program)
            .args(lead)
            .args(args)
            .env("GITOODO_SHIM_DUMP", &dump)
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
        std::fs::read_to_string(dump)
            .unwrap()
            .split('\u{1f}')
            .map(str::to_owned)
            .collect()
    }

    #[cfg(windows)]
    #[test]
    fn a_shim_with_cmds_special_characters_passes_them_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(
            std::env::current_exe().unwrap(),
            dir.path().join("inner.exe"),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("claude.cmd"),
            NPM_EXE.replace(
                "%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe",
                "%dp0%\\inner.exe",
            ),
        )
        .unwrap();
        let hostile: Vec<String> = [
            r#"{"matcher":"permission_prompt|elicitation_dialog"}"#,
            "a & b < c > d ^ e % f \"g\"",
            "| & < > ^ % \"",
        ]
        .map(String::from)
        .into();
        let shim = dir.path().join("claude.cmd");
        let found = resolve_here(shim.to_str().unwrap(), &[]).expect("the shim resolves");
        assert_eq!(received(&found.program, found.args, &hostile), hostile);
    }

    #[cfg(windows)]
    #[test]
    fn a_shim_that_stays_one_gets_what_can_be_quoted_and_refuses_the_rest() {
        let temp = tempfile::tempdir().unwrap();
        // A user folder with characters outside ASCII: the batch file and the shim live there.
        let dir = temp.path().join("Jürgen");
        std::fs::create_dir(&dir).unwrap();
        std::fs::copy(std::env::current_exe().unwrap(), dir.join("inner.exe")).unwrap();
        let shim = dir.join("agent.cmd");
        std::fs::write(
            &shim,
            "@echo off\r\nset NODE_PATH=x\r\ncall \"%~dp0inner.exe\" agent::win_shim::tests::dump_args --exact -- %*\r\n",
        )
        .unwrap();
        assert_eq!(resolve_here(shim.to_str().unwrap(), &[]), None);
        let args: Vec<String> = [
            r#"{"m":"a|b"}"#,
            "a & b < c > d \"q\"",
            "x y",
            r"Grüße aus C:\Users\Jürgen",
        ]
        .map(String::from)
        .into();
        let file = dir.join("start.cmd");
        std::fs::write(&file, batch_file(&shim, &args).unwrap()).unwrap();
        let dump = dir.join("dump.txt");
        let status = std::process::Command::new("cmd.exe")
            .args(["/d", "/c"])
            .arg(&file)
            .env("GITOODO_SHIM_DUMP", &dump)
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
        assert_eq!(std::fs::read_to_string(dump).unwrap(), args.join("\u{1f}"));
        assert!(batch_file(&shim, &["^ %".into()]).is_err());
    }

    /// The installed Claude Code behind Gitoodo's launcher, started as a worker starts it with
    /// the settings that broke the start (#3005). Needs Claude Code (signed in or not) in
    /// `%USERPROFILE%\.local\bin`: `cargo test win_shim -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs Claude Code installed by Gitoodo on this computer"]
    fn the_installed_claude_starts_with_the_workers_settings() {
        let bin = crate::agent::detect::home_dir()
            .unwrap()
            .join(".local")
            .join("bin");
        let found = resolve_here("claude", &[bin]).expect("the launcher resolves");
        let shim = Direct {
            program: found.program,
            args: found.args,
            path_prepend: found.path_prepend,
        };
        let settings = r#"{"hooks":{"Notification":[{"matcher":"permission_prompt|elicitation_dialog","hooks":[{"type":"command","command":"echo x"}]}]}}"#;
        let mut command = std::process::Command::new(&shim.program);
        command
            .args(&shim.args)
            .args(["-p", "--settings", settings, "Reply with exactly: OK"]);
        shim.set_path(&mut command);
        let output = command.output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let errors = String::from_utf8_lossy(&output.stderr);
        // Through the shim `cmd` ran the `|` as a pipe: exit 255 and its syntax error, Claude
        // never started. Claude's own answer (or, without a sign-in here, its login notice)
        // shows it read every argument.
        assert_ne!(output.status.code(), Some(255), "{errors} {text}");
        assert!(
            (output.status.success() && text.contains("OK")) || text.contains("Not logged in"),
            "{} {errors} {text}",
            output.status
        );
    }
}
