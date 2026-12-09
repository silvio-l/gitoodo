//! Discovery on this computer: the person's setup as its configuration points at it.
//!
//! - Git: the global `core.hooksPath` folder, `init.templateDir`'s `hooks`, and the
//!   config-based hooks (`hook.<name>.command`, `hook.<name>.event`).
//! - Each agent whose folder exists: its user-level instructions file (Claude Code's
//!   `CLAUDE.md`, Codex's `AGENTS.md`) and Claude Code's user-level command hooks. What workers
//!   do not load on this computer either (skills, slash commands, plugins, Codex's own hooks:
//!   workers start lean, `agent::lean`) is listed as [`SkipReason::NotLoaded`], not carried.
//! - Whatever those texts reference, followed up to [`super::MAX_DEPTH`] steps: files and folders
//!   below the home folder, and the commands a line runs when they are scripts in a `PATH`
//!   folder below the home folder. A program (not a script) is reported in
//!   [`super::Manifest::programs`], never copied.
//! - The credentials the texts reference ([`super::credentials`]).

use super::credentials::{self, Found};
use super::refs;
use super::safety::{self, credential_store_name, ssh_path};
use super::{
    AgentPart, ConfigHook, CredentialKind, CredentialRef, Discovered, FileEntry, GitPart, Manifest,
    OpenCodePart, PiPart, Program, ProviderKey, SkipReason, Skipped, sha256_hex,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

/// What discovery reads from this computer.
pub struct Source<'a> {
    pub home: PathBuf,
    /// This process's environment (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, credential variables).
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// The folders of this computer's `PATH` (process and login shell).
    pub path_dirs: Vec<PathBuf>,
    /// The global git configuration in order, keys lower case ([`read_git_global`]).
    pub git: Vec<(String, String)>,
    /// Runs a program and gives its trimmed standard output on success (CLI token commands).
    pub run: &'a dyn Fn(&str, &[&str]) -> Option<String>,
    /// The values of credential variables `env` lacks, where a fresh sign-in sets them
    /// ([`super::login_env::lookup`]); asked once per discovery.
    pub login_env: &'a dyn Fn(&[String]) -> BTreeMap<String, String>,
    /// Read credential values (the dispatcher); the app's list reads names only.
    pub read_values: bool,
    pub os: &'a str,
}

/// This computer's discovery source from its real environment.
pub fn from_env<'a>(
    env: &'a dyn Fn(&str) -> Option<String>,
    run: &'a dyn Fn(&str, &[&str]) -> Option<String>,
    read_values: bool,
) -> Option<Source<'a>> {
    let home = crate::agent::detect::home_dir()?;
    let mut path_dirs = crate::agent::detect::process_path_dirs();
    for dir in crate::agent::detect::login_dirs() {
        if !path_dirs.contains(&dir) {
            path_dirs.push(dir);
        }
    }
    Some(Source {
        home,
        env,
        path_dirs,
        git: read_git_global(),
        run,
        login_env: &super::login_env::lookup,
        read_values,
        os: std::env::consts::OS,
    })
}

/// Runs `program args` and gives its trimmed standard output when it succeeds within the
/// default wait; stderr is dropped. For CLI token commands and `git config`.
#[must_use]
pub fn run_program(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// One value of `git <args>`.
#[must_use]
pub fn git_value(args: &[&str]) -> Option<String> {
    run_program("git", args)
}

/// The global git configuration (`git config --global --list -z`): `(key, value)` in order,
/// keys lower case. Empty without git or a global file.
#[must_use]
pub fn read_git_global() -> Vec<(String, String)> {
    let Ok(out) = std::process::Command::new("git")
        .args(["config", "--global", "--list", "-z"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    parse_git_list(&String::from_utf8_lossy(&out.stdout))
}

/// Parses `git config --list -z` output.
#[must_use]
pub fn parse_git_list(text: &str) -> Vec<(String, String)> {
    text.split('\0')
        .filter(|e| !e.is_empty())
        .map(|entry| match entry.split_once('\n') {
            Some((k, v)) => (k.to_ascii_lowercase(), v.to_owned()),
            None => (entry.to_ascii_lowercase(), String::new()),
        })
        .collect()
}

/// Folders whose programs come with the system: never reported as needs.
fn system_dir(dir: &Path) -> bool {
    let text = dir
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    [
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
        "/usr/libexec",
        "/system/",
        "c:/windows",
    ]
    .iter()
    .any(|s| {
        let s = s.trim_end_matches('/');
        text == s || text.starts_with(&format!("{s}/"))
    })
}

/// How a carried text is read for the commands it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A shell script or a hook command line: every command word.
    Shell,
    /// Instructions: the commands in code spans and blocks.
    Markdown,
    /// Anything else (Python, data): paths and variables only.
    Other,
}

fn text_kind(rel: &str, text: &str) -> Kind {
    let lower = rel.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    if name.ends_with(".md") {
        return Kind::Markdown;
    }
    if let Some(interp) = refs::interpreter(text) {
        let base = interp.rsplit('/').next().unwrap_or(&interp);
        return if matches!(base, "sh" | "bash" | "zsh" | "dash" | "ksh") {
            Kind::Shell
        } else {
            Kind::Other
        };
    }
    if [".sh", ".bash", ".zsh"].iter().any(|e| name.ends_with(e)) || !name.contains('.') {
        Kind::Shell
    } else {
        Kind::Other
    }
}

/// Files that are state rather than setup: caches, logs, locks, backups.
fn state_file(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    lower.split('/').any(|part| {
        matches!(
            part,
            ".cache" | "cache" | "caches" | "backups" | "logs" | "tmp"
        )
    }) || [".log", ".lock", ".pid", ".bak", ".tmp", ".swp"]
        .iter()
        .any(|ext| name.ends_with(ext))
        || name.contains(".backup")
}

/// Whether a file is a script: executable or starting with `#!`.
fn script_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0) {
            return true;
        }
    }
    let mut head = [0_u8; 2];
    std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .is_ok()
        && head == *b"#!"
}

/// How a program came onto this computer, read from where it really lives.
#[must_use]
pub fn install_hint(real: &Path) -> Option<String> {
    let text = real.to_string_lossy().replace('\\', "/");
    let after = |marker: &str| -> Option<String> {
        let at = text.find(marker)? + marker.len();
        let rest = &text[at..];
        let mut parts = rest.split('/');
        let first = parts.next()?;
        let name = if first.starts_with('@') {
            format!("{first}/{}", parts.next()?)
        } else {
            first.to_owned()
        };
        (!name.is_empty()).then_some(name)
    };
    if let Some(formula) = after("/Cellar/") {
        return Some(format!("brew install {formula}"));
    }
    if let Some(pkg) = after("/node_modules/") {
        return Some(format!("npm install -g {pkg}"));
    }
    if let Some(pkg) = after("/pipx/venvs/") {
        return Some(format!("pipx install {pkg}"));
    }
    None
}

struct Walk<'a> {
    src: &'a Source<'a>,
    home_text: String,
    files: BTreeMap<String, FileEntry>,
    blobs: BTreeMap<String, Vec<u8>>,
    total: u64,
    dirs: BTreeSet<String>,
    skipped: BTreeSet<Skipped>,
    programs: BTreeMap<String, Option<String>>,
    path_dirs: BTreeSet<String>,
    secret_files: BTreeSet<String>,
    commands: BTreeSet<String>,
    vars: BTreeSet<String>,
    creds: Found,
    queue: VecDeque<(String, Kind, usize)>,
}

impl Walk<'_> {
    fn skip(&mut self, item: &str, reason: SkipReason) {
        self.skipped.insert(Skipped {
            item: item.to_owned(),
            reason,
            missing: None,
        });
    }

    fn rel_of(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.src.home).ok()?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        super::safe_rel(&rel).then_some(rel)
    }

    /// Carries an already-sanitized synthetic blob under `rel` (e.g. an agent config JSON whose
    /// API keys were extracted into `self.creds`).
    fn blob(&mut self, rel: &str, content: Vec<u8>) -> bool {
        if !super::safe_rel(rel) {
            return false;
        }
        let size = content.len() as u64;
        if size > super::MAX_FILE
            || self.files.len() >= super::MAX_FILES
            || self.total + size > super::MAX_TOTAL
        {
            self.skip(rel, SkipReason::Limit);
            return false;
        }
        let sha = sha256_hex(&content);
        self.total += size;
        self.files.insert(
            rel.to_owned(),
            FileEntry {
                rel: rel.to_owned(),
                sha256: sha.clone(),
                exec: false,
            },
        );
        self.blobs.insert(sha, content);
        true
    }

    /// Carries one file; `Some(true)` when it is carried now or was before.
    fn file(&mut self, path: &Path, depth: usize) -> bool {
        let Some(rel) = self.rel_of(path) else {
            self.skip(&path.to_string_lossy(), SkipReason::OutsideHome);
            return false;
        };
        if self.files.contains_key(&rel) {
            return true;
        }
        if state_file(&rel) {
            return false;
        }
        if ssh_path(&rel) {
            self.skip(&rel, SkipReason::SshKey);
            return false;
        }
        let checked = match safety::check(path, &self.src.home) {
            Ok(c) => c,
            Err(reason) => {
                self.skip(&rel, reason);
                return false;
            }
        };
        let text = String::from_utf8_lossy(&checked.content).into_owned();
        // A script run by an interpreter of a package (a virtual environment below the home
        // folder) is that package's program, not the person's script.
        if checked.exec
            && let Some(interp) = refs::interpreter(&text)
            && Path::new(&interp).is_absolute()
            && Path::new(&interp).starts_with(&self.src.home)
        {
            let name = rel.rsplit('/').next().unwrap_or(&rel).to_owned();
            self.programs.insert(
                name,
                install_hint(Path::new(&interp)).or(install_hint(&checked.real)),
            );
            return false;
        }
        let size = checked.content.len() as u64;
        if self.files.len() >= super::MAX_FILES || self.total + size > super::MAX_TOTAL {
            self.skip(&rel, SkipReason::Limit);
            return false;
        }
        let sha = sha256_hex(&checked.content);
        self.total += size;
        self.files.insert(
            rel.clone(),
            FileEntry {
                rel: rel.clone(),
                sha256: sha.clone(),
                exec: checked.exec,
            },
        );
        self.blobs.insert(sha, checked.content);
        if depth < super::MAX_DEPTH {
            let kind = text_kind(&rel, &text);
            self.queue.push_back((text, kind, depth + 1));
        }
        true
    }

    /// Carries a folder's files (at most [`super::MAX_DIR_FILES`]): a configured hook folder
    /// with one level of subfolders; a folder a text names (`scripts_only`) with its own scripts
    /// only, so naming `~/.config/x` does not carry what else lies there.
    fn dir(&mut self, path: &Path, depth: usize, level: usize, scripts_only: bool) {
        let Some(rel) = self.rel_of(path) else {
            self.skip(&path.to_string_lossy(), SkipReason::OutsideHome);
            return;
        };
        if ssh_path(&rel) {
            self.skip(&rel, SkipReason::SshKey);
            return;
        }
        if credential_store_name(&rel) {
            self.skip(&rel, SkipReason::Secret);
            return;
        }
        if level == 0 && !scripts_only {
            match std::fs::canonicalize(path) {
                Ok(real)
                    if real.starts_with(
                        std::fs::canonicalize(&self.src.home)
                            .unwrap_or_else(|_| self.src.home.clone()),
                    ) => {}
                _ => {
                    self.skip(&rel, SkipReason::OutsideHome);
                    return;
                }
            }
            self.dirs.insert(rel);
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        let mut names: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        names.sort();
        let mut taken = 0;
        for entry in names {
            let name = entry
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.ends_with(".sample")
                || name == "__pycache__"
                || name == ".DS_Store"
                || name == ".git"
                || name.ends_with(".pyc")
            {
                continue;
            }
            if entry.is_dir() {
                if level == 0 && !scripts_only {
                    self.dir(&entry, depth, 1, false);
                }
                continue;
            }
            if scripts_only && !script_file(&entry) {
                continue;
            }
            if taken >= super::MAX_DIR_FILES {
                let rel = self.rel_of(&entry).unwrap_or(name);
                self.skip(&rel, SkipReason::Limit);
                continue;
            }
            taken += 1;
            self.file(&entry, depth);
        }
    }

    /// A referenced home path: folder, script, env file or something that stays.
    fn reference(&mut self, rel: &str, sourced: bool, depth: usize) {
        let path = self.src.home.join(rel);
        if ssh_path(rel) {
            if path.exists() {
                self.skip(rel, SkipReason::SshKey);
            }
            return;
        }
        if path.is_dir() {
            // A top-level folder (`~/.claude`, `~/bin`) is no reference to a set of scripts.
            if rel.contains('/') && !state_file(rel) && !self.dirs.contains(rel) {
                self.dir(&path, depth, 0, true);
            }
            return;
        }
        if !path.is_file() {
            return;
        }
        let name = rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase();
        let env_like = name.ends_with(".env") || name.starts_with(".env");
        if env_like || (sourced && credential_store_name(rel)) {
            let content = std::fs::read(&path).unwrap_or_default();
            if (content.len() as u64) <= super::MAX_FILE && safety::is_text(&content) {
                let text = String::from_utf8_lossy(&content);
                credentials::env_file(&mut self.creds, rel, &text, self.src.read_values);
                self.secret_files.insert(rel.to_owned());
            } else {
                self.skip(rel, SkipReason::Secret);
            }
            return;
        }
        self.file(&path, depth);
    }

    /// A command word: a script in a `PATH` folder below home is carried with its folder on
    /// the workers' `PATH`; a program is reported.
    fn command(&mut self, name: &str, depth: usize) {
        if !self.commands.insert(name.to_owned()) {
            return;
        }
        let windows = self.src.os == "windows";
        let candidates: Vec<String> = if windows {
            [".exe", ".cmd", ".bat", ".ps1", ""]
                .iter()
                .map(|ext| format!("{name}{ext}"))
                .collect()
        } else {
            vec![name.to_owned()]
        };
        let found = self.src.path_dirs.iter().find_map(|dir| {
            candidates
                .iter()
                .map(|c| dir.join(c))
                .find(|p| p.is_file())
                .map(|p| (dir.clone(), p))
        });
        let Some((dir, path)) = found else {
            return;
        };
        if system_dir(&dir) {
            return;
        }
        let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if dir.starts_with(&self.src.home) {
            let script = std::fs::read(&real)
                .map(|b| safety::is_text(&b) && (b.starts_with(b"#!") || windows))
                .unwrap_or(false);
            let package = install_hint(&real).is_some();
            if script && !package {
                if self.file(&path, depth)
                    && let Some(rel) = self.rel_of(&dir)
                {
                    self.path_dirs.insert(rel);
                }
                return;
            }
        }
        self.programs.insert(name.to_owned(), install_hint(&real));
    }

    /// Follows the references of one text.
    fn follow(&mut self, text: &str, kind: Kind, depth: usize) {
        let home = self.home_text.clone();
        let sourced: Vec<String> = refs::sourced(text)
            .iter()
            .flat_map(|w| refs::home_paths(w, &home))
            .collect();
        for rel in refs::home_paths(text, &home) {
            let is_sourced = sourced.contains(&rel);
            self.reference(&rel, is_sourced, depth);
        }
        if kind != Kind::Other {
            for name in refs::commands(text, kind == Kind::Markdown) {
                self.command(&name, depth);
            }
        }
        self.vars.extend(refs::variables(text));
    }

    fn drain(&mut self) {
        while let Some((text, kind, depth)) = self.queue.pop_front() {
            self.follow(&text, kind, depth);
        }
    }
}

/// Expands `~`, `$HOME` and `${HOME}` at the start of a configured path; `None` for a path
/// relative to a repository.
fn expand(value: &str, home: &Path) -> Option<PathBuf> {
    for prefix in ["~/", "$HOME/", "${HOME}/", "~\\"] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return Some(home.join(rest));
        }
    }
    let path = PathBuf::from(value);
    path.is_absolute().then_some(path)
}

/// The command hooks of an agent's settings object (`hooks` of Claude Code's `settings.json`):
/// matcher groups with only their `command` hooks; `Null` when none are left.
fn command_hooks(hooks: &serde_json::Value) -> (serde_json::Value, Vec<String>) {
    let mut commands = Vec::new();
    let Some(events) = hooks.as_object() else {
        return (serde_json::Value::Null, commands);
    };
    let mut out = serde_json::Map::new();
    for (event, groups) in events {
        let Some(groups) = groups.as_array() else {
            continue;
        };
        let mut kept = Vec::new();
        for group in groups {
            let Some(list) = group.get("hooks").and_then(|h| h.as_array()) else {
                continue;
            };
            let cmds: Vec<serde_json::Value> = list
                .iter()
                .filter(|h| h.get("type").and_then(|t| t.as_str()) == Some("command"))
                .filter(|h| h.get("command").and_then(|c| c.as_str()).is_some())
                .cloned()
                .collect();
            if cmds.is_empty() {
                continue;
            }
            for c in &cmds {
                if let Some(text) = c.get("command").and_then(|c| c.as_str()) {
                    commands.push(text.to_owned());
                }
            }
            let mut group = group.clone();
            group["hooks"] = serde_json::Value::Array(cmds);
            kept.push(group);
        }
        if !kept.is_empty() {
            out.insert(event.clone(), serde_json::Value::Array(kept));
        }
    }
    if out.is_empty() {
        (serde_json::Value::Null, commands)
    } else {
        (serde_json::Value::Object(out), commands)
    }
}

/// Discovers the setup ([`Discovered`]): the manifest, file contents and, with
/// `src.read_values`, the credential values.
#[must_use]
pub fn discover(src: &Source<'_>) -> Discovered {
    let mut walk = Walk {
        src,
        home_text: src.home.to_string_lossy().into_owned(),
        files: BTreeMap::new(),
        blobs: BTreeMap::new(),
        total: 0,
        dirs: BTreeSet::new(),
        skipped: BTreeSet::new(),
        programs: BTreeMap::new(),
        path_dirs: BTreeSet::new(),
        secret_files: BTreeSet::new(),
        commands: BTreeSet::new(),
        vars: BTreeSet::new(),
        creds: Found::default(),
        queue: VecDeque::new(),
    };
    let git = git_part(&mut walk);
    let claude = claude_part(&mut walk);
    let codex = codex_part(&mut walk);
    let pi = pi_part(&mut walk);
    let opencode = opencode_part(&mut walk);
    other_agents(&mut walk);
    walk.drain();
    let vars: Vec<String> = walk.vars.iter().cloned().collect();
    let commands: Vec<String> = walk.commands.iter().cloned().collect();
    credentials::env_vars(
        &mut walk.creds,
        &vars,
        src.env,
        src.login_env,
        src.read_values,
    );
    // The service's own `PATH` is short: the CLI is run from where this computer's `PATH` has it.
    let run = |program: &str, args: &[&str]| {
        let full = src
            .path_dirs
            .iter()
            .map(|d| d.join(program))
            .find(|p| p.is_file())
            .map_or_else(|| program.to_owned(), |p| p.to_string_lossy().into_owned());
        (src.run)(&full, args)
    };
    credentials::cli_logins(&mut walk.creds, &commands, &run, src.read_values);
    let skipped_creds = std::mem::take(&mut walk.creds.skipped);
    walk.skipped.extend(skipped_creds);
    let programs = walk
        .programs
        .iter()
        .filter(|(name, _)| {
            !walk
                .files
                .keys()
                .any(|r| r.rsplit('/').next() == Some(name.as_str()))
        })
        .map(|(name, hint)| Program {
            name: name.clone(),
            hint: hint.clone(),
        })
        .collect();
    let mut credentials = std::mem::take(&mut walk.creds.refs);
    credentials.sort();
    Discovered {
        manifest: Manifest {
            source_home: walk.home_text.clone(),
            source_os: src.os.to_owned(),
            files: walk.files.into_values().collect(),
            dirs: walk.dirs.into_iter().collect(),
            git,
            claude,
            codex,
            pi,
            opencode,
            path_dirs: walk.path_dirs.into_iter().collect(),
            secret_files: walk.secret_files.into_iter().collect(),
            skipped: walk.skipped.into_iter().collect(),
            programs,
            credentials,
        },
        blobs: walk.blobs,
        values: std::mem::take(&mut walk.creds.values),
    }
}

/// Git: the hooks folder, the template's hooks and the config hooks.
fn git_part(walk: &mut Walk<'_>) -> GitPart {
    let home = &walk.src.home.clone();
    // Git.
    let src = walk.src;
    let mut git = GitPart::default();
    let get = |key: &str| {
        src.git
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    if let Some(dir) = get("core.hookspath").and_then(|v| expand(&v, home))
        && dir.is_dir()
    {
        walk.dir(&dir, 1, 0, false);
        git.hooks_path = walk.rel_of(&dir).filter(|r| walk.dirs.contains(r));
    }
    if let Some(tpl) = get("init.templatedir").and_then(|v| expand(&v, home))
        && tpl.join("hooks").is_dir()
    {
        walk.dir(&tpl.join("hooks"), 1, 0, false);
        let hooks_rel = walk.rel_of(&tpl.join("hooks"));
        git.template_dir = walk
            .rel_of(&tpl)
            .filter(|_| hooks_rel.as_ref().is_some_and(|h| walk.dirs.contains(h)));
    }
    let mut names: Vec<String> = Vec::new();
    for (key, _) in &src.git {
        if let Some(name) = key
            .strip_prefix("hook.")
            .and_then(|k| k.strip_suffix(".command"))
            && !names.contains(&name.to_owned())
        {
            names.push(name.to_owned());
        }
    }
    for name in names {
        let Some(command) = get(&format!("hook.{name}.command")) else {
            continue;
        };
        let mut events = Vec::new();
        for (k, v) in &src.git {
            if *k == format!("hook.{name}.event") {
                if v.is_empty() {
                    events.clear();
                } else {
                    events.push(v.clone());
                }
            }
        }
        if events.is_empty() {
            continue;
        }
        walk.follow(&command, Kind::Shell, 1);
        git.hooks.push(ConfigHook {
            name,
            events,
            command,
        });
    }
    git
}

/// Claude Code: its user instructions and command hooks.
fn claude_part(walk: &mut Walk<'_>) -> Option<AgentPart> {
    let home = &walk.src.home.clone();
    let src = walk.src;
    let claude_dir = (src.env)("CLAUDE_CONFIG_DIR")
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"));
    if claude_dir.is_dir() {
        let mut part = AgentPart::default();
        let file = claude_dir.join("CLAUDE.md");
        if file.is_file() && walk.file(&file, 1) {
            part.instructions = walk.rel_of(&file);
        }
        if let Ok(text) = std::fs::read_to_string(claude_dir.join("settings.json"))
            && let Ok(settings) = serde_json::from_str::<serde_json::Value>(&text)
        {
            let (hooks, commands) =
                command_hooks(settings.get("hooks").unwrap_or(&serde_json::Value::Null));
            for c in &commands {
                walk.follow(c, Kind::Shell, 1);
            }
            part.hooks = hooks;
            if settings
                .get("enabledPlugins")
                .and_then(|p| p.as_object())
                .is_some_and(|p| p.values().any(|v| v.as_bool() == Some(true)))
            {
                walk.skip(
                    &format!("{}/plugins", rel_label(walk, &claude_dir)),
                    SkipReason::NotLoaded,
                );
            }
        }
        for sub in ["skills", "commands", "agents"] {
            if claude_dir.join(sub).is_dir() {
                walk.skip(
                    &format!("{}/{sub}", rel_label(walk, &claude_dir)),
                    SkipReason::NotLoaded,
                );
            }
        }
        if part.instructions.is_some() || !part.hooks.is_null() {
            return Some(part);
        }
    }
    None
}

/// Codex: its user instructions (its own hooks are not loaded by workers).
fn codex_part(walk: &mut Walk<'_>) -> Option<AgentPart> {
    let home = &walk.src.home.clone();
    let src = walk.src;
    let codex_dir = (src.env)("CODEX_HOME")
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    if codex_dir.is_dir() {
        let mut part = AgentPart::default();
        for name in ["AGENTS.override.md", "AGENTS.md"] {
            let file = codex_dir.join(name);
            if file.is_file() {
                if walk.file(&file, 1) {
                    part.instructions = walk.rel_of(&file);
                }
                break;
            }
        }
        if let Ok(text) = std::fs::read_to_string(codex_dir.join("config.toml"))
            && let Ok(config) = toml::from_str::<toml::Table>(&text)
            && config
                .get("hooks")
                .and_then(|h| h.as_table())
                .is_some_and(|h| h.iter().any(|(k, v)| k != "state" && v.is_array()))
        {
            walk.skip(
                &format!("{}/config.toml hooks", rel_label(walk, &codex_dir)),
                SkipReason::NotLoaded,
            );
        }
        if codex_dir.join("skills").is_dir() {
            walk.skip(
                &format!("{}/skills", rel_label(walk, &codex_dir)),
                SkipReason::NotLoaded,
            );
        }
        if part.instructions.is_some() {
            return Some(part);
        }
    }
    None
}

/// Pi (`~/.pi/agent` or `PI_CODING_AGENT_DIR`): sanitized `models.json` (provider API keys
/// extracted into the credential vault), `settings.json`, and the paired LAN CA certificate
/// (`local-ai-lan.crt`, PEM certificate only — never a private key).
fn pi_part(walk: &mut Walk<'_>) -> Option<PiPart> {
    let home = walk.src.home.clone();
    let pi_dir = (walk.src.env)("PI_CODING_AGENT_DIR")
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".pi").join("agent"));
    if !pi_dir.is_dir() {
        return None;
    }
    let mut part = PiPart::default();
    let models_path = pi_dir.join("models.json");
    if let Ok(text) = std::fs::read_to_string(&models_path)
        && let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&text)
    {
        if let Some(providers) = json.get_mut("providers").and_then(|v| v.as_object_mut()) {
            for (provider, cfg) in providers.iter_mut() {
                let Some(obj) = cfg.as_object_mut() else {
                    continue;
                };
                let Some(raw_key) = obj.get("apiKey").and_then(|v| v.as_str()) else {
                    continue;
                };
                let trimmed = raw_key.trim();
                if trimmed.is_empty()
                    || trimmed.starts_with('!')
                    || trimmed.starts_with('$')
                    || trimmed.starts_with('{')
                {
                    continue;
                }
                let cred_id = format!("pi:provider:{provider}:apiKey");
                let env_name = format!(
                    "PI_PROVIDER_{}_API_KEY",
                    provider
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() {
                            c.to_ascii_uppercase()
                        } else {
                            '_'
                        })
                        .collect::<String>()
                );
                walk.creds.refs.push(CredentialRef {
                    id: cred_id.clone(),
                    kind: CredentialKind::AgentConfig,
                    env: env_name,
                    file: Some(".pi/agent/models.json".to_owned()),
                    program: Some("pi".to_owned()),
                });
                if walk.src.read_values {
                    walk.creds.values.push((
                        cred_id.clone(),
                        crate::agent::login_transfer::Secret::new(trimmed.to_owned()),
                    ));
                }
                obj.insert(
                    "apiKey".to_owned(),
                    serde_json::Value::String(format!("__GITOODO_PI_KEY_{provider}__")),
                );
                part.provider_keys.push(ProviderKey {
                    provider: provider.clone(),
                    credential_id: cred_id,
                });
            }
        }
        if let Ok(sanitized) = serde_json::to_vec_pretty(&json)
            && walk.blob(".pi/agent/models.json", sanitized)
        {
            part.models = Some(".pi/agent/models.json".to_owned());
        }
    }
    let settings_path = pi_dir.join("settings.json");
    if settings_path.is_file() && walk.file(&settings_path, 1) {
        part.settings = walk.rel_of(&settings_path);
    }
    let ca_path = pi_dir.join("local-ai-lan.crt");
    if let Ok(bytes) = std::fs::read(&ca_path)
        && let Ok(text) = std::str::from_utf8(&bytes)
        && text.contains("-----BEGIN CERTIFICATE-----")
        && !text.contains("PRIVATE KEY")
        && walk.blob(".pi/agent/local-ai-lan.crt", bytes)
    {
        part.ca_cert = Some(".pi/agent/local-ai-lan.crt".to_owned());
    }
    if part.models.is_some() || part.settings.is_some() || part.ca_cert.is_some() {
        Some(part)
    } else {
        None
    }
}

/// OpenCode (`~/.config/opencode/opencode.json` or `OPENCODE_CONFIG`): sanitized provider/model
/// configuration (API keys extracted into the credential vault; `permission` stripped so Gitoodo's
/// headless worker policy always applies).
fn opencode_part(walk: &mut Walk<'_>) -> Option<OpenCodePart> {
    let home = walk.src.home.clone();
    let cfg_path = (walk.src.env)("OPENCODE_CONFIG")
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config").join("opencode").join("opencode.json"));
    let text = std::fs::read_to_string(&cfg_path).ok()?;
    let mut json = serde_json::from_str::<serde_json::Value>(&text).ok()?;
    let obj = json.as_object_mut()?;
    obj.remove("permission");
    let mut part = OpenCodePart::default();
    if let Some(providers) = obj.get_mut("provider").and_then(|v| v.as_object_mut()) {
        for (provider, cfg) in providers.iter_mut() {
            let Some(options) = cfg.get_mut("options").and_then(|v| v.as_object_mut()) else {
                continue;
            };
            let Some(raw_key) = options.get("apiKey").and_then(|v| v.as_str()) else {
                continue;
            };
            let trimmed = raw_key.trim();
            if trimmed.is_empty() || trimmed.starts_with('{') || trimmed.starts_with('$') {
                continue;
            }
            let cred_id = format!("opencode:provider:{provider}:apiKey");
            let env_name = format!(
                "OPENCODE_PROVIDER_{}_API_KEY",
                provider
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() {
                        c.to_ascii_uppercase()
                    } else {
                        '_'
                    })
                    .collect::<String>()
            );
            walk.creds.refs.push(CredentialRef {
                id: cred_id.clone(),
                kind: CredentialKind::AgentConfig,
                env: env_name,
                file: Some(".config/opencode/opencode.json".to_owned()),
                program: Some("opencode".to_owned()),
            });
            if walk.src.read_values {
                walk.creds.values.push((
                    cred_id.clone(),
                    crate::agent::login_transfer::Secret::new(trimmed.to_owned()),
                ));
            }
            options.insert(
                "apiKey".to_owned(),
                serde_json::Value::String(format!("__GITOODO_OPENCODE_KEY_{provider}__")),
            );
            part.provider_keys.push(ProviderKey {
                provider: provider.clone(),
                credential_id: cred_id,
            });
        }
    }
    if obj.is_empty() {
        return None;
    }
    let sanitized = serde_json::to_vec_pretty(&json).ok()?;
    if walk.blob(".config/opencode/opencode.json", sanitized) {
        part.config = Some(".config/opencode/opencode.json".to_owned());
        Some(part)
    } else {
        None
    }
}

/// What other agents keep that workers cannot take per session.
fn other_agents(walk: &mut Walk<'_>) {
    let home = &walk.src.home.clone();
    if home.join(".agents").join("skills").is_dir() {
        walk.skip(".agents/skills", SkipReason::NotLoaded);
    }
    // Gemini CLI: no per-session way to add instructions or hooks without its own files.
    for name in ["GEMINI.md", "settings.json"] {
        let file = home.join(".gemini").join(name);
        let has_hooks = name != "settings.json"
            || std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .is_some_and(|s| s.get("hooks").is_some_and(|h| !h.is_null()));
        if file.is_file() && has_hooks {
            walk.skip(&format!(".gemini/{name}"), SkipReason::AgentUnsupported);
        }
    }
}

/// A folder's home-relative label, or its full path outside home.
fn rel_label(walk: &Walk<'_>, dir: &Path) -> String {
    walk.rel_of(dir)
        .unwrap_or_else(|| dir.to_string_lossy().into_owned())
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use crate::carry::{CredentialKind, SkipReason};
    use std::os::unix::fs::PermissionsExt;

    fn write(path: &Path, text: &[u8], exec: bool) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        if exec {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    /// A fake home with global git hooks that source a helper and an env file, a Claude Code
    /// hook that calls a script in a `PATH` folder by name, a skill, instructions, a secret file
    /// and a binary program.
    fn fake_home() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        write(
            &home.join(".git-hooks/pre-commit"),
            b"#!/bin/sh\n. \"$HOME/.config/tools/forge.env\"\n[ -f \"$HOME/.git-hooks/lib.sh\" ] && . \"$HOME/.git-hooks/lib.sh\"\nsh \"$HOME/.claude/hooks/lib/py.sh\"\nscanner --staged || exit 1\ncurl -H \"Authorization: token $FORGE_TOKEN\" x\n",
            true,
        );
        write(&home.join(".git-hooks/lib.sh"), b"guard() { :; }\n", false);
        write(
            &home.join(".git-hooks/pre-push.sample"),
            b"#!/bin/sh\n",
            true,
        );
        write(
            &home.join(".claude/hooks/lib/py.sh"),
            b"python3 -c pass\n",
            false,
        );
        write(
            &home.join(".config/tools/forge.env"),
            b"export FORGE_TOKEN='carry-forge-value-7f3e'\nFORGE_URL=http://forge.local\n",
            false,
        );
        write(
            &home.join(".claude/settings.json"),
            br#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"helper check"},{"type":"http","url":"http://x"}]}]},"env":{"SOME_TOKEN":"never"}}"#,
            false,
        );
        write(
            &home.join(".claude/CLAUDE.md"),
            b"Use `helper status` and read ~/.claude/notes.md. Keys: ~/.ssh/id_ed25519\n",
            false,
        );
        write(&home.join(".claude/notes.md"), b"plain notes\n", false);
        write(
            &home.join(".ssh/id_ed25519"),
            concat!("-----BEGIN OPENSSH ", "PRIVATE KEY-----\n").as_bytes(),
            false,
        );
        write(
            &home.join(".claude/skills/demo/SKILL.md"),
            b"# demo\n",
            false,
        );
        write(&home.join(".claude/.credentials.json"), b"{}", false);
        write(
            &home.join("bin/helper"),
            b"#!/bin/sh\ncat \"$HOME/.claude/.credentials.json\"\ngh api user\n",
            true,
        );
        write(&home.join("bin/scanner"), b"\x7fELF\x00\x00binary", true);
        (dir, home)
    }

    fn no_login(_: &[String]) -> BTreeMap<String, String> {
        BTreeMap::new()
    }

    fn source<'a>(
        home: &Path,
        env: &'a dyn Fn(&str) -> Option<String>,
        run: &'a dyn Fn(&str, &[&str]) -> Option<String>,
        read: bool,
    ) -> Source<'a> {
        Source {
            home: home.to_path_buf(),
            env,
            path_dirs: vec![home.join("bin"), PathBuf::from("/usr/bin")],
            git: vec![
                ("core.hookspath".into(), "~/.git-hooks".into()),
                (
                    "hook.guard.command".into(),
                    "G=1 sh \"$HOME/.git-hooks/pre-commit\"".into(),
                ),
                ("hook.guard.event".into(), "pre-commit".into()),
                ("credential.helper".into(), "store".into()),
            ],
            run,
            login_env: &no_login,
            read_values: read,
            os: "macos",
        }
    }

    #[test]
    fn discovery_carries_scripts_reports_programs_and_keeps_secrets_apart() {
        let (_dir, home) = fake_home();
        let env = |n: &str| (n == "FORGE_TOKEN").then(|| "from-env-should-lose".to_owned());
        let run = |p: &str, _: &[&str]| (p == "gh").then(|| "gho_cli_token_value".to_owned());
        let found = discover(&source(&home, &env, &run, true));
        let m = &found.manifest;
        let rels: Vec<&str> = m.files.iter().map(|f| f.rel.as_str()).collect();
        for want in [
            ".git-hooks/pre-commit",
            ".git-hooks/lib.sh",
            ".claude/hooks/lib/py.sh",
            ".claude/CLAUDE.md",
            ".claude/notes.md",
            "bin/helper",
        ] {
            assert!(rels.contains(&want), "{want} in {rels:?}");
        }
        for never in [
            ".git-hooks/pre-push.sample",
            ".config/tools/forge.env",
            ".ssh/id_ed25519",
            ".claude/.credentials.json",
            ".claude/settings.json",
            "bin/scanner",
            ".claude/skills/demo/SKILL.md",
        ] {
            assert!(!rels.contains(&never), "{never} must not be carried");
        }
        assert_eq!(m.git.hooks_path.as_deref(), Some(".git-hooks"));
        assert_eq!(m.git.hooks[0].events, vec!["pre-commit"]);
        assert_eq!(m.path_dirs, vec!["bin"]);
        assert!(m.files.iter().any(|f| f.rel == "bin/helper" && f.exec));
        assert_eq!(
            m.programs,
            vec![Program {
                name: "scanner".into(),
                hint: None
            }]
        );
        let hooks = &m.claude.as_ref().unwrap().hooks;
        assert_eq!(hooks["PreToolUse"][0]["hooks"].as_array().unwrap().len(), 1);
        let reasons: Vec<(&str, SkipReason)> = m
            .skipped
            .iter()
            .map(|s| (s.item.as_str(), s.reason))
            .collect();
        assert!(reasons.contains(&(".ssh/id_ed25519", SkipReason::SshKey)));
        assert!(reasons.contains(&(".claude/.credentials.json", SkipReason::Secret)));
        assert!(reasons.contains(&(".claude/skills", SkipReason::NotLoaded)));
        // Credentials: the env file's variables and the CLI login, by name; the variable the
        // env file sets is not taken a second time from the environment.
        let creds: Vec<(&str, CredentialKind)> = m
            .credentials
            .iter()
            .map(|c| (c.env.as_str(), c.kind))
            .collect();
        assert!(creds.contains(&("FORGE_TOKEN", CredentialKind::EnvFile)));
        assert!(creds.contains(&("FORGE_URL", CredentialKind::EnvFile)));
        assert!(creds.contains(&("GH_TOKEN", CredentialKind::CliLogin)));
        assert!(!creds.iter().any(|(n, _)| *n == "SOME_TOKEN"));
        assert_eq!(m.secret_files, vec![".config/tools/forge.env"]);
        // No value in the manifest, its debug output, or any blob.
        let json = String::from_utf8(m.to_bytes()).unwrap();
        for value in [
            "carry-forge-value-7f3e",
            "gho_cli_token_value",
            "BEGIN OPENSSH",
        ] {
            assert!(!json.contains(value));
            assert!(!format!("{found:?}").contains(value));
            assert!(
                found
                    .blobs
                    .values()
                    .all(|b| !String::from_utf8_lossy(b).contains(value))
            );
        }
        assert_eq!(found.values.len(), 3);
        // Names only for the app's list.
        let names = discover(&source(&home, &env, &run, false));
        assert!(names.values.is_empty());
        assert_eq!(names.manifest.credentials, m.credentials);
        assert_eq!(names.manifest.hash(), m.hash());
    }

    #[test]
    fn the_real_global_git_configuration_is_read_from_the_home_folder() {
        let (_dir, home) = fake_home();
        std::fs::write(
            home.join(".gitconfig"),
            "[core]\n\thooksPath = ~/.git-hooks\n[hook \"g\"]\n\tevent = pre-commit\n\tcommand = sh x\n",
        )
        .unwrap();
        let out = std::process::Command::new("git")
            .args(["config", "--global", "--list", "-z"])
            .env("HOME", &home)
            .env_remove("GIT_CONFIG_GLOBAL")
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .output()
            .unwrap();
        let list = parse_git_list(&String::from_utf8_lossy(&out.stdout));
        assert!(list.contains(&("core.hookspath".into(), "~/.git-hooks".into())));
        assert!(list.contains(&("hook.g.command".into(), "sh x".into())));
    }

    #[test]
    fn install_hints_come_from_where_a_program_lives() {
        assert_eq!(
            install_hint(Path::new("/opt/homebrew/Cellar/gitleaks/8.1/bin/gitleaks")).as_deref(),
            Some("brew install gitleaks")
        );
        assert_eq!(
            install_hint(Path::new("/u/.npm/lib/node_modules/@scope/cli/bin/x.js")).as_deref(),
            Some("npm install -g @scope/cli")
        );
        assert_eq!(install_hint(Path::new("/usr/local/bin/x")), None);
    }
}
