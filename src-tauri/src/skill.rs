//! Installs the bundled agent skill `gitoodo-questions` into `~/.claude/skills/`.
//!
//! This is the only place the app writes outside its own folders. The UI asks for confirmation
//! before calling `install_skill` or `remove_skill`; both touch nothing but the skill's folder.

use crate::error::CmdError;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Runtime};

/// Folder name of the skill, below `~/.claude/skills/`.
pub const SKILL_NAME: &str = "gitoodo-questions";

/// The skill as shipped in the repo (`skill/gitoodo-questions`), bundled at build time.
const SKILL_FILES: &[(&str, &str)] = &[(
    "SKILL.md",
    include_str!("../../skill/gitoodo-questions/SKILL.md"),
)];

/// The question-format section for `AGENTS.md` (Codex and other agents), bundled at build time.
const AGENTS_SECTION: &str = include_str!("../../skill/agents-section.md");

/// The `AGENTS.md` section for the "copy" button; nothing is written to disk.
#[tauri::command]
#[must_use]
pub fn agents_md_section() -> String {
    AGENTS_SECTION.to_owned()
}

/// Markers around the section in a repo's `AGENTS.md`, so a later write replaces only it (#569).
const AGENTS_START: &str = "<!-- gitoodo:agents:start -->";
const AGENTS_END: &str = "<!-- gitoodo:agents:end -->";
/// File name of the agent instructions in a repo's local copy.
pub const AGENTS_FILE: &str = "AGENTS.md";

/// State of the Gitoodo section in a local copy's `AGENTS.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentsMdState {
    /// No `AGENTS.md`, or one without the Gitoodo section.
    Missing,
    /// The section is there but differs from the bundled one.
    Outdated,
    Current,
}

/// The marked block as written into `AGENTS.md`.
fn agents_block(section: &str) -> String {
    format!("{AGENTS_START}\n{}\n{AGENTS_END}", section.trim_end())
}

/// Byte range of the marked block in `text`, end marker included.
fn block_range(text: &str) -> Option<(usize, usize)> {
    let start = text.find(AGENTS_START)?;
    let end = text[start..].find(AGENTS_END)? + start + AGENTS_END.len();
    Some((start, end))
}

/// How `text` (the file's content, `None` when absent) relates to `section`.
#[must_use]
pub fn agents_md_state(text: Option<&str>, section: &str) -> AgentsMdState {
    match text.and_then(|t| block_range(t).map(|(s, e)| &t[s..e])) {
        None => AgentsMdState::Missing,
        Some(block) if block == agents_block(section) => AgentsMdState::Current,
        Some(_) => AgentsMdState::Outdated,
    }
}

/// `text` with the marked block replaced, or appended after a blank line; everything outside the
/// markers is kept as it is.
#[must_use]
pub fn upsert_agents_section(text: Option<&str>, section: &str) -> String {
    let block = agents_block(section);
    match text {
        None => format!("{block}\n"),
        Some(t) => match block_range(t) {
            Some((s, e)) => format!("{}{block}{}", &t[..s], &t[e..]),
            None if t.trim().is_empty() => format!("{block}\n"),
            None => format!("{}\n\n{block}\n", t.trim_end()),
        },
    }
}

/// Reads `<dir>/AGENTS.md`; a missing file is `None`.
fn read_agents(dir: &Path) -> Result<Option<String>, CmdError> {
    match fs::read_to_string(dir.join(AGENTS_FILE)) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io_err(&err)),
    }
}

/// State of the bundled section in `<dir>/AGENTS.md`.
///
/// # Errors
/// The file exists but cannot be read.
pub fn agents_status(dir: &Path) -> Result<AgentsMdState, CmdError> {
    Ok(agents_md_state(
        read_agents(dir)?.as_deref(),
        AGENTS_SECTION,
    ))
}

/// Writes the bundled section into `<dir>/AGENTS.md` (created when missing). Refuses a linked
/// file, so nothing outside the copy is written through it.
///
/// # Errors
/// `dir` is not a folder, the file is a link, or an I/O failure.
pub fn write_agents(dir: &Path) -> Result<(), CmdError> {
    if !dir.is_dir() {
        return Err(CmdError::Skill("local copy missing".to_owned()));
    }
    let file = dir.join(AGENTS_FILE);
    if fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(CmdError::Skill("AGENTS.md is a link".to_owned()));
    }
    let next = upsert_agents_section(read_agents(dir)?.as_deref(), AGENTS_SECTION);
    fs::write(&file, next).map_err(|e| io_err(&e))
}

/// `<skills folder>/gitoodo-questions`.
fn skill_dir(skills: &Path) -> PathBuf {
    skills.join(SKILL_NAME)
}

fn io_err(err: &std::io::Error) -> CmdError {
    tracing::warn!(event = "integration_error", integration = "skill", error = %err.kind(), "skill installation step failed");
    CmdError::Skill(err.kind().to_string())
}

/// True when the skill's `SKILL.md` exists in the skills folder `skills`.
#[must_use]
pub fn is_installed(skills: &Path) -> bool {
    skill_dir(skills).join("SKILL.md").is_file()
}

/// Writes the bundled files, replacing an older copy of the same files.
///
/// # Errors
/// I/O failure (the text names the error kind, not the path).
pub fn install(skills: &Path) -> Result<(), CmdError> {
    let dir = skill_dir(skills);
    // A link in the skill's place belongs to the user (or another tool): never write through it.
    if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(CmdError::Skill("skill folder is a link".to_owned()));
    }
    fs::create_dir_all(&dir).map_err(|e| io_err(&e))?;
    for (name, content) in SKILL_FILES {
        let file = dir.join(name);
        // Replace a linked file by a real one instead of overwriting the link's target.
        if fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_symlink()) {
            fs::remove_file(&file).map_err(|e| io_err(&e))?;
        }
        fs::write(&file, content).map_err(|e| io_err(&e))?;
    }
    Ok(())
}

/// Deletes the skill folder (a symlink is unlinked, never followed). Missing is fine.
///
/// # Errors
/// I/O failure.
pub fn remove(skills: &Path) -> Result<(), CmdError> {
    let dir = skill_dir(skills);
    match fs::symlink_metadata(&dir) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_err(&err)),
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(&dir).map_err(|e| io_err(&e)),
        Ok(_) => fs::remove_file(&dir).map_err(|e| io_err(&e)),
    }
}

/// Name of Claude Code's config folder in the home folder.
const CLAUDE_DIR_NAME: &str = ".claude";
/// Name of its skills folder.
const SKILLS_DIR_NAME: &str = "skills";

/// `<home>/.claude/skills`.
#[must_use]
pub fn default_skills_dir(home: &Path) -> PathBuf {
    home.join(CLAUDE_DIR_NAME).join(SKILLS_DIR_NAME)
}

fn named(path: &Path, name: &str) -> bool {
    path.file_name().is_some_and(|n| n == name)
}

/// True for `<anything>/.claude/skills`.
#[must_use]
pub fn is_skills_dir(path: &Path) -> bool {
    named(path, SKILLS_DIR_NAME)
        && path
            .parent()
            .is_some_and(|p| named(p, CLAUDE_DIR_NAME) || named(p, ".agents"))
}

/// The skills folder for a folder the user picked in the open panel. Tolerant towards the three
/// natural picks: the home folder, `.claude` and `skills` itself. Anything else is rejected, not
/// used as given: a skill in a random folder is never found by Claude Code and would only look
/// installed. `None` means "wrong folder"; the caller shows a clear message and asks again.
#[must_use]
pub fn resolve_skills_dir(picked: &Path, home: &Path) -> Option<PathBuf> {
    if picked == home {
        Some(default_skills_dir(home))
    } else if named(picked, CLAUDE_DIR_NAME) || named(picked, ".agents") {
        Some(picked.join(SKILLS_DIR_NAME))
    } else if is_skills_dir(picked) {
        Some(picked.to_path_buf())
    } else {
        None
    }
}

/// True when both paths exist and point to the same folder once links are resolved.
fn same_folder(a: &Path, b: &Path) -> bool {
    fs::canonicalize(a)
        .ok()
        .zip(fs::canonicalize(b).ok())
        .is_some_and(|(x, y)| x == y)
}

/// Like [`resolve_skills_dir`], but also understands links: when `~/.claude` or `~/.claude/skills`
/// is a symlink, the open panel returns the link's target, whose name says nothing. Such a pick
/// is recognised by what it resolves to. Only the three natural folders are accepted this way.
#[must_use]
pub fn resolve_picked_skills_dir(picked: &Path, home: &Path) -> Option<PathBuf> {
    resolve_skills_dir(picked, home).or_else(|| {
        let claude = home.join(CLAUDE_DIR_NAME);
        if same_folder(picked, home) {
            Some(default_skills_dir(home))
        } else if same_folder(picked, &claude) || same_folder(picked, &home.join(".agents")) {
            Some(picked.join(SKILLS_DIR_NAME))
        } else if same_folder(picked, &default_skills_dir(home))
            || same_folder(picked, &home.join(".agents/skills"))
        {
            Some(picked.to_path_buf())
        } else {
            None
        }
    })
}

/// True when `path` may be used as the skills folder: `<anything>/.claude/skills`, or whatever
/// `<home>/.claude/skills` resolves to (a symlinked `skills` or `.claude`).
#[must_use]
pub fn is_valid_skills_dir(path: &Path, home: &Path) -> bool {
    is_skills_dir(path)
        || same_folder(path, &default_skills_dir(home))
        || same_folder(path, &home.join(".agents/skills"))
}

/// Where the open panel starts: `<home>/.claude/skills`, else `<home>/.claude`, else the home
/// folder. `is_dir` tells which folders exist.
#[must_use]
pub fn panel_start_dir(home: &Path, is_dir: impl Fn(&Path) -> bool) -> PathBuf {
    let skills = default_skills_dir(home);
    if is_dir(&skills) {
        return skills;
    }
    let claude = home.join(CLAUDE_DIR_NAME);
    if is_dir(&claude) {
        claude
    } else {
        home.to_path_buf()
    }
}

/// The one-line shell command that installs the skill without the app: it carries the bundled
/// files as base64 (no network, no tokens), so it works offline and anywhere in a Terminal. All
/// interpolated values are fixed names or base64, so quoting cannot be broken.
#[must_use]
pub fn install_command(files: &[(&str, &str)]) -> String {
    use base64::Engine as _;
    let dir = format!("\"$HOME/.claude/skills/{SKILL_NAME}\"");
    let mut command = format!("mkdir -p {dir}");
    for (name, content) in files {
        let encoded = base64::engine::general_purpose::STANDARD.encode(content);
        command.push_str(&format!(
            " && printf '%s' '{encoded}' | base64 -D > {dir}/{name}"
        ));
    }
    command
}

/// The install command for the bundled skill, for the "copy Terminal command" button.
#[tauri::command]
#[must_use]
pub fn skill_install_command() -> String {
    install_command(SKILL_FILES)
}

/// The real home folder. In the sandboxed store build `$HOME` (and Tauri's `home_dir`) points into
/// the app container, so the passwd entry is asked instead.
pub(crate) fn real_home<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, CmdError> {
    // Test access build (#220): an empty fixture home, so the real `~/.claude` is never touched.
    #[cfg(feature = "test-access")]
    return crate::app_dirs::config_dir(app)
        .map(|dir| dir.join(crate::test_access::FIXTURE_HOME))
        .map_err(|_| CmdError::Skill("home folder not found".to_owned()));
    #[cfg(not(feature = "test-access"))]
    real_home_of_user(app)
}

#[cfg(not(feature = "test-access"))]
fn real_home_of_user<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, CmdError> {
    use tauri::Manager as _;
    #[cfg(target_os = "macos")]
    if let Ok(Some(user)) = nix::unistd::User::from_uid(nix::unistd::Uid::current()) {
        return Ok(user.dir);
    }
    app.path()
        .home_dir()
        .map_err(|_| CmdError::Skill("home folder not found".to_owned()))
}

/// Remembered access to the skills folder (store build on macOS): the picked folder is kept as a
/// security-scoped bookmark in the app's config folder, so the user is asked only once.
#[cfg(all(target_os = "macos", feature = "store"))]
mod remembered {
    use super::{CmdError, Path, PathBuf, Runtime, fs, real_home};
    use tauri::{AppHandle, Manager as _};

    const FILE: &str = "skill-folder.bookmark";

    fn file<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
        Some(crate::app_dirs::config_dir(app).ok()?.join(FILE))
    }

    /// Stores a bookmark for the freshly picked skills folder.
    pub fn remember<R: Runtime>(app: &AppHandle<R>, skills: &Path) {
        let (Some(file), Ok(bytes)) = (file(app), gitoodo_scoped_folder::create(skills)) else {
            tracing::warn!(
                event = "integration_error",
                integration = "skill",
                "folder bookmark not stored"
            );
            return;
        };
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).ok();
        }
        if fs::write(&file, bytes).is_err() {
            tracing::warn!(
                event = "integration_error",
                integration = "skill",
                "folder bookmark not written"
            );
        }
    }

    fn forget<R: Runtime>(app: &AppHandle<R>) {
        if let Some(file) = file(app) {
            fs::remove_file(file).ok();
        }
    }

    /// Runs `f` with access to the remembered folder; a missing, stale or refused bookmark is
    /// dropped and reported as "needs the panel".
    pub fn with_access<R: Runtime, T>(
        app: &AppHandle<R>,
        f: impl FnOnce(&Path) -> Result<T, CmdError>,
    ) -> Result<T, CmdError> {
        let needs_panel = || CmdError::Skill("folder access needed".to_owned());
        let bytes = file(app)
            .and_then(|f| fs::read(f).ok())
            .ok_or_else(needs_panel)?;
        let home = real_home(app)?;
        match gitoodo_scoped_folder::resolve(&bytes) {
            Ok(resolved) if super::is_valid_skills_dir(&resolved.path, &home) => {
                if resolved.stale {
                    remember(app, &resolved.path);
                }
                f(&resolved.path)
            }
            _ => {
                forget(app);
                Err(needs_panel())
            }
        }
    }
}

/// Runs `f` with the skills folder: the one just picked (`picked`), else the remembered one
/// (store build on macOS), else `~/.claude/skills`.
fn with_skills_dir<R: Runtime, T>(
    app: &AppHandle<R>,
    picked: Option<&str>,
    f: impl FnOnce(&Path) -> Result<T, CmdError>,
) -> Result<T, CmdError> {
    if let Some(dir) = picked {
        let dir = Path::new(dir);
        if !is_valid_skills_dir(dir, &real_home(app)?) {
            return Err(CmdError::Skill("not a skills folder".to_owned()));
        }
        return f(dir);
    }
    #[cfg(all(target_os = "macos", feature = "store"))]
    {
        remembered::with_access(app, f)
    }
    #[cfg(not(all(target_os = "macos", feature = "store")))]
    {
        f(&default_skills_dir(&real_home(app)?))
    }
}

#[tauri::command]
pub fn skill_status(app: AppHandle, skills_dir: Option<String>) -> Result<bool, CmdError> {
    match with_skills_dir(&app, skills_dir.as_deref(), |d| Ok(is_installed(d))) {
        // Store build without remembered access: not installed as far as we can see.
        Err(CmdError::Skill(m)) if m == "folder access needed" => Ok(false),
        other => other,
    }
}

/// Called only after the user confirmed it in the settings. `skills_dir` is the folder returned
/// by `choose_claude_dir`; without it the remembered folder (store build) or `~/.claude/skills`.
#[tauri::command]
pub fn install_skill(app: AppHandle, skills_dir: Option<String>) -> Result<(), CmdError> {
    with_skills_dir(&app, skills_dir.as_deref(), install)
}

/// Called only after the user confirmed it in the settings.
#[tauri::command]
pub fn remove_skill(app: AppHandle, skills_dir: Option<String>) -> Result<(), CmdError> {
    with_skills_dir(&app, skills_dir.as_deref(), remove)
}

/// True when the store build still has working access to the skills folder, so the UI can skip
/// the open panel.
#[tauri::command]
#[must_use]
pub fn skill_folder_known(app: AppHandle) -> bool {
    #[cfg(all(target_os = "macos", feature = "store"))]
    {
        remembered::with_access(&app, |_| Ok(())).is_ok()
    }
    #[cfg(not(all(target_os = "macos", feature = "store")))]
    {
        let _ = app;
        false
    }
}

/// What the folder panel returned, for the UI.
#[derive(serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FolderChoice {
    /// The skills folder to hand to the install/remove commands.
    Chosen {
        path: String,
    },
    /// The user picked a folder that is neither home, `.claude` nor `skills`.
    Wrong,
    Cancelled,
}

/// Turns the picked folder into the skills folder (created when missing), remembers it in the
/// store build and reports the result.
pub fn finish_choice<R: Runtime>(
    app: &AppHandle<R>,
    picked: Option<PathBuf>,
) -> Result<FolderChoice, CmdError> {
    let Some(picked) = picked else {
        return Ok(FolderChoice::Cancelled);
    };
    let home = real_home(app)?;
    let Some(skills) = resolve_picked_skills_dir(&picked, &home) else {
        return Ok(FolderChoice::Wrong);
    };
    fs::create_dir_all(&skills).map_err(|e| io_err(&e))?;
    #[cfg(all(target_os = "macos", feature = "store"))]
    remembered::remember(app, &skills);
    let path = skills
        .into_os_string()
        .into_string()
        .map_err(|_| CmdError::Skill("path is not valid text".to_owned()))?;
    Ok(FolderChoice::Chosen { path })
}

/// Start folder of the panel for the real home.
pub fn start_dir<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    let home = real_home(app).unwrap_or_default();
    panel_start_dir(&home, Path::is_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_status_remove_roundtrip() {
        let skills = tempfile::tempdir().unwrap();
        assert!(!is_installed(skills.path()));
        remove(skills.path()).unwrap();

        install(skills.path()).unwrap();
        assert!(is_installed(skills.path()));
        let written = fs::read_to_string(skills.path().join("gitoodo-questions/SKILL.md")).unwrap();
        assert!(written.contains("name: gitoodo-questions"));
        install(skills.path()).unwrap();

        remove(skills.path()).unwrap();
        assert!(!is_installed(skills.path()));
        assert!(skills.path().is_dir());
    }

    #[test]
    fn skill_and_agents_section_link_the_public_spec() {
        let url = gitoodo_core::question::QUESTION_FORMAT_URL;
        for (name, text) in [
            ("SKILL.md", SKILL_FILES[0].1),
            ("AGENTS.md", AGENTS_SECTION),
        ] {
            assert!(text.contains(url), "{name} lacks {url}");
            assert!(
                !text.contains("`docs/question-format.md` in the Gitoodo repo"),
                "{name} still points into the repo"
            );
        }
    }

    #[test]
    fn agents_section_is_upserted_between_markers() {
        let s = "## Section\n\nbody\n";
        assert_eq!(agents_md_state(None, s), AgentsMdState::Missing);
        let fresh = upsert_agents_section(None, s);
        assert_eq!(agents_md_state(Some(&fresh), s), AgentsMdState::Current);

        let own = "# Repo rules\n\nKeep this.\n";
        assert_eq!(agents_md_state(Some(own), s), AgentsMdState::Missing);
        let appended = upsert_agents_section(Some(own), s);
        assert!(
            appended.starts_with("# Repo rules\n\nKeep this.\n\n<!-- gitoodo:agents:start -->")
        );
        assert_eq!(agents_md_state(Some(&appended), s), AgentsMdState::Current);

        let newer = "## Section\n\nnew body\n";
        let with_tail = format!("{appended}\n## Later\n");
        assert_eq!(
            agents_md_state(Some(&with_tail), newer),
            AgentsMdState::Outdated
        );
        let replaced = upsert_agents_section(Some(&with_tail), newer);
        assert!(replaced.starts_with("# Repo rules\n\nKeep this.\n\n"));
        assert!(replaced.ends_with("<!-- gitoodo:agents:end -->\n\n## Later\n"));
        assert!(!replaced.contains("\nbody\n"));
        assert_eq!(
            agents_md_state(Some(&replaced), newer),
            AgentsMdState::Current
        );
        // A second write changes nothing.
        assert_eq!(upsert_agents_section(Some(&replaced), newer), replaced);
    }

    #[test]
    fn agents_md_is_written_into_the_copy() {
        let copy = tempfile::tempdir().unwrap();
        assert_eq!(agents_status(copy.path()).unwrap(), AgentsMdState::Missing);
        write_agents(copy.path()).unwrap();
        assert_eq!(agents_status(copy.path()).unwrap(), AgentsMdState::Current);
        assert!(write_agents(&copy.path().join("absent")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn agents_md_link_is_not_written_through() {
        let copy = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join("x.md"), "keep").unwrap();
        std::os::unix::fs::symlink(other.path().join("x.md"), copy.path().join(AGENTS_FILE))
            .unwrap();
        assert!(write_agents(copy.path()).is_err());
        assert_eq!(
            fs::read_to_string(other.path().join("x.md")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn picked_folder_resolves_to_the_skills_folder() {
        let home = Path::new("/Users/x");
        let skills = PathBuf::from("/Users/x/.claude/skills");
        assert_eq!(resolve_skills_dir(home, home), Some(skills.clone()));
        assert_eq!(
            resolve_skills_dir(Path::new("/Users/x/"), home),
            Some(skills.clone())
        );
        assert_eq!(
            resolve_skills_dir(Path::new("/Users/x/.claude"), home),
            Some(skills.clone())
        );
        assert_eq!(resolve_skills_dir(&skills, home), Some(skills.clone()));
    }

    #[test]
    fn other_folders_are_rejected() {
        let home = Path::new("/Users/x");
        for other in [
            "/Users/x/Documents",
            "/Users/x/skills",
            "/Users/y",
            "/",
            "/Users/x/.claude/skills/gitoodo-questions",
        ] {
            assert_eq!(resolve_skills_dir(Path::new(other), home), None, "{other}");
        }
    }

    #[test]
    fn skills_dir_must_sit_in_an_agent_discovery_folder() {
        assert!(is_skills_dir(Path::new("/Users/x/.agents/skills")));
        assert_eq!(
            resolve_skills_dir(Path::new("/Users/x/.agents"), Path::new("/Users/x")),
            Some(PathBuf::from("/Users/x/.agents/skills"))
        );
        assert!(is_skills_dir(Path::new("/Users/x/.claude/skills")));
        assert!(!is_skills_dir(Path::new("/Users/x/skills")));
        assert!(!is_skills_dir(Path::new("/Users/x/.claude")));
    }

    #[test]
    fn panel_starts_at_the_deepest_existing_folder() {
        let home = Path::new("/Users/x");
        let skills = PathBuf::from("/Users/x/.claude/skills");
        let claude = PathBuf::from("/Users/x/.claude");
        assert_eq!(
            panel_start_dir(home, |p| p == skills || p == claude),
            skills
        );
        assert_eq!(panel_start_dir(home, |p| p == claude), claude);
        assert_eq!(panel_start_dir(home, |_| false), home);
    }

    #[test]
    fn install_command_is_one_quoted_line_without_secrets() {
        use base64::Engine as _;
        let command = install_command(SKILL_FILES);
        assert!(!command.contains('\n'));
        assert!(
            command.starts_with(
                "mkdir -p \"$HOME/.claude/skills/gitoodo-questions\" && printf '%s' '"
            )
        );
        assert!(
            command.ends_with("| base64 -D > \"$HOME/.claude/skills/gitoodo-questions\"/SKILL.md")
        );
        let encoded = base64::engine::general_purpose::STANDARD.encode(SKILL_FILES[0].1);
        assert!(command.contains(&encoded));
    }

    #[test]
    fn remove_leaves_other_skills_alone() {
        let skills = tempfile::tempdir().unwrap();
        let other = skills.path().join("other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("SKILL.md"), "x").unwrap();
        install(skills.path()).unwrap();
        remove(skills.path()).unwrap();
        assert!(other.join("SKILL.md").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_skill_folder_is_unlinked_not_followed() {
        let skills = tempfile::tempdir().unwrap();
        let target = skills.path().join("elsewhere");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("SKILL.md"), "keep").unwrap();
        std::os::unix::fs::symlink(&target, skill_dir(skills.path())).unwrap();
        remove(skills.path()).unwrap();
        assert!(target.join("SKILL.md").is_file());
        assert!(!is_installed(skills.path()));
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_skills_or_claude_folder_is_recognised() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let (home, store) = (root.path().join("home"), root.path().join("store"));

        // `~/.claude/skills` -> some other folder.
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(store.join("cs")).unwrap();
        symlink(store.join("cs"), default_skills_dir(&home)).unwrap();
        let target = fs::canonicalize(store.join("cs")).unwrap();
        assert_eq!(
            resolve_picked_skills_dir(&target, &home),
            Some(target.clone())
        );
        assert!(is_valid_skills_dir(&target, &home));
        let home_real = fs::canonicalize(&home).unwrap();
        assert_eq!(
            resolve_picked_skills_dir(&home_real, &home),
            Some(default_skills_dir(&home))
        );
        install(&target).unwrap();
        assert!(is_installed(&default_skills_dir(&home)));
        remove(&default_skills_dir(&home)).unwrap();
        assert!(!is_installed(&target));
        assert!(target.is_dir());

        // `~/.claude` -> some other folder.
        let home2 = root.path().join("home2");
        fs::create_dir_all(store.join("cl/skills")).unwrap();
        fs::create_dir_all(&home2).unwrap();
        symlink(store.join("cl"), home2.join(".claude")).unwrap();
        let claude = fs::canonicalize(store.join("cl")).unwrap();
        assert_eq!(
            resolve_picked_skills_dir(&claude, &home2),
            Some(claude.join("skills"))
        );
        assert!(is_valid_skills_dir(&claude.join("skills"), &home2));

        // Unrelated folders stay rejected.
        assert_eq!(resolve_picked_skills_dir(&store, &home), None);
        assert!(!is_valid_skills_dir(&store, &home));
    }

    #[cfg(unix)]
    #[test]
    fn install_never_writes_through_links_of_other_skills() {
        use std::os::unix::fs::symlink;
        let skills = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join("SKILL.md"), "other").unwrap();

        // The skill's folder is a link: refuse, leave the target alone.
        symlink(other.path(), skill_dir(skills.path())).unwrap();
        assert!(install(skills.path()).is_err());
        assert_eq!(
            fs::read_to_string(other.path().join("SKILL.md")).unwrap(),
            "other"
        );
        remove(skills.path()).unwrap();
        assert!(other.path().join("SKILL.md").is_file());

        // The skill's file is a link: replaced, the target stays untouched.
        fs::create_dir_all(skill_dir(skills.path())).unwrap();
        symlink(
            other.path().join("SKILL.md"),
            skill_dir(skills.path()).join("SKILL.md"),
        )
        .unwrap();
        install(skills.path()).unwrap();
        assert_eq!(
            fs::read_to_string(other.path().join("SKILL.md")).unwrap(),
            "other"
        );
        assert!(is_installed(skills.path()));
    }
}
