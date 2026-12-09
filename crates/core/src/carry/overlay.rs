//! The worker machine's side: the carried setup of one source computer under
//! `<state>/carried/<source>/`, and what applies it to Gitoodo's workers there, and only to them.
//!
//! - `blobs/<sha>`: file contents as received ([`Root::receive`]).
//! - `home/<rel>`: the files, rewritten to this machine's paths ([`rewrite`]) on
//!   [`Root::commit`]; a hook whose interpreter is missing here is left out and reported.
//! - `gitconfig`: the global git configuration of Gitoodo's workers here (`GIT_CONFIG_GLOBAL`).
//!   It includes this machine's own global files first, so everything of the machine stays; the
//!   carried `core.hooksPath`, config hooks and `init.templateDir` follow only where the machine
//!   has none that works (or where the user chose that the carried setup wins). A repository's
//!   own `core.hooksPath` (local config) still wins over both, as it does on the source.
//! - `plan.json`: the rest of the overlay ([`Plan`]): `PATH` folders, Claude Code's carried hooks
//!   (merged into the worker's `--settings`) and instructions (`--append-system-prompt-file`),
//!   Codex's instructions (`-c developer_instructions=…`).
//! - `applied.json`: the manifest hash, what is not used here and the programs missing here.
//!
//! The machine's own configuration, dotfiles and agent settings are never written. Credential
//! values stay in [`super::vault`]; a worker gets them as variables and, for a sourced env file,
//! as a file in a private folder of its own ([`WorkerSecrets`]) that goes when the worker ends.

use super::{
    CredentialKind, Manifest, SECRETS_ENV, SkipReason, Skipped, TargetReport, refs, safe_rel,
    sha256_hex,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Folder of all carried setups below the state folder.
pub const DIR: &str = "carried";

/// Folder of a carried setup with `python`/`python3` stand-ins that run the `py` launcher, for
/// a Windows machine without a real Python of that name.
pub const PY_SHIMS: &str = "shims";

/// What a Windows machine without Python needs, as the list of missing programs names it.
const PYTHON_NEED: &str = "Python 3";

/// Whether `program` is a plain `python` or `python3`, which a shim in [`PY_SHIMS`] stands in
/// for; a path such as `/usr/bin/python3` is looked up by Git for Windows itself.
fn py_shim_name(program: &str) -> bool {
    let program = program.trim_matches(|c| c == '"' || c == '\'');
    let name = program.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    name == "python" || name == "python3"
}

/// This machine as the overlay sees it.
pub struct Target<'a> {
    pub home: PathBuf,
    pub os: &'a str,
    /// Where programs are looked up: `PATH`, the login shell's folders and, on Windows, the
    /// folders of Git for Windows (`usr/bin`, `bin`), whose shell runs the hooks.
    pub dirs: Vec<PathBuf>,
    /// This machine's own global git configuration ([`super::discover::read_git_global`]).
    pub own_git: Vec<(String, String)>,
    pub env: &'a dyn Fn(&str) -> Option<String>,
}

/// Folders of Git for Windows next to `git --exec-path` (`…/mingw64/libexec/git-core`): its
/// `usr/bin` and `bin`, where `sh`, `bash`, `perl` and the core tools are.
#[must_use]
pub fn git_for_windows_dirs(exec_path: &Path) -> Vec<PathBuf> {
    let Some(root) = exec_path.ancestors().nth(3) else {
        return Vec::new();
    };
    ["usr/bin", "bin"]
        .iter()
        .map(|d| root.join(d))
        .filter(|d| d.is_dir())
        .collect()
}

impl<'a> Target<'a> {
    /// This machine from its real environment.
    #[must_use]
    pub fn from_env(env: &'a dyn Fn(&str) -> Option<String>) -> Option<Self> {
        let home = crate::agent::detect::home_dir()?;
        let mut dirs = crate::agent::detect::process_path_dirs();
        for dir in crate::agent::detect::login_dirs() {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        if cfg!(windows)
            && let Some(exec) = super::discover::git_value(&["--exec-path"])
        {
            dirs.extend(git_for_windows_dirs(Path::new(&exec)));
        }
        Some(Self {
            home,
            os: std::env::consts::OS,
            dirs,
            own_git: super::discover::read_git_global(),
            env,
        })
    }

    fn windows(&self) -> bool {
        self.os == "windows"
    }

    /// Whether `program` (a name, or a path as in a `#!` line) runs here. On Windows, a plain
    /// `python`/`python3` without a real installation runs through the `py` launcher (the
    /// carried setup puts [`PY_SHIMS`] in front of `PATH` for it).
    #[must_use]
    pub fn runs(&self, program: &str) -> bool {
        self.found(program) || self.python_via_py(program)
    }

    /// Whether `program` is installed here, the Windows placeholders not counted.
    fn found(&self, program: &str) -> bool {
        let program = program.trim_matches(|c| c == '"' || c == '\'');
        let path = Path::new(program);
        // Absolute as the target sees it: on Windows only `C:\…` or `\\…`, so a `#!` line's
        // `/usr/bin/python3` is looked up by name, whatever the testing host has there.
        let absolute = if self.windows() {
            let b = program.as_bytes();
            program.starts_with("\\\\")
                || (b.len() > 2
                    && b[0].is_ascii_alphabetic()
                    && b[1] == b':'
                    && matches!(b[2], b'\\' | b'/'))
        } else {
            path.is_absolute()
        };
        if absolute && path.is_file() && !self.placeholder(path) {
            return true;
        }
        if !self.windows() && program.contains('/') {
            return false;
        }
        // Windows: `/bin/sh`, `/usr/bin/python3` and `C:\…\x.exe` by their name.
        let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
        let exts: &[&str] = if self.windows() {
            &["", ".exe", ".cmd", ".bat"]
        } else {
            &[""]
        };
        self.dirs.iter().any(|d| {
            exts.iter().any(|e| {
                let file = d.join(format!("{name}{e}"));
                file.is_file() && !self.placeholder(&file)
            })
        })
    }

    /// Whether `file` is one of Windows' `python*.exe` placeholders in
    /// `%LOCALAPPDATA%\Microsoft\WindowsApps`, which only offer to install Python from the
    /// store: there without the store's real Python package next to them.
    fn placeholder(&self, file: &Path) -> bool {
        if !self.windows() {
            return false;
        }
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let Some(dir) = file.parent() else {
            return false;
        };
        let in_apps = dir
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase()
            .trim_end_matches('/')
            .ends_with("microsoft/windowsapps");
        if !(in_apps && name.starts_with("python")) {
            return false;
        }
        let installed = std::fs::read_dir(dir).is_ok_and(|entries| {
            entries.flatten().any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("PythonSoftwareFoundation.Python.")
                    && e.path().is_dir()
            })
        });
        !installed
    }

    /// Whether `program` is a plain `python`/`python3` that is missing here but runs as
    /// `py -3` (Windows only).
    fn python_via_py(&self, program: &str) -> bool {
        self.windows() && py_shim_name(program) && !self.found(program) && self.found("py")
    }

    /// The name of what `program` needs here, for the list of what is missing: Python on
    /// Windows by what to install, everything else as written.
    fn need(&self, program: &str) -> String {
        let name = program
            .trim_matches(|c| c == '"' || c == '\'')
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program)
            .to_ascii_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        if self.windows() && (name == "python" || name == "python3") {
            PYTHON_NEED.to_owned()
        } else {
            program.to_owned()
        }
    }

    fn get(&self, key: &str) -> Option<String> {
        self.own_git
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }

    fn expand(&self, value: &str) -> PathBuf {
        for prefix in ["~/", "$HOME/", "${HOME}/", "~\\"] {
            if let Some(rest) = value.strip_prefix(prefix) {
                return self.home.join(rest);
            }
        }
        PathBuf::from(value)
    }

    /// Whether this machine's own `core.hooksPath` is set and holds a hook.
    fn own_hooks_path(&self) -> bool {
        let Some(dir) = self.get("core.hookspath") else {
            return false;
        };
        std::fs::read_dir(self.expand(&dir)).is_ok_and(|mut entries| {
            entries.any(|e| {
                e.ok().is_some_and(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    !name.ends_with(".sample") && e.path().is_file()
                })
            })
        })
    }

    /// Whether this machine's own config hook `name` exists and can run: its first program runs
    /// and every home path it names exists.
    fn own_config_hook(&self, name: &str) -> Option<bool> {
        let command = self.get(&format!("hook.{name}.command"))?;
        let home = self.home.to_string_lossy().into_owned();
        let paths_ok = refs::home_paths(&command, &home)
            .iter()
            .all(|rel| self.home.join(rel).exists());
        let program_ok = refs::command_program(&command).is_none_or(|p| self.runs(&p));
        Some(paths_ok && program_ok)
    }

    fn agent_dir(&self, var: &str, default: &str) -> PathBuf {
        (self.env)(var)
            .filter(|d| !d.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.home.join(default))
    }
}

/// The overlay of one source computer, as `plan.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The generated global git configuration (`GIT_CONFIG_GLOBAL`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_config: Option<PathBuf>,
    /// Folders put in front of the workers' `PATH`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<PathBuf>,
    /// Claude Code: hooks merged into the worker's `--settings` (rewritten to this machine).
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub claude_hooks: serde_json::Value,
    /// Claude Code: the carried instructions file (`--append-system-prompt-file`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_instructions: Option<PathBuf>,
    /// Codex: the carried instructions (`-c developer_instructions=…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_instructions: Option<String>,
    /// Pi: carried `models.json` template, `settings.json`, CA cert and vault provider keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pi: Option<PiPlan>,
    /// OpenCode: carried `opencode.json` template and vault provider keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opencode: Option<OpenCodePlan>,
    /// Credentials by variable: `(id, variable, kind)`; values come from the vault per worker.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<PlannedCredential>,
    /// The carried setup wins over the machine's own (also for credential variables).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prefer: bool,
    /// The carried home folder here (`home/`), where env files named by texts other than shell
    /// texts are written while a worker runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<PathBuf>,
    /// The env files (home-relative) that a carried text other than a shell text names: a
    /// Python, Node or PowerShell script reads them at their place in [`Plan::home`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_env_files: Vec<String>,
}

/// Pi's carried files materialized into a private per-worker `PI_CODING_AGENT_DIR`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PiPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_cert: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provider_keys: Vec<super::ProviderKey>,
}

/// OpenCode's carried configuration merged under Gitoodo's `OPENCODE_CONFIG_CONTENT`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCodePlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provider_keys: Vec<super::ProviderKey>,
}

/// A credential a worker gets: the vault id, the variable and, for an env file, the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedCredential {
    pub id: String,
    pub env: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// What [`Root::commit`] decided, as `applied.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub hash: String,
    #[serde(default)]
    pub prefer: bool,
    #[serde(default)]
    pub skipped: Vec<Skipped>,
    #[serde(default)]
    pub missing: Vec<String>,
}

/// Quotes a path for a shell line when it has a space and is not inside quotes already.
fn quoted(text: &str, at: usize, value: &str) -> String {
    if !value.contains(' ') {
        return value.to_owned();
    }
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let (mut double, mut single) = (false, false);
    for c in text[line_start..at].chars() {
        match c {
            '"' if !single => double = !double,
            '\'' if !double => single = !single,
            _ => {}
        }
    }
    if double || single {
        value.to_owned()
    } else {
        format!("\"{value}\"")
    }
}

/// Rewrites the references to carried files in a shell text (a hook command, a shell script)
/// to the carried tree at `root` (this machine's `home/` of the source, written with `/` on
/// Windows too): `$HOME/x`, `${HOME}/x`, `~/x` and the source's absolute home, when `x` is
/// carried or lies in a carried folder. An env file the text names points at the worker's
/// private folder (`${GITOODO_CARRIED_SECRETS}`), which only a shell expands. Everything else
/// (the machine's own files, programs) stays as written.
#[must_use]
pub fn rewrite(text: &str, manifest: &Manifest, root: &str) -> String {
    rewrite_as(text, manifest, root, true, &mut BTreeSet::new())
}

/// The shells whose scripts get the env file through `${GITOODO_CARRIED_SECRETS}`.
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "dash", "ksh", "mksh", "ash"];

/// Whether the carried file `rel` is a shell text: its `#!` line names a shell or, without one,
/// it has a shell extension or none (a git hook, a sourced library). Python, Node, PowerShell
/// and other languages, and Markdown, read no `${…}` in a path.
#[must_use]
pub fn shell_text(rel: &str, text: &str) -> bool {
    if let Some(interp) = refs::interpreter(text) {
        let name = interp.rsplit(['/', '\\']).next().unwrap_or(&interp);
        let name = name.strip_suffix(".exe").unwrap_or(name);
        return SHELLS.contains(&name);
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    match name.trim_start_matches('.').rsplit_once('.') {
        None => true,
        Some((_, ext)) => {
            let ext = ext.to_ascii_lowercase();
            SHELLS.contains(&ext.as_str())
        }
    }
}

/// [`rewrite`] for any text: a text that is no shell text gets an env file it names at its
/// place in the carried tree (`root/<rel>`), where it is while a worker runs
/// ([`worker_secrets`]); those env files go into `shared`.
fn rewrite_as(
    text: &str,
    manifest: &Manifest,
    root: &str,
    shell: bool,
    shared: &mut BTreeSet<String>,
) -> String {
    let files: BTreeSet<&str> = manifest.files.iter().map(|f| f.rel.as_str()).collect();
    let carried = |rel: &str| {
        files.contains(rel)
            || manifest
                .dirs
                .iter()
                .chain(&manifest.path_dirs)
                .any(|d| rel == d || rel.starts_with(&format!("{d}/")))
    };
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for r in refs::home_refs(text, &manifest.source_home) {
        if r.start < last {
            continue;
        }
        let secret = manifest.secret_files.contains(&r.rel);
        let replacement = if secret && shell {
            format!("${{{SECRETS_ENV}}}/{}", r.rel)
        } else if secret || carried(&r.rel) {
            if secret {
                shared.insert(r.rel.clone());
            }
            quoted(
                text,
                r.start,
                &format!("{}/{}", root.trim_end_matches('/'), r.rel),
            )
        } else {
            continue;
        };
        out.push_str(&text[last..r.start]);
        out.push_str(&replacement);
        last = r.end;
    }
    out.push_str(&text[last..]);
    out
}

/// A value for a git configuration file, quoted.
fn git_quote(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

/// The carried setup of one source computer on this machine.
#[derive(Debug, Clone)]
pub struct Root {
    pub dir: PathBuf,
}

fn hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

impl Root {
    /// The carried setup of `source` (main host id) in `state_dir`.
    #[must_use]
    pub fn new(state_dir: &Path, source: &str) -> Self {
        Self {
            dir: state_dir.join(DIR).join(super::source_dir_name(source)),
        }
    }

    fn blobs(&self) -> PathBuf {
        self.dir.join("blobs")
    }

    /// The carried home folder of the source on this machine.
    #[must_use]
    pub fn home(&self) -> PathBuf {
        self.dir.join("home")
    }

    /// The index of held credentials.
    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.dir.join("credentials.json")
    }

    /// The hashes of the file contents held here.
    #[must_use]
    pub fn held_blobs(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.blobs()) else {
            return Vec::new();
        };
        let mut out: Vec<String> = entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| hex64(n))
            .collect();
        out.sort();
        out
    }

    /// Takes one part of a file content. Parts arrive in order; `offset` 0 starts over. With
    /// `last` the content is checked against `sha256` and kept.
    ///
    /// # Errors
    /// A part out of order, too much data, a damaged content or a write error.
    pub fn receive(
        &self,
        sha256: &str,
        offset: u64,
        data: &[u8],
        last: bool,
    ) -> Result<(), String> {
        use std::io::Write as _;
        if !hex64(sha256) {
            return Err("invalid content hash".into());
        }
        std::fs::create_dir_all(self.blobs()).map_err(|e| e.to_string())?;
        let part = self.blobs().join(format!("{sha256}.part"));
        let have = std::fs::metadata(&part).map_or(0, |m| m.len());
        if offset == 0 {
            let _ = std::fs::remove_file(&part);
        } else if offset != have {
            let _ = std::fs::remove_file(&part);
            return Err("a part of the carried setup arrived out of order".into());
        }
        if offset + data.len() as u64 > super::MAX_TOTAL {
            let _ = std::fs::remove_file(&part);
            return Err("the carried setup is too large".into());
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .map_err(|e| e.to_string())?;
        file.write_all(data).map_err(|e| e.to_string())?;
        drop(file);
        if last {
            let content = std::fs::read(&part).map_err(|e| e.to_string())?;
            if sha256_hex(&content) != sha256 {
                let _ = std::fs::remove_file(&part);
                return Err("a file of the carried setup arrived damaged".into());
            }
            std::fs::rename(&part, self.blobs().join(sha256)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The manifest last applied here.
    #[must_use]
    pub fn manifest(&self) -> Option<Manifest> {
        read_json(&self.dir.join("manifest.json"))
    }

    /// The overlay for workers; `None` before the first commit.
    #[must_use]
    pub fn plan(&self) -> Option<Plan> {
        read_json(&self.dir.join("plan.json"))
    }

    /// What this machine reports for this source (no identity, no values).
    #[must_use]
    pub fn report(&self) -> TargetReport {
        let applied: Option<Applied> = read_json(&self.dir.join("applied.json"));
        let index = super::vault::Index::load(&self.index_path());
        let applied = applied.unwrap_or_default();
        TargetReport {
            hash: (!applied.hash.is_empty()).then_some(applied.hash),
            prefer: applied.prefer,
            blobs: self.held_blobs(),
            credentials: index.held,
            skipped: applied.skipped,
            missing: applied.missing,
            store: index.store,
            identity: Vec::new(),
        }
    }

    /// Applies the manifest received as content `manifest_sha`: rebuilds `home/` from the held
    /// contents (files gone from the manifest go with it), writes `gitconfig`, `plan.json` and
    /// `applied.json`, and drops contents no longer used. `prefer` lets the carried setup win
    /// over this machine's own.
    ///
    /// # Errors
    /// The manifest or a file content is missing or damaged, or a write failed.
    pub fn commit(
        &self,
        manifest_sha: &str,
        target: &Target<'_>,
        prefer: bool,
    ) -> Result<Applied, String> {
        if !hex64(manifest_sha) {
            return Err("invalid content hash".into());
        }
        let bytes = std::fs::read(self.blobs().join(manifest_sha))
            .map_err(|_| "the carried setup's list is missing".to_owned())?;
        let manifest: Manifest = serde_json::from_slice(&bytes)
            .map_err(|_| "the carried setup's list is damaged".to_owned())?;
        let paths_ok = manifest
            .files
            .iter()
            .map(|f| f.rel.as_str())
            .chain(manifest.dirs.iter().map(String::as_str))
            .chain(manifest.path_dirs.iter().map(String::as_str))
            .chain(manifest.secret_files.iter().map(String::as_str))
            .all(safe_rel)
            && manifest.files.iter().all(|f| hex64(&f.sha256));
        if !paths_ok {
            return Err("the carried setup names a path outside its folder".into());
        }
        if let Some(f) = manifest
            .files
            .iter()
            .find(|f| !self.blobs().join(&f.sha256).is_file())
        {
            return Err(format!("the content of {} is missing", f.rel));
        }
        let (plan, applied) = self.build(&manifest, manifest_sha, target, prefer)?;
        write_json(&self.dir.join("manifest.json"), &manifest)?;
        write_json(&self.dir.join("plan.json"), &plan)?;
        write_json(&self.dir.join("applied.json"), &applied)?;
        // The applied manifest stays too: a repeated commit (another choice of what wins) needs it.
        let used: BTreeSet<&str> = manifest
            .files
            .iter()
            .map(|f| f.sha256.as_str())
            .chain([manifest_sha])
            .collect();
        for sha in self.held_blobs() {
            if !used.contains(sha.as_str()) {
                let _ = std::fs::remove_file(self.blobs().join(sha));
            }
        }
        Ok(applied)
    }

    fn build(
        &self,
        manifest: &Manifest,
        hash: &str,
        target: &Target<'_>,
        prefer: bool,
    ) -> Result<(Plan, Applied), String> {
        let root_text = {
            let text = self.home().to_string_lossy().into_owned();
            if target.windows() {
                text.replace('\\', "/")
            } else {
                text
            }
        };
        let mut skipped: Vec<Skipped> = Vec::new();
        let shared = self.write_tree(manifest, target, &root_text, &mut skipped)?;
        let home = self.home();
        let mut plan = Plan {
            prefer,
            home: Some(home.clone()),
            shared_env_files: shared.into_iter().collect(),
            ..Plan::default()
        };
        let git_used_config = git_config(manifest, target, &root_text, prefer, &mut skipped);
        let config_path = self.dir.join("gitconfig");
        if let Some(config) = git_used_config {
            std::fs::write(&config_path, config).map_err(|e| e.to_string())?;
            plan.git_config = Some(config_path);
        } else {
            let _ = std::fs::remove_file(&config_path);
        }
        plan.path = manifest.path_dirs.iter().map(|d| home.join(d)).collect();
        if let Some(shims) = self.py_shims(target)? {
            plan.path.insert(0, shims);
        }
        agent_plan(&mut plan, manifest, target, &home, &root_text, &mut skipped);
        plan.credentials = manifest
            .credentials
            .iter()
            .filter(|c| c.kind != CredentialKind::AgentConfig)
            .map(|c| PlannedCredential {
                id: c.id.clone(),
                env: c.env.clone(),
                file: (c.kind == CredentialKind::EnvFile)
                    .then(|| c.file.clone())
                    .flatten(),
            })
            .collect();
        let missing = manifest
            .programs
            .iter()
            .filter(|p| !target.runs(&p.name))
            .map(|p| target.need(&p.name))
            .collect::<BTreeSet<String>>()
            .into_iter()
            .collect();
        skipped.sort();
        skipped.dedup();
        Ok((
            plan,
            Applied {
                hash: hash.to_owned(),
                prefer,
                skipped,
                missing,
            },
        ))
    }

    /// The folder of `python`/`python3` stand-ins running `py -3`, written when this machine
    /// lacks a real Python of either name but has the launcher; removed otherwise.
    fn py_shims(&self, target: &Target<'_>) -> Result<Option<PathBuf>, String> {
        let dir = self.dir.join(PY_SHIMS);
        let names: Vec<&str> = ["python", "python3"]
            .into_iter()
            .filter(|n| target.python_via_py(n))
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        if names.is_empty() {
            return Ok(None);
        }
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for name in names {
            // Git for Windows' shell finds the one without extension, `cmd` the `.cmd`.
            std::fs::write(dir.join(name), "#!/bin/sh\nexec py -3 \"$@\"\n")
                .map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("{name}.cmd")), "@py -3 %*\r\n")
                .map_err(|e| e.to_string())?;
        }
        Ok(Some(dir))
    }

    /// Builds `home/` anew from the blobs, rewritten for this machine; a hook whose
    /// interpreter is missing here is left out. Gives the env files that texts other than shell
    /// texts name; the ones running workers hold stay in the new tree.
    fn write_tree(
        &self,
        manifest: &Manifest,
        target: &Target<'_>,
        root_text: &str,
        skipped: &mut Vec<Skipped>,
    ) -> Result<BTreeSet<String>, String> {
        let mut shared = BTreeSet::new();
        // The hook folders: a hook there whose interpreter is missing is left out.
        let hook_dirs: Vec<String> = manifest
            .git
            .hooks_path
            .iter()
            .cloned()
            .chain(
                manifest
                    .git
                    .template_dir
                    .iter()
                    .map(|t| format!("{t}/hooks")),
            )
            .collect();
        let staged = self.dir.join("home.new");
        let _ = std::fs::remove_dir_all(&staged);
        std::fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
        for file in &manifest.files {
            let content =
                std::fs::read(self.blobs().join(&file.sha256)).map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&content);
            if let Some(interp) = refs::interpreter(&text)
                && !target.runs(&interp)
            {
                let hook = hook_dirs
                    .iter()
                    .any(|d| file.rel.starts_with(&format!("{d}/")));
                skip(
                    skipped,
                    &file.rel,
                    SkipReason::Interpreter,
                    Some(target.need(&interp)),
                );
                if hook {
                    continue;
                }
            }
            let shell = shell_text(&file.rel, &text);
            let out = rewrite_as(&text, manifest, root_text, shell, &mut shared);
            let path = staged.join(&file.rel);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, out.as_bytes()).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = if file.exec { 0o755 } else { 0o644 };
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
            }
        }
        for dir in &manifest.dirs {
            let _ = std::fs::create_dir_all(staged.join(dir));
        }
        let home = self.home();
        // A running worker's env files stay where its scripts read them.
        let held = shared_env::lock();
        for rel in shared_env::held(&held, &home) {
            if let Ok(bytes) = std::fs::read(home.join(&rel)).map(zeroize::Zeroizing::new) {
                let path = staged.join(&rel);
                let parent = path.parent().unwrap_or(&staged).to_path_buf();
                crate::agent::claude_store::write_private_file(&parent, &path, &bytes)?;
            }
        }
        let old = self.dir.join("home.old");
        let _ = std::fs::remove_dir_all(&old);
        if home.exists() && std::fs::rename(&home, &old).is_err() {
            std::fs::remove_dir_all(&home).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&staged, &home).map_err(|e| e.to_string())?;
        drop(held);
        let _ = std::fs::remove_dir_all(&old);
        Ok(shared)
    }

    /// Removes everything carried from this source, the credentials included.
    pub fn drop_all(&self, vault: &super::vault::Vault) {
        let mut index = super::vault::Index::load(&self.index_path());
        let _ = index.apply(vault, &[], &[], true);
        vault.forget_file();
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    /// Takes credentials into `vault` and records them here.
    ///
    /// # Errors
    /// A credential could not be stored; the text names no value.
    pub fn credentials(
        &self,
        vault: &super::vault::Vault,
        grants: &[super::CredentialGrant],
        revoke: &[String],
    ) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let mut index = super::vault::Index::load(&self.index_path());
        let result = index.apply(vault, grants, revoke, false);
        index.save(&self.index_path())?;
        result
    }
}

/// Claude Code's carried command hooks, rewritten, without the ones whose program is missing.
fn runnable_hooks(
    hooks: &serde_json::Value,
    manifest: &Manifest,
    root: &str,
    target: &Target<'_>,
    skipped: &mut Vec<Skipped>,
) -> serde_json::Value {
    let Some(events) = hooks.as_object() else {
        return serde_json::Value::Null;
    };
    let mut out = serde_json::Map::new();
    for (event, groups) in events {
        let mut kept = Vec::new();
        for group in groups.as_array().into_iter().flatten() {
            let mut list = Vec::new();
            for hook in group
                .get("hooks")
                .and_then(|h| h.as_array())
                .into_iter()
                .flatten()
            {
                let Some(command) = hook.get("command").and_then(|c| c.as_str()) else {
                    continue;
                };
                let command = rewrite(command, manifest, root);
                let program = refs::command_program(&command);
                let runs = program.as_deref().is_none_or(|p| {
                    target.runs(p) || p.starts_with(root) && Path::new(p).is_file()
                });
                if !runs {
                    skipped.push(Skipped {
                        item: format!("claude hook {event}"),
                        reason: SkipReason::Interpreter,
                        missing: program.map(|p| target.need(&p)),
                    });
                    continue;
                }
                let mut hook = hook.clone();
                hook["command"] = serde_json::Value::String(command);
                list.push(hook);
            }
            if !list.is_empty() {
                let mut group = group.clone();
                group["hooks"] = serde_json::Value::Array(list);
                kept.push(group);
            }
        }
        if !kept.is_empty() {
            out.insert(event.clone(), serde_json::Value::Array(kept));
        }
    }
    if out.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::Value::Object(out)
    }
}

/// Merges carried hooks into a worker's `--settings` JSON: each event's groups are appended to
/// the worker's own (Gitoodo's hooks stay first).
pub fn merge_hooks(settings: &mut serde_json::Value, carried: &serde_json::Value) {
    let Some(carried) = carried.as_object() else {
        return;
    };
    if !settings.is_object() {
        *settings = serde_json::json!({});
    }
    let hooks = settings
        .as_object_mut()
        .map(|s| s.entry("hooks").or_insert_with(|| serde_json::json!({})));
    let Some(hooks) = hooks.and_then(|h| h.as_object_mut()) else {
        return;
    };
    for (event, groups) in carried {
        let list = hooks
            .entry(event.clone())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if let (Some(list), Some(groups)) = (list.as_array_mut(), groups.as_array()) {
            list.extend(groups.iter().cloned());
        }
    }
}

/// A TOML basic string.
fn toml_string(text: &str) -> String {
    // A JSON string is a valid TOML basic string (same escapes).
    serde_json::to_string(text).unwrap_or_default()
}

/// Applies the plan's agent arguments to a worker's command line (`args` without the program):
/// Claude Code gets the carried hooks in its `--settings` and the instructions file; Codex the
/// instructions as `-c developer_instructions=…` ahead of its first `-c`.
pub fn apply_args(plan: &Plan, agent: crate::agent::AgentKind, args: &mut Vec<String>) {
    use crate::agent::AgentKind;
    match agent {
        AgentKind::ClaudeCode => {
            if !plan.claude_hooks.is_null() {
                match args.iter().position(|a| a == "--settings") {
                    Some(at) if at + 1 < args.len() => {
                        let mut settings: serde_json::Value = serde_json::from_str(&args[at + 1])
                            .unwrap_or_else(|_| serde_json::json!({}));
                        merge_hooks(&mut settings, &plan.claude_hooks);
                        args[at + 1] = settings.to_string();
                    }
                    _ => {
                        let mut settings = serde_json::json!({});
                        merge_hooks(&mut settings, &plan.claude_hooks);
                        args.splice(0..0, ["--settings".to_owned(), settings.to_string()]);
                    }
                }
            }
            if let Some(file) = &plan.claude_instructions {
                args.splice(
                    0..0,
                    [
                        "--append-system-prompt-file".to_owned(),
                        file.to_string_lossy().into_owned(),
                    ],
                );
            }
        }
        AgentKind::Codex => {
            if let Some(text) = &plan.codex_instructions {
                let at = args.iter().position(|a| a == "-c").unwrap_or(0);
                args.splice(
                    at..at,
                    [
                        "-c".to_owned(),
                        format!("developer_instructions={}", toml_string(text)),
                    ],
                );
            }
        }
        _ => {}
    }
}

/// The env files in the carried tree that running workers read (`home → rel → workers`): the
/// first worker writes one, the last one to end removes it. Workers all start in this process
/// (the service), and every worker of one source gets the same values.
mod shared_env {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};

    pub(super) type Held = BTreeMap<PathBuf, BTreeMap<String, usize>>;

    static HELD: Mutex<Held> = Mutex::new(BTreeMap::new());

    pub(super) fn lock() -> MutexGuard<'static, Held> {
        HELD.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The env files below `home` that running workers hold.
    pub(super) fn held(held: &Held, home: &Path) -> Vec<String> {
        held.get(home)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// One worker's hold on `home/rel`; the file goes when the last hold is dropped.
    pub(super) struct Hold {
        pub(super) home: PathBuf,
        pub(super) rel: String,
    }

    /// Writes `home/rel` (user only) and holds it for one worker.
    pub(super) fn hold(home: &Path, rel: &str, text: &[u8]) -> Result<Hold, String> {
        let mut held = lock();
        let path = home.join(rel);
        let parent = path.parent().unwrap_or(home).to_path_buf();
        crate::agent::claude_store::write_private_file(&parent, &path, text)
            .map_err(|_| "cannot prepare the carried credentials".to_owned())?;
        *held
            .entry(home.to_path_buf())
            .or_default()
            .entry(rel.to_owned())
            .or_default() += 1;
        Ok(Hold {
            home: home.to_path_buf(),
            rel: rel.to_owned(),
        })
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            let mut held = lock();
            let Some(files) = held.get_mut(&self.home) else {
                return;
            };
            let last = files.get_mut(&self.rel).is_none_or(|n| {
                *n = n.saturating_sub(1);
                *n == 0
            });
            if last {
                files.remove(&self.rel);
                let _ = std::fs::remove_file(self.home.join(&self.rel));
                if files.is_empty() {
                    held.remove(&self.home);
                }
            }
        }
    }
}

/// The variables and the private folder of one worker's carried credentials. The folder (and
/// the env files in it) is removed when this is dropped, i.e. when the worker ends; so is an
/// env file in the carried tree once no other worker holds it.
pub struct WorkerSecrets {
    pub env: Vec<(String, zeroize::Zeroizing<String>)>,
    dir: Option<tempfile::TempDir>,
    /// Held only to be dropped with the worker.
    _shared: Vec<shared_env::Hold>,
}

impl std::fmt::Debug for WorkerSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.env.iter().map(|(k, _)| k.as_str()).collect();
        f.debug_struct("WorkerSecrets")
            .field("env", &names)
            .finish_non_exhaustive()
    }
}

impl WorkerSecrets {
    /// The private folder, if one was needed.
    #[must_use]
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_ref().map(tempfile::TempDir::path)
    }
}

/// A value as a single-quoted shell word.
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// A value for an env file that any language reads (`NAME=value`): bare when it has only
/// plain characters, which every reader takes as is; otherwise single-quoted (no escapes, no
/// expansion), or double-quoted with escapes when it holds a `'` or a line break.
fn dotenv_value(value: &str) -> String {
    let plain = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_.:/@+=,%~^".contains(c));
    if plain {
        value.to_owned()
    } else if !value.contains(['\'', '\n', '\r']) {
        format!("'{value}'")
    } else {
        let escaped = value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        format!("\"{escaped}\"")
    }
}

/// The carried credentials of a worker: each variable from the vault (one the worker's own
/// environment or this machine's already sets is left to it, unless `prefer`), and each env file
/// written into a private folder named by `GITOODO_CARRIED_SECRETS` for shell texts. An env file
/// that another language's text names ([`Plan::shared_env_files`]) is also written, user only,
/// at its place in the carried tree ([`Plan::home`]) as plain `NAME=value` lines, and removed
/// when the last worker holding it ends.
///
/// # Errors
/// The private folder could not be written; the text names no value.
pub fn worker_secrets(
    plan: &Plan,
    vault: &super::vault::Vault,
    has_own: &dyn Fn(&str) -> bool,
    prefer: bool,
) -> Result<WorkerSecrets, String> {
    worker_secrets_for_agent(plan, None, vault, has_own, &[], prefer)
}

/// Like [`worker_secrets`], and for `agent` also materializes private per-worker agent
/// configurations (Pi's `PI_CODING_AGENT_DIR` with vault-injected `models.json` + CA cert;
/// OpenCode's `OPENCODE_CONFIG_CONTENT` merged beneath Gitoodo's permission policy).
///
/// # Errors
/// The private folder could not be written; the text names no value.
pub fn worker_secrets_for_agent(
    plan: &Plan,
    agent: Option<crate::agent::AgentKind>,
    vault: &super::vault::Vault,
    has_own: &dyn Fn(&str) -> bool,
    existing_env: &[(String, String)],
    prefer: bool,
) -> Result<WorkerSecrets, String> {
    let mut env = Vec::new();
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut plain: BTreeMap<String, zeroize::Zeroizing<String>> = BTreeMap::new();
    for cred in &plan.credentials {
        let Some(value) = vault.get(&cred.id) else {
            continue;
        };
        if let Some(file) = &cred.file {
            let text = files.entry(file.clone()).or_default();
            text.push_str(&format!(
                "export {}={}\n",
                cred.env,
                shell_quote(value.expose())
            ));
            if plan.shared_env_files.contains(file) {
                let text = plain.entry(file.clone()).or_default();
                text.push_str(&format!("{}={}\n", cred.env, dotenv_value(value.expose())));
            }
        }
        if (prefer || !has_own(&cred.env)) && !env.iter().any(|(k, _): &(String, _)| *k == cred.env)
        {
            env.push((
                cred.env.clone(),
                zeroize::Zeroizing::new(value.expose().to_owned()),
            ));
        }
    }
    let mut dir = None;
    if !files.is_empty() {
        let made = tempfile::Builder::new()
            .prefix("gitoodo-carried-")
            .tempdir()
            .map_err(|_| "cannot prepare the carried credentials".to_owned())?;
        for (rel, text) in &files {
            if !safe_rel(rel) {
                continue;
            }
            let path = made.path().join(rel);
            let parent = path.parent().unwrap_or(made.path()).to_path_buf();
            let text = zeroize::Zeroizing::new(std::mem::take(&mut text.clone()));
            crate::agent::claude_store::write_private_file(&parent, &path, text.as_bytes())?;
        }
        env.push((
            SECRETS_ENV.to_owned(),
            zeroize::Zeroizing::new(made.path().to_string_lossy().into_owned()),
        ));
        dir = Some(made);
    }
    let mut shared = Vec::new();
    if let Some(home) = &plan.home {
        for (rel, text) in &plain {
            if safe_rel(rel) {
                shared.push(shared_env::hold(home, rel, text.as_bytes())?);
            }
        }
    }
    materialize_agent_configs(
        plan,
        agent,
        vault,
        has_own,
        existing_env,
        &mut dir,
        &mut env,
    )?;
    Ok(WorkerSecrets {
        env,
        dir,
        _shared: shared,
    })
}

fn materialize_agent_configs(
    plan: &Plan,
    agent: Option<crate::agent::AgentKind>,
    vault: &super::vault::Vault,
    has_own: &dyn Fn(&str) -> bool,
    existing_env: &[(String, String)],
    dir: &mut Option<tempfile::TempDir>,
    env: &mut Vec<(String, zeroize::Zeroizing<String>)>,
) -> Result<(), String> {
    use crate::agent::AgentKind;
    match agent {
        Some(AgentKind::Pi) => {
            let Some(pi) = &plan.pi else {
                return Ok(());
            };
            let base = match dir {
                Some(existing) => existing.path().to_path_buf(),
                None => {
                    let made = tempfile::Builder::new()
                        .prefix("gitoodo-carried-")
                        .tempdir()
                        .map_err(|_| "cannot prepare the carried agent configuration".to_owned())?;
                    let path = made.path().to_path_buf();
                    *dir = Some(made);
                    path
                }
            };
            let pi_dir = base.join("pi-agent");
            if let Some(models_path) = &pi.models
                && let Ok(raw) = std::fs::read_to_string(models_path)
                && let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&raw)
            {
                if let Some(providers) = json.get_mut("providers").and_then(|v| v.as_object_mut()) {
                    for pk in &pi.provider_keys {
                        if let Some(secret) = vault.get(&pk.credential_id)
                            && let Some(obj) = providers
                                .get_mut(&pk.provider)
                                .and_then(|v| v.as_object_mut())
                        {
                            obj.insert(
                                "apiKey".to_owned(),
                                serde_json::Value::String(secret.expose().to_owned()),
                            );
                        }
                    }
                }
                let text = zeroize::Zeroizing::new(json.to_string());
                crate::agent::claude_store::write_private_file(
                    &pi_dir,
                    &pi_dir.join("models.json"),
                    text.as_bytes(),
                )?;
            }
            if let Some(settings_path) = &pi.settings
                && let Ok(bytes) = std::fs::read(settings_path)
            {
                crate::agent::claude_store::write_private_file(
                    &pi_dir,
                    &pi_dir.join("settings.json"),
                    &bytes,
                )?;
            }
            if let Some(ca_path) = &pi.ca_cert
                && let Ok(bytes) = std::fs::read(ca_path)
            {
                let ca_dest = pi_dir.join("local-ai-lan.crt");
                crate::agent::claude_store::write_private_file(&pi_dir, &ca_dest, &bytes)?;
                if !has_own("NODE_EXTRA_CA_CERTS") {
                    env.push((
                        "NODE_EXTRA_CA_CERTS".to_owned(),
                        zeroize::Zeroizing::new(ca_dest.to_string_lossy().into_owned()),
                    ));
                }
            }
            env.push((
                "PI_CODING_AGENT_DIR".to_owned(),
                zeroize::Zeroizing::new(pi_dir.to_string_lossy().into_owned()),
            ));
        }
        Some(AgentKind::OpenCode) => {
            let Some(oc) = &plan.opencode else {
                return Ok(());
            };
            let Some(cfg_path) = &oc.config else {
                return Ok(());
            };
            let Ok(raw) = std::fs::read_to_string(cfg_path) else {
                return Ok(());
            };
            let Ok(mut carried) = serde_json::from_str::<serde_json::Value>(&raw) else {
                return Ok(());
            };
            if let Some(providers) = carried.get_mut("provider").and_then(|v| v.as_object_mut()) {
                for pk in &oc.provider_keys {
                    if let Some(secret) = vault.get(&pk.credential_id)
                        && let Some(opts) = providers
                            .get_mut(&pk.provider)
                            .and_then(|v| v.get_mut("options"))
                            .and_then(|v| v.as_object_mut())
                    {
                        opts.insert(
                            "apiKey".to_owned(),
                            serde_json::Value::String(secret.expose().to_owned()),
                        );
                    }
                }
            }
            // Gitoodo's own OPENCODE_CONFIG_CONTENT (permission policy, compact, etc.) wins on top.
            if let Some((_, existing)) = existing_env
                .iter()
                .rev()
                .find(|(k, _)| k == "OPENCODE_CONFIG_CONTENT")
                && let Ok(serde_json::Value::Object(override_map)) =
                    serde_json::from_str::<serde_json::Value>(existing)
                && let Some(base_map) = carried.as_object_mut()
            {
                for (k, v) in override_map {
                    base_map.insert(k, v);
                }
            }
            env.push((
                "OPENCODE_CONFIG_CONTENT".to_owned(),
                zeroize::Zeroizing::new(carried.to_string()),
            ));
        }
        _ => {}
    }
    Ok(())
}

/// The generated global git configuration: this machine's own files first, then what the
/// carried setup adds; `None` when it adds nothing.
fn git_config(
    manifest: &Manifest,
    target: &Target<'_>,
    root_text: &str,
    prefer: bool,
    skipped: &mut Vec<Skipped>,
) -> Option<String> {
    let carried_path = |rel: &str| format!("{root_text}/{rel}");
    // Git: this machine's own files first, then what the carried setup adds.
    let mut config = String::from(
        "# Written by Gitoodo for its workers only; this machine's own files come first.\n[include]\n",
    );
    for own in [
        (target.env)("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map_or_else(|| target.home.join(".config"), PathBuf::from)
            .join("git")
            .join("config"),
        target.home.join(".gitconfig"),
    ] {
        if own.is_file() {
            let shown = own.to_string_lossy().replace('\\', "/");
            config.push_str(&format!("\tpath = {}\n", git_quote(&shown)));
        }
    }
    let mut git_used = false;
    if let Some(rel) = &manifest.git.hooks_path {
        if target.own_hooks_path() && !prefer {
            skip(skipped, rel, SkipReason::OwnWins, None);
        } else {
            config.push_str(&format!(
                "[core]\n\thooksPath = {}\n",
                git_quote(&carried_path(rel))
            ));
            git_used = true;
        }
    }
    for hook in &manifest.git.hooks {
        let command = rewrite(&hook.command, manifest, root_text);
        let own = target.own_config_hook(&hook.name);
        if own == Some(true) && !prefer {
            skip(
                skipped,
                &format!("git hook {}", hook.name),
                SkipReason::OwnWins,
                None,
            );
            continue;
        }
        let program = refs::command_program(&command);
        let runs = program
            .as_deref()
            .is_none_or(|p| target.runs(p) || p.starts_with(root_text) && Path::new(p).is_file());
        let header = format!("[hook {}]\n", git_quote(&hook.name));
        if !runs {
            skip(
                skipped,
                &format!("git hook {}", hook.name),
                SkipReason::Interpreter,
                program.map(|p| target.need(&p)),
            );
            if own.is_some() {
                // This machine's own hook of that name cannot run either: off for workers.
                config.push_str(&header);
                config.push_str("\tenabled = false\n");
                git_used = true;
            }
            continue;
        }
        config.push_str(&header);
        config.push_str("\tevent =\n");
        for event in &hook.events {
            config.push_str(&format!("\tevent = {}\n", git_quote(event)));
        }
        config.push_str(&format!("\tcommand = {}\n", git_quote(&command)));
        git_used = true;
    }
    if let Some(rel) = &manifest.git.template_dir {
        if target.get("init.templatedir").is_some() && !prefer {
            skip(skipped, rel, SkipReason::OwnWins, None);
        } else {
            config.push_str(&format!(
                "[init]\n\ttemplateDir = {}\n",
                git_quote(&carried_path(rel))
            ));
            git_used = true;
        }
    }
    git_used.then_some(config)
}

/// The agents' part of the plan: Claude Code's instructions and hooks, Codex's instructions.
fn agent_plan(
    plan: &mut Plan,
    manifest: &Manifest,
    target: &Target<'_>,
    home: &Path,
    root_text: &str,
    skipped: &mut Vec<Skipped>,
) {
    let prefer = plan.prefer;
    // Claude Code.
    if let Some(part) = &manifest.claude {
        let dir = target.agent_dir("CLAUDE_CONFIG_DIR", ".claude");
        if let Some(rel) = &part.instructions {
            if dir.join("CLAUDE.md").is_file() && !prefer {
                skip(skipped, rel, SkipReason::OwnWins, None);
            } else if home.join(rel).is_file() {
                plan.claude_instructions = Some(home.join(rel));
            }
        }
        if !part.hooks.is_null() {
            let own = read_json::<serde_json::Value>(&dir.join("settings.json"))
                .and_then(|s| s.get("hooks").cloned())
                .is_some_and(|h| h.as_object().is_some_and(|o| !o.is_empty()));
            if own && !prefer {
                skip(skipped, "claude hooks", SkipReason::OwnWins, None);
            } else {
                plan.claude_hooks =
                    runnable_hooks(&part.hooks, manifest, root_text, target, skipped);
            }
        }
    }
    // Codex: instructions only (its own hooks are off in lean workers).
    if let Some(rel) = manifest
        .codex
        .as_ref()
        .and_then(|c| c.instructions.as_ref())
    {
        let dir = target.agent_dir("CODEX_HOME", ".codex");
        let own = ["AGENTS.override.md", "AGENTS.md"]
            .iter()
            .any(|n| dir.join(n).is_file());
        if own && !prefer {
            skip(skipped, rel, SkipReason::OwnWins, None);
        } else if let Ok(text) = std::fs::read_to_string(home.join(rel)) {
            if text.len() > super::MAX_ARG_INSTRUCTIONS {
                skip(skipped, rel, SkipReason::TooLong, None);
            } else {
                plan.codex_instructions = Some(text);
            }
        }
    }
    // Pi: always apply the central provider/model profile in an isolated per-worker agent dir.
    if let Some(pi) = &manifest.pi {
        let models = pi
            .models
            .as_ref()
            .map(|r| home.join(r))
            .filter(|p| p.is_file());
        let settings = pi
            .settings
            .as_ref()
            .map(|r| home.join(r))
            .filter(|p| p.is_file());
        let ca_cert = pi
            .ca_cert
            .as_ref()
            .map(|r| home.join(r))
            .filter(|p| p.is_file());
        if models.is_some() || settings.is_some() || ca_cert.is_some() {
            plan.pi = Some(PiPlan {
                models,
                settings,
                ca_cert,
                provider_keys: pi.provider_keys.clone(),
            });
        }
    }
    // OpenCode: apply the central provider/model config beneath Gitoodo's worker permissions.
    if let Some(oc) = &manifest.opencode
        && let Some(config) = oc
            .config
            .as_ref()
            .map(|r| home.join(r))
            .filter(|p| p.is_file())
    {
        plan.opencode = Some(OpenCodePlan {
            config: Some(config),
            provider_keys: oc.provider_keys.clone(),
        });
    }
}

fn skip(skipped: &mut Vec<Skipped>, item: &str, reason: SkipReason, missing: Option<String>) {
    skipped.push(Skipped {
        item: item.to_owned(),
        reason,
        missing,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::CredentialRef;
    use crate::carry::FileEntry;
    #[cfg(unix)]
    use crate::carry::{AgentPart, ConfigHook, GitPart, Program};

    fn manifest(source_home: &str) -> Manifest {
        Manifest {
            source_home: source_home.into(),
            source_os: "macos".into(),
            files: vec![
                FileEntry {
                    rel: ".git-hooks/pre-commit".into(),
                    sha256: String::new(),
                    exec: true,
                },
                FileEntry {
                    rel: ".claude/hooks/lib/py.sh".into(),
                    sha256: String::new(),
                    exec: false,
                },
            ],
            dirs: vec![".git-hooks".into()],
            secret_files: vec![".config/f/forge.env".into()],
            path_dirs: vec!["bin".into()],
            ..Manifest::default()
        }
    }

    #[test]
    fn references_are_rewritten_to_the_carried_tree_only() {
        let m = manifest("/Users/a");
        let text = "sh \"$HOME/.git-hooks/x\"; . ~/.claude/hooks/lib/py.sh\ncat /Users/a/.zshrc ~/bin/t\n. \"$HOME/.config/f/forge.env\"\n";
        let out = rewrite(text, &m, "/r/home");
        assert!(out.contains("sh \"/r/home/.git-hooks/x\""));
        assert!(out.contains(". /r/home/.claude/hooks/lib/py.sh"));
        assert!(out.contains("cat /Users/a/.zshrc /r/home/bin/t"), "{out}");
        assert!(out.contains(". \"${GITOODO_CARRIED_SECRETS}/.config/f/forge.env\""));
        let spaced = rewrite(
            "sh $HOME/.git-hooks/x\nsh \"$HOME/.git-hooks/y\"",
            &m,
            "/a b/home",
        );
        assert_eq!(
            spaced,
            "sh \"/a b/home/.git-hooks/x\"\nsh \"/a b/home/.git-hooks/y\""
        );
    }

    #[test]
    fn windows_paths_are_rewritten_with_forward_slashes() {
        let m = manifest("/Users/alex");
        let root = "C:/Users/silvi/AppData/Roaming/de.gitoodo.app/carried/m/home";
        let out = rewrite(
            "sh \"$HOME/.git-hooks/pre-commit\" && sh /Users/alex/.claude/hooks/lib/py.sh",
            &m,
            root,
        );
        assert_eq!(
            out,
            format!("sh \"{root}/.git-hooks/pre-commit\" && sh {root}/.claude/hooks/lib/py.sh")
        );
        // From a Windows source to a Unix target: both separators of the source home.
        let w = manifest(r"C:\Users\silvi");
        let out = rewrite(
            r"sh C:\Users\silvi\.git-hooks\pre-commit; sh C:/Users/silvi/.git-hooks/x",
            &w,
            "/r/home",
        );
        assert_eq!(
            out,
            "sh /r/home/.git-hooks/pre-commit; sh /r/home/.git-hooks/x"
        );
        let exec = Path::new("C:/Program Files/Git/mingw64/libexec/git-core");
        assert_eq!(
            exec.ancestors().nth(3),
            Some(Path::new("C:/Program Files/Git"))
        );
    }

    /// A Windows machine whose `WindowsApps` holds only the `python*.exe` placeholders, with
    /// the `py` launcher installed when `launcher`.
    fn windows_apps(dir: &Path, launcher: bool) -> Vec<PathBuf> {
        let apps = dir.join("AppData/Local/Microsoft/WindowsApps");
        std::fs::create_dir_all(&apps).unwrap();
        for name in ["python.exe", "python3.exe", "winget.exe"] {
            std::fs::write(apps.join(name), b"").unwrap();
        }
        let mut dirs = vec![apps];
        if launcher {
            let py = dir.join("Python/Launcher");
            std::fs::create_dir_all(&py).unwrap();
            std::fs::write(py.join("py.exe"), b"").unwrap();
            dirs.push(py);
        }
        dirs
    }

    #[test]
    fn windows_python_placeholders_count_as_missing() {
        let dir = tempfile::tempdir().unwrap();
        let env = |_: &str| None;
        let target = |dirs: Vec<PathBuf>| Target {
            home: dir.path().to_path_buf(),
            os: "windows",
            dirs,
            own_git: Vec::new(),
            env: &env,
        };
        let bare = target(windows_apps(dir.path(), false));
        let apps = dir.path().join("AppData/Local/Microsoft/WindowsApps");
        assert!(!bare.runs("python3") && !bare.runs("python") && !bare.runs("/usr/bin/python3"));
        assert!(!bare.runs(&apps.join("python3.exe").to_string_lossy()));
        assert!(bare.runs("winget"), "other store programs there are real");
        assert_eq!(bare.need("python3"), "Python 3");
        assert_eq!(bare.need("/usr/bin/python3"), "Python 3");
        assert_eq!(bare.need("jq"), "jq");

        let with_py = target(windows_apps(dir.path(), true));
        assert!(
            with_py.runs("python3") && with_py.runs("python"),
            "through py -3"
        );
        assert!(
            !with_py.runs("/usr/bin/python3"),
            "a path is not looked up in the shims"
        );

        // The store's real Python sits next to its aliases.
        std::fs::create_dir_all(apps.join("PythonSoftwareFoundation.Python.3.13_qbz5n2kfra8p0"))
            .unwrap();
        let store = target(windows_apps(dir.path(), false));
        assert!(store.runs("python3") && store.runs("/usr/bin/python3"));
        assert!(!store.python_via_py("python3"));
    }

    #[test]
    fn windows_python_hook_runs_through_py_or_is_named_as_a_need() {
        let dir = tempfile::tempdir().unwrap();
        let root = Root::new(&dir.path().join("state"), "mac-1");
        let hook = b"#!/usr/bin/env python3\nprint('ok')\n";
        let m = Manifest {
            source_home: "/Users/a".into(),
            source_os: "macos".into(),
            files: vec![FileEntry {
                rel: ".git-hooks/pre-commit".into(),
                sha256: put(&root, hook),
                exec: true,
            }],
            dirs: vec![".git-hooks".into()],
            git: crate::carry::GitPart {
                hooks_path: Some(".git-hooks".into()),
                ..crate::carry::GitPart::default()
            },
            programs: vec![crate::carry::Program {
                name: "python3".into(),
                hint: None,
            }],
            ..Manifest::default()
        };
        let msha = put(&root, &m.to_bytes());
        let env = |_: &str| None;
        let machine = dir.path().join("machine");
        let target = |launcher: bool| Target {
            home: machine.clone(),
            os: "windows",
            dirs: windows_apps(&machine, launcher),
            own_git: Vec::new(),
            env: &env,
        };

        let applied = root.commit(&msha, &target(false), false).unwrap();
        assert!(!root.home().join(".git-hooks/pre-commit").exists());
        assert!(applied.skipped.iter().any(
            |s| s.reason == SkipReason::Interpreter && s.missing.as_deref() == Some("Python 3")
        ));
        assert_eq!(applied.missing, vec!["Python 3"]);
        let shims = root.dir.join(PY_SHIMS);
        assert!(!root.plan().unwrap().path.contains(&shims));

        let applied = root.commit(&msha, &target(true), true).unwrap();
        assert!(root.home().join(".git-hooks/pre-commit").is_file());
        assert!(applied.skipped.is_empty() && applied.missing.is_empty());
        assert_eq!(root.plan().unwrap().path.first(), Some(&shims));
        let shim = std::fs::read_to_string(shims.join("python3")).unwrap();
        assert!(shim.contains("exec py -3 \"$@\""));
        assert!(
            std::fs::read_to_string(shims.join("python3.cmd"))
                .unwrap()
                .contains("@py -3 %*")
        );
    }

    fn put(root: &Root, content: &[u8]) -> String {
        let sha = sha256_hex(content);
        root.receive(&sha, 0, &content[..content.len() / 2], false)
            .unwrap();
        root.receive(
            &sha,
            (content.len() / 2) as u64,
            &content[content.len() / 2..],
            true,
        )
        .unwrap();
        sha
    }

    #[cfg(unix)]
    #[test]
    fn commit_builds_the_tree_git_config_and_plan_and_drops_what_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("target-home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".gitconfig"), "[user]\n\temail = a@b\n").unwrap();
        let root = Root::new(&dir.path().join("state"), "mac-1");
        let hook = b"#!/bin/sh\nsh \"$HOME/.claude/hooks/lib/py.sh\"\n";
        let lib = b"echo ok\n";
        let odd = b"#!/opt/none/interp\n";
        let instructions = b"Be brief.\n";
        let m = Manifest {
            source_home: "/Users/a".into(),
            source_os: "macos".into(),
            files: vec![
                FileEntry {
                    rel: ".git-hooks/pre-commit".into(),
                    sha256: put(&root, hook),
                    exec: true,
                },
                FileEntry {
                    rel: ".git-hooks/pre-push".into(),
                    sha256: put(&root, odd),
                    exec: true,
                },
                FileEntry {
                    rel: ".claude/hooks/lib/py.sh".into(),
                    sha256: put(&root, lib),
                    exec: false,
                },
                FileEntry {
                    rel: ".claude/CLAUDE.md".into(),
                    sha256: put(&root, instructions),
                    exec: false,
                },
            ],
            dirs: vec![".git-hooks".into()],
            git: GitPart {
                hooks_path: Some(".git-hooks".into()),
                template_dir: None,
                hooks: vec![
                    ConfigHook {
                        name: "guard".into(),
                        events: vec!["pre-commit".into()],
                        command: "G=1 sh \"$HOME/.git-hooks/pre-commit\"".into(),
                    },
                    ConfigHook {
                        name: "gone".into(),
                        events: vec!["pre-push".into()],
                        command: "nonexistent-tool run".into(),
                    },
                ],
            },
            claude: Some(AgentPart {
                instructions: Some(".claude/CLAUDE.md".into()),
                hooks: serde_json::json!({"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"sh $HOME/.claude/hooks/lib/py.sh"}]}]}),
            }),
            programs: vec![Program {
                name: "nonexistent-tool".into(),
                hint: None,
            }],
            credentials: vec![CredentialRef {
                id: "A_TOKEN".into(),
                kind: CredentialKind::Env,
                env: "A_TOKEN".into(),
                file: None,
                program: None,
            }],
            ..Manifest::default()
        };
        let msha = put(&root, &m.to_bytes());
        let env = |_: &str| None;
        let target = Target {
            home: home.clone(),
            os: "macos",
            dirs: vec![PathBuf::from("/bin"), PathBuf::from("/usr/bin")],
            own_git: vec![("user.email".into(), "a@b".into())],
            env: &env,
        };
        let applied = root.commit(&msha, &target, false).unwrap();
        let tree = root.home();
        let written = std::fs::read_to_string(tree.join(".git-hooks/pre-commit")).unwrap();
        assert!(written.contains(&format!(
            "sh \"{}/.claude/hooks/lib/py.sh\"",
            tree.display()
        )));
        assert!(
            !tree.join(".git-hooks/pre-push").exists(),
            "hook without interpreter left out"
        );
        assert!(
            applied
                .skipped
                .iter()
                .any(|s| s.reason == SkipReason::Interpreter
                    && s.missing.as_deref() == Some("/opt/none/interp"))
        );
        assert_eq!(applied.missing, vec!["nonexistent-tool"]);
        let plan = root.plan().unwrap();
        let config = std::fs::read_to_string(plan.git_config.as_ref().unwrap()).unwrap();
        assert!(config.contains(&format!("path = \"{}\"", home.join(".gitconfig").display())));
        assert!(config.contains("hooksPath ="));
        assert!(config.contains("[hook \"guard\"]") && !config.contains("[hook \"gone\"]"));
        assert_eq!(
            plan.claude_instructions,
            Some(tree.join(".claude/CLAUDE.md"))
        );
        assert!(
            plan.claude_hooks["PreToolUse"][0]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains(&tree.display().to_string())
        );
        // Workers' arguments.
        let mut args = vec![
            "--settings".to_owned(),
            r#"{"hooks":{"Stop":[]}}"#.to_owned(),
            "prompt".to_owned(),
        ];
        apply_args(&plan, crate::agent::AgentKind::ClaudeCode, &mut args);
        assert_eq!(args[0], "--append-system-prompt-file");
        let settings: serde_json::Value = serde_json::from_str(&args[3]).unwrap();
        assert!(settings["hooks"]["Stop"].is_array() && settings["hooks"]["PreToolUse"].is_array());
        assert_eq!(args.last().unwrap(), "prompt");
        // The machine's own instructions win; a file gone from the manifest goes.
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(home.join(".claude/CLAUDE.md"), "own").unwrap();
        let mut m2 = m.clone();
        m2.files.retain(|f| f.rel != ".claude/hooks/lib/py.sh");
        let msha2 = put(&root, &m2.to_bytes());
        let applied = root.commit(&msha2, &target, false).unwrap();
        assert!(!tree.join(".claude/hooks/lib/py.sh").exists());
        assert!(root.plan().unwrap().claude_instructions.is_none());
        assert!(
            applied
                .skipped
                .iter()
                .any(|s| s.reason == SkipReason::OwnWins)
        );
        assert!(!root.held_blobs().contains(&sha256_hex(lib)));
        assert!(root.commit(&msha2, &target, true).is_ok());
        assert!(root.plan().unwrap().claude_instructions.is_some());
    }

    #[test]
    fn codex_gets_instructions_before_its_first_config_override() {
        let plan = Plan {
            codex_instructions: Some("Say \"hi\".\n".into()),
            ..Plan::default()
        };
        let mut args = vec![
            "exec".to_owned(),
            "-c".to_owned(),
            "hooks.Stop=[]".to_owned(),
            "--".to_owned(),
            "p".to_owned(),
        ];
        apply_args(&plan, crate::agent::AgentKind::Codex, &mut args);
        assert_eq!(args[1], "-c");
        let value: toml::Table = toml::from_str(&args[2]).unwrap();
        assert_eq!(
            value["developer_instructions"].as_str(),
            Some("Say \"hi\".\n")
        );
    }

    #[test]
    fn worker_secrets_come_from_the_vault_and_their_folder_goes_with_the_worker() {
        let dir = tempfile::tempdir().unwrap();
        let vault = super::super::vault::Vault::with_store(
            "s",
            dir.path(),
            Box::new(crate::secrets::MemoryStore::new()),
        );
        let grants = [
            super::super::CredentialGrant {
                id: "f#FORGE_TOKEN".into(),
                stamp: super::super::stamp("it's-secret-1"),
                secret: crate::agent::login_transfer::Secret::new("it's-secret-1"),
            },
            super::super::CredentialGrant {
                id: "GH".into(),
                stamp: super::super::stamp("gho_x1"),
                secret: crate::agent::login_transfer::Secret::new("gho_x1"),
            },
        ];
        let root = Root::new(dir.path(), "s");
        root.credentials(&vault, &grants, &[]).unwrap();
        let plan = Plan {
            credentials: vec![
                PlannedCredential {
                    id: "f#FORGE_TOKEN".into(),
                    env: "FORGE_TOKEN".into(),
                    file: Some(".config/f/forge.env".into()),
                },
                PlannedCredential {
                    id: "GH".into(),
                    env: "GH_TOKEN".into(),
                    file: None,
                },
                PlannedCredential {
                    id: "REVOKED".into(),
                    env: "X_TOKEN".into(),
                    file: None,
                },
            ],
            ..Plan::default()
        };
        let own = |n: &str| n == "GH_TOKEN";
        let secrets = worker_secrets(&plan, &vault, &own, false).unwrap();
        let names: Vec<&str> = secrets.env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, vec!["FORGE_TOKEN", SECRETS_ENV]);
        let folder = secrets.dir().unwrap().to_path_buf();
        let file = std::fs::read_to_string(folder.join(".config/f/forge.env")).unwrap();
        assert_eq!(file, "export FORGE_TOKEN='it'\\''s-secret-1'\n");
        assert!(!format!("{secrets:?}").contains("secret-1"));
        drop(secrets);
        assert!(!folder.exists());
        // Revoked: no longer handed to workers.
        root.credentials(&vault, &[], &["f#FORGE_TOKEN".into()])
            .unwrap();
        let secrets = worker_secrets(&plan, &vault, &own, false).unwrap();
        assert!(secrets.env.is_empty() && secrets.dir().is_none());
        let report = root.report();
        assert_eq!(report.credentials.len(), 1);
    }

    #[test]
    fn only_shell_texts_get_the_secrets_placeholder() {
        for (rel, text) in [
            (".git-hooks/pre-commit", "#!/bin/sh\n"),
            ("bin/x", "#!/usr/bin/env bash\n"),
            (".git-hooks/lib", "x=1\n"),
            ("bin/tool.zsh", "echo\n"),
            (".zshrc", "echo\n"),
        ] {
            assert!(shell_text(rel, text), "{rel}");
        }
        for (rel, text) in [
            ("bin/hook", "#!/usr/bin/env python3\n"),
            ("bin/hook.py", "import os\n"),
            ("bin/hook", "#!/usr/bin/env node\n"),
            ("bin/hook.mjs", "export {}\n"),
            ("bin/hook.ps1", "Get-Content x\n"),
            ("bin/hook", "#!/usr/bin/env pwsh\n"),
            (".claude/CLAUDE.md", "Read `~/.config/f/forge.env`.\n"),
        ] {
            assert!(!shell_text(rel, text), "{rel}");
        }
        let m = manifest("/Users/a");
        let text = "open(os.path.expanduser(\"~/.config/f/forge.env\"))\n";
        let mut shared = BTreeSet::new();
        let out = rewrite_as(text, &m, "/r/home", false, &mut shared);
        assert_eq!(
            out,
            "open(os.path.expanduser(\"/r/home/.config/f/forge.env\"))\n"
        );
        assert_eq!(
            shared.into_iter().collect::<Vec<_>>(),
            [".config/f/forge.env"]
        );
        let mut none = BTreeSet::new();
        assert!(rewrite_as(text, &m, "/r/home", true, &mut none).contains(SECRETS_ENV));
        assert!(none.is_empty());
    }

    #[test]
    fn env_file_values_read_as_plain_lines() {
        assert_eq!(dotenv_value("tok-123_x.y:z/@+="), "tok-123_x.y:z/@+=");
        assert_eq!(dotenv_value("a b$c"), "'a b$c'");
        assert_eq!(dotenv_value("it's \"x\"\n"), "\"it's \\\"x\\\"\\n\"");
    }

    /// Runs `program script` with the worker's credential variables; `None` when the program is
    /// not on this computer.
    fn run_hook(
        program: &str,
        args: &[&str],
        script: &Path,
        env: &[(String, zeroize::Zeroizing<String>)],
    ) -> Option<String> {
        let mut cmd = std::process::Command::new(program);
        cmd.args(args).arg(script);
        for (k, v) in env {
            cmd.env(k, v.as_str());
        }
        match cmd.output() {
            Ok(out) => {
                assert!(
                    out.status.success(),
                    "{program}: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
                Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("{program} is not installed here: its hook is not run");
                None
            }
            Err(e) => panic!("{program}: {e}"),
        }
    }

    #[test]
    fn python_node_and_powershell_hooks_read_the_carried_env_file_and_variable() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("target-home");
        std::fs::create_dir_all(&home).unwrap();
        let root = Root::new(&dir.path().join("state"), "mac-py");
        let python = b"#!/usr/bin/env python3\nimport os\nvals = {}\nwith open(os.path.expanduser(\"~/.config/f/forge.env\")) as f:\n    for line in f:\n        k, _, v = line.strip().partition(\"=\")\n        vals[k] = v\nprint(vals[\"FORGE_TOKEN\"], os.environ[\"FORGE_TOKEN\"])\n";
        let node = b"#!/usr/bin/env node\nconst fs = require(\"fs\");\nconst line = fs.readFileSync(\"/Users/a/.config/f/forge.env\", \"utf8\").split(\"\\n\").find((l) => l.startsWith(\"FORGE_TOKEN=\"));\nconsole.log(line.slice(12), process.env.FORGE_TOKEN);\n";
        let pwsh = b"$line = Get-Content \"$HOME/.config/f/forge.env\" | Where-Object { $_ -like 'FORGE_TOKEN=*' }\nWrite-Output \"$($line.Substring(12)) $env:FORGE_TOKEN\"\n";
        let shell = b"#!/bin/sh\n. \"$HOME/.config/f/forge.env\"\necho \"$FORGE_TOKEN\"\n";
        let m = Manifest {
            source_home: "/Users/a".into(),
            source_os: "macos".into(),
            files: vec![
                FileEntry {
                    rel: ".claude/hooks/check.py".into(),
                    sha256: put(&root, python),
                    exec: true,
                },
                FileEntry {
                    rel: ".claude/hooks/check.js".into(),
                    sha256: put(&root, node),
                    exec: true,
                },
                FileEntry {
                    rel: ".claude/hooks/check.ps1".into(),
                    sha256: put(&root, pwsh),
                    exec: false,
                },
                FileEntry {
                    rel: ".claude/hooks/check.sh".into(),
                    sha256: put(&root, shell),
                    exec: true,
                },
            ],
            secret_files: vec![".config/f/forge.env".into()],
            credentials: vec![CredentialRef {
                id: ".config/f/forge.env#FORGE_TOKEN".into(),
                kind: CredentialKind::EnvFile,
                env: "FORGE_TOKEN".into(),
                file: Some(".config/f/forge.env".into()),
                program: None,
            }],
            ..Manifest::default()
        };
        let msha = put(&root, &m.to_bytes());
        let env = |_: &str| None;
        let path = std::env::var_os("PATH").unwrap_or_default();
        let target = Target {
            home: home.clone(),
            os: std::env::consts::OS,
            dirs: std::env::split_paths(&path).collect(),
            own_git: Vec::new(),
            env: &env,
        };
        root.commit(&msha, &target, false).unwrap();
        let vault = super::super::vault::Vault::with_store(
            "mac-py",
            dir.path(),
            Box::new(crate::secrets::MemoryStore::new()),
        );
        let grant = super::super::CredentialGrant {
            id: ".config/f/forge.env#FORGE_TOKEN".into(),
            stamp: super::super::stamp("tok-123"),
            secret: crate::agent::login_transfer::Secret::new("tok-123"),
        };
        root.credentials(&vault, &[grant], &[]).unwrap();
        let plan = root.plan().unwrap();
        assert_eq!(plan.shared_env_files, [".config/f/forge.env"]);
        let tree = root.home();
        let shared = tree.join(".config/f/forge.env");
        assert!(!shared.exists(), "no worker runs yet");
        // Only the shell script names the per-worker folder.
        let text = |rel: &str| std::fs::read_to_string(tree.join(rel)).unwrap();
        assert!(text(".claude/hooks/check.sh").contains(SECRETS_ENV));
        for rel in [
            ".claude/hooks/check.py",
            ".claude/hooks/check.js",
            ".claude/hooks/check.ps1",
        ] {
            assert!(!text(rel).contains(SECRETS_ENV), "{rel}");
        }

        let secrets = worker_secrets(&plan, &vault, &|_| false, false).unwrap();
        let second = worker_secrets(&plan, &vault, &|_| false, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(&shared).unwrap(),
            "FORGE_TOKEN=tok-123\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&shared).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "user only");
        }
        let want = "tok-123 tok-123";
        let hooks = tree.join(".claude/hooks");
        if let Some(out) = run_hook("python3", &[], &hooks.join("check.py"), &secrets.env) {
            assert_eq!(out, want);
        }
        if let Some(out) = run_hook("node", &[], &hooks.join("check.js"), &secrets.env) {
            assert_eq!(out, want);
        }
        let ps = ["-NoProfile", "-NonInteractive", "-File"];
        let ran = run_hook("pwsh", &ps, &hooks.join("check.ps1"), &secrets.env);
        if ran.is_none() && cfg!(windows) {
            let out = run_hook("powershell", &ps, &hooks.join("check.ps1"), &secrets.env);
            assert_eq!(out.as_deref(), Some(want));
        } else if let Some(out) = ran {
            assert_eq!(out, want);
        }
        #[cfg(unix)]
        assert_eq!(
            run_hook("sh", &[], &hooks.join("check.sh"), &secrets.env).as_deref(),
            Some("tok-123")
        );

        // A new commit keeps the env file a running worker reads; the last worker removes it.
        root.commit(&msha, &target, false).unwrap();
        assert!(shared.is_file());
        drop(secrets);
        assert!(shared.is_file(), "the other worker still runs");
        drop(second);
        assert!(!shared.exists());
    }

    #[test]
    fn pi_and_opencode_configs_carry_safely_with_vault_keys_and_isolated_dirs() {
        use crate::agent::AgentKind;
        use crate::carry::discover::{Source, discover};

        let src_home = tempfile::tempdir().unwrap();
        let pi_src = src_home.path().join(".pi").join("agent");
        std::fs::create_dir_all(&pi_src).unwrap();
        std::fs::write(
            pi_src.join("models.json"),
            r#"{"providers":{"strata":{"baseUrl":"https://local-ai-srv.local/v1","apiKey":"pi-secret-key-42","models":[{"id":"qwen","maxTokens":16384}]}}}"#,
        )
        .unwrap();
        std::fs::write(pi_src.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
        std::fs::write(
            pi_src.join("local-ai-lan.crt"),
            "-----BEGIN CERTIFICATE-----\nTESTCERT\n-----END CERTIFICATE-----\n",
        )
        .unwrap();

        let oc_src = src_home.path().join(".config").join("opencode");
        std::fs::create_dir_all(&oc_src).unwrap();
        std::fs::write(
            oc_src.join("opencode.json"),
            r#"{"permission":{"*":"ask"},"provider":{"local":{"options":{"apiKey":"oc-secret-99","baseURL":"https://local-ai-srv.local/v1"}}}}"#,
        )
        .unwrap();

        let no_env = |_: &str| None;
        let no_run = |_: &str, _: &[&str]| None;
        let no_login = |_: &[String]| BTreeMap::new();
        let found = discover(&Source {
            home: src_home.path().to_path_buf(),
            env: &no_env,
            path_dirs: Vec::new(),
            git: Vec::new(),
            run: &no_run,
            login_env: &no_login,
            read_values: true,
            os: "macos",
        });

        // No raw API key may ever appear in any carried blob.
        for blob in found.blobs.values() {
            let text = String::from_utf8_lossy(blob);
            assert!(!text.contains("pi-secret-key-42"), "pi key leaked in blob");
            assert!(
                !text.contains("oc-secret-99"),
                "opencode key leaked in blob"
            );
        }
        assert!(found.manifest.pi.is_some());
        assert!(found.manifest.opencode.is_some());

        // Apply on a simulated satellite.
        let sat_state = tempfile::tempdir().unwrap();
        let sat_home = tempfile::tempdir().unwrap();
        let root = Root::new(sat_state.path(), "main-host");
        for (sha, bytes) in &found.blobs {
            root.receive(sha, 0, bytes, true).unwrap();
        }
        let mbytes = found.manifest.to_bytes();
        let msha = super::super::sha256_hex(&mbytes);
        root.receive(&msha, 0, &mbytes, true).unwrap();
        let target = Target {
            home: sat_home.path().to_path_buf(),
            os: "linux",
            env: &no_env,
            dirs: Vec::new(),
            own_git: Vec::new(),
        };
        root.commit(&msha, &target, false).unwrap();
        let plan = root.plan().expect("plan written");

        let vault = super::super::vault::Vault::with_store(
            "main-host",
            sat_state.path(),
            Box::new(crate::secrets::MemoryStore::new()),
        );
        let grants: Vec<_> = found
            .values
            .iter()
            .map(|(id, secret)| super::super::CredentialGrant {
                id: id.clone(),
                stamp: super::super::stamp(secret.expose()),
                secret: secret.clone(),
            })
            .collect();
        root.credentials(&vault, &grants, &[]).unwrap();

        // Pi worker gets isolated PI_CODING_AGENT_DIR with re-injected key, settings, and CA cert.
        let pi_secrets =
            worker_secrets_for_agent(&plan, Some(AgentKind::Pi), &vault, &|_| false, &[], false)
                .unwrap();
        let pi_dir = pi_secrets
            .env
            .iter()
            .find(|(k, _)| k == "PI_CODING_AGENT_DIR")
            .map(|(_, v)| PathBuf::from(v.as_str()))
            .expect("PI_CODING_AGENT_DIR set");
        let models: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(pi_dir.join("models.json")).unwrap())
                .unwrap();
        assert_eq!(models["providers"]["strata"]["apiKey"], "pi-secret-key-42");
        assert_eq!(
            models["providers"]["strata"]["models"][0]["maxTokens"],
            16384
        );
        assert!(pi_dir.join("settings.json").is_file());
        assert!(pi_dir.join("local-ai-lan.crt").is_file());
        assert!(
            pi_secrets
                .env
                .iter()
                .any(|(k, v)| k == "NODE_EXTRA_CA_CERTS" && v.ends_with("local-ai-lan.crt"))
        );
        // Secret keys must not be exported as plain shell variables.
        assert!(!pi_secrets.env.iter().any(|(k, _)| k.contains("API_KEY")));
        drop(pi_secrets);
        assert!(!pi_dir.exists(), "private Pi dir removed when worker ends");

        // OpenCode worker gets carried provider + key, while Gitoodo's permission policy wins.
        let existing_oc = vec![(
            "OPENCODE_CONFIG_CONTENT".to_owned(),
            r#"{"permission":{"*":"allow","task":"deny"}}"#.to_owned(),
        )];
        let oc_secrets = worker_secrets_for_agent(
            &plan,
            Some(AgentKind::OpenCode),
            &vault,
            &|_| false,
            &existing_oc,
            false,
        )
        .unwrap();
        let merged_raw = oc_secrets
            .env
            .iter()
            .find(|(k, _)| k == "OPENCODE_CONFIG_CONTENT")
            .map(|(_, v)| v.as_str().to_owned())
            .expect("OPENCODE_CONFIG_CONTENT set");
        let merged: serde_json::Value = serde_json::from_str(&merged_raw).unwrap();
        assert_eq!(
            merged["provider"]["local"]["options"]["apiKey"],
            "oc-secret-99"
        );
        assert_eq!(merged["permission"]["*"], "allow");
        assert_eq!(merged["permission"]["task"], "deny");
    }
}
