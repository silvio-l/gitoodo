//! Gitoodo's skills in the assistants' skill folders (#995): the bundled `gitoodo-questions` and
//! Agent Desktop's version-matched skills go into every assistant's folder automatically (Claude
//! Code, the shared folder Codex and others read, Gemini CLI); a user's own folder of the same
//! name stays. Frontend paths are never accepted.
use crate::{
    error::CmdError,
    skill,
    skill_package::{self, File, Package, State},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};
use tauri::{AppHandle, Runtime};

const QUESTIONS: Package = Package {
    name: "gitoodo-questions",
    files: &[File {
        name: "SKILL.md",
        content: include_bytes!("../../skill/gitoodo-questions/SKILL.md"),
        executable: false,
    }],
};
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Claude,
    Codex,
    Shared,
    Gemini,
}

/// The folders the automatic rollout serves, in display order.
pub const ROLLOUT: [Target; 3] = [Target::Claude, Target::Shared, Target::Gemini];

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageId {
    Questions,
}
impl PackageId {
    fn package(self) -> &'static Package<'static> {
        match self {
            Self::Questions => &QUESTIONS,
        }
    }
}

/// Invalid environment paths never change the default, and fixtures ignore the environment.
fn target_dir(home: &Path, target: Target, codex_home: Option<&Path>) -> PathBuf {
    let config = match target {
        Target::Claude => home.join(".claude"),
        Target::Shared => home.join(".agents"),
        Target::Gemini => home.join(".gemini"),
        Target::Codex => codex_home
            .filter(|p| {
                p.is_absolute() && !p.components().any(|c| matches!(c, Component::ParentDir))
            })
            .map_or_else(|| home.join(".codex"), Path::to_path_buf),
    };
    config.join("skills")
}
fn directory<R: Runtime>(app: &AppHandle<R>, target: Target) -> Result<PathBuf, CmdError> {
    let home = skill::real_home(app)?;
    #[cfg(not(feature = "test-access"))]
    let codex_home = std::env::var_os("CODEX_HOME").map(PathBuf::from);
    #[cfg(feature = "test-access")]
    let codex_home: Option<PathBuf> = None;
    Ok(target_dir(&home, target, codex_home.as_deref()))
}
fn error(e: std::io::Error) -> CmdError {
    CmdError::Skill(e.kind().to_string())
}
fn same(a: &Path, b: &Path) -> bool {
    a == b
        || fs::canonicalize(a)
            .ok()
            .zip(fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
}
/// Resolve existing ancestors as well, so the review path exposes redirected config folders.
fn real_path(path: &Path) -> PathBuf {
    if let Ok(real) = fs::canonicalize(path) {
        return real;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real_path(parent).join(name),
        _ => path.to_path_buf(),
    }
}

#[derive(Serialize)]
pub struct Entry {
    id: PackageId,
    name: &'static str,
    path: String,
    state: Option<State>,
    managed: bool,
    /// The package folder is a link, e.g. the Claude link of a shared install (#603, #602).
    linked: bool,
}
#[derive(Serialize)]
pub struct Catalog {
    target: Target,
    skills_dir: String,
    access_required: bool,
    packages: Vec<Entry>,
}

fn entries(dir: &Path, accessible: bool) -> Result<Vec<Entry>, CmdError> {
    [PackageId::Questions]
        .into_iter()
        .map(|id| {
            let package = id.package();
            let status = accessible
                .then(|| skill_package::status(dir, package))
                .transpose()
                .map_err(error)?;
            Ok(Entry {
                id,
                name: package.name,
                path: real_path(&dir.join(package.name))
                    .to_string_lossy()
                    .into_owned(),
                state: status.as_ref().map(|s| s.state),
                managed: status.is_some_and(|s| s.managed),
                linked: accessible
                    && fs::symlink_metadata(dir.join(package.name))
                        .is_ok_and(|m| m.file_type().is_symlink()),
            })
        })
        .collect()
}

#[tauri::command]
pub fn skill_catalog(app: AppHandle, target: Target) -> Result<Catalog, CmdError> {
    let dir = directory(&app, target)?;
    match with_access(&app, target, |d| entries(d, true)) {
        Ok(packages) => Ok(Catalog {
            target,
            skills_dir: real_path(&dir).to_string_lossy().into_owned(),
            access_required: false,
            packages,
        }),
        Err(CmdError::Skill(message)) if message == "folder access needed" => Ok(Catalog {
            target,
            skills_dir: real_path(&dir).to_string_lossy().into_owned(),
            access_required: true,
            packages: entries(&dir, false)?,
        }),
        Err(e) => Err(e),
    }
}
/// Installs the bundled skills now (onboarding, the doctor): the same automatic rollout into
/// every assistant's folder; fails when `target` itself could not be written.
#[tauri::command]
pub fn install_skill_package(
    app: AppHandle,
    target: Target,
    package_id: PackageId,
) -> Result<(), CmdError> {
    let package = package_id.package();
    let written = with_access(&app, target, |dir| {
        skill_package::unlink_shared(dir, package.name);
        skill_package::install(dir, package).map_err(error)
    });
    rollout_bundled(&app);
    written
}

/// Whether the assistant of `target` is set up on this computer (its folder exists); the shared
/// folder also serves Codex.
fn serves(home: &Path, target: Target) -> bool {
    match target {
        Target::Claude => home.join(".claude").is_dir(),
        Target::Shared => home.join(".agents").is_dir() || home.join(".codex").is_dir(),
        Target::Gemini => home.join(".gemini").is_dir(),
        Target::Codex => false,
    }
}

/// Copies the bundled skills into every served folder (a user's own folder stays) and removes
/// retired packages; returns the folders that could be written (Agent Desktop's skills go there
/// too). Runs at start, daily and on request.
pub fn rollout_bundled<R: Runtime>(app: &AppHandle<R>) -> Vec<PathBuf> {
    let Ok(home) = skill::real_home(app) else {
        return Vec::new();
    };
    let files: Vec<_> = QUESTIONS
        .files
        .iter()
        .map(|f| (f.name.to_owned(), f.content.to_vec(), f.executable))
        .collect();
    ROLLOUT
        .into_iter()
        .filter(|&target| serves(&home, target))
        .filter_map(|target| {
            with_access(app, target, |dir| {
                if gitoodo_core::worker_setup::place_skill(dir, QUESTIONS.name, &files)
                    == gitoodo_core::worker_setup::Outcome::Failed
                {
                    tracing::warn!(event = "skill_rollout", folder = ?target, "not written");
                }
                gitoodo_core::desktop_rollout::remove_retired(&[dir.to_path_buf()]);
                Ok(dir.to_path_buf())
            })
            .ok()
        })
        .collect()
}

/// One skill in one folder as the skills page shows it.
#[derive(Serialize)]
pub struct SkillState {
    name: String,
    /// `current` (Gitoodo's, up to date), `outdated` (Gitoodo's, updating), `own` (the user's
    /// own folder, kept) or `missing`.
    state: &'static str,
}

/// One assistant's skill folder.
#[derive(Serialize)]
pub struct Folder {
    target: Target,
    path: String,
    /// The store build needs the user's permission for the folder first.
    access_required: bool,
    skills: Vec<SkillState>,
}

fn skill_state(dir: &Path, name: &str) -> &'static str {
    if name == QUESTIONS.name {
        return match skill_package::status(dir, &QUESTIONS) {
            Ok(s) if s.state == State::Missing => "missing",
            Ok(s) if s.state == State::Current => "current",
            Ok(s) if s.managed => "outdated",
            _ => "own",
        };
    }
    match skill_package::ownership(dir, name) {
        skill_package::Ownership::Missing => "missing",
        skill_package::Ownership::Managed => "current",
        skill_package::Ownership::Own => "own",
    }
}

/// The served folders with the state of each skill Gitoodo provides (`names`).
pub fn folders<R: Runtime>(app: &AppHandle<R>, names: &[String]) -> Result<Vec<Folder>, CmdError> {
    let home = skill::real_home(app)?;
    ROLLOUT
        .into_iter()
        .filter(|&target| serves(&home, target))
        .map(|target| {
            let path = real_path(&directory(app, target)?)
                .to_string_lossy()
                .into_owned();
            let skills = with_access(app, target, |dir| {
                Ok(names
                    .iter()
                    .map(|name| SkillState {
                        name: name.clone(),
                        state: skill_state(dir, name),
                    })
                    .collect())
            });
            Ok(match skills {
                Ok(skills) => Folder {
                    target,
                    path,
                    access_required: false,
                    skills,
                },
                Err(_) => Folder {
                    target,
                    path,
                    access_required: true,
                    skills: Vec::new(),
                },
            })
        })
        .collect()
}

/// The name of the bundled skill.
pub const QUESTIONS_NAME: &str = QUESTIONS.name;

fn with_access<R: Runtime, T>(
    app: &AppHandle<R>,
    target: Target,
    f: impl FnOnce(&Path) -> Result<T, CmdError>,
) -> Result<T, CmdError> {
    let dir = directory(app, target)?;
    #[cfg(all(target_os = "macos", feature = "store"))]
    {
        remembered::with_access(app, target, &dir, f)
    }
    #[cfg(not(all(target_os = "macos", feature = "store")))]
    {
        f(&dir)
    }
}

pub fn start_dir<R: Runtime>(app: &AppHandle<R>, target: Target) -> Result<PathBuf, CmdError> {
    let mut start = directory(app, target)?;
    while !start.is_dir() {
        if !start.pop() {
            break;
        }
    }
    Ok(start)
}
pub fn finish_choice<R: Runtime>(
    app: &AppHandle<R>,
    target: Target,
    picked: Option<PathBuf>,
) -> Result<skill::FolderChoice, CmdError> {
    let Some(picked) = picked else {
        return Ok(skill::FolderChoice::Cancelled);
    };
    let dir = directory(app, target)?;
    let home = skill::real_home(app)?;
    if !same(&picked, &dir)
        && !dir.parent().is_some_and(|parent| same(&picked, parent))
        && !(dir.starts_with(&home) && same(&picked, &home))
    {
        return Ok(skill::FolderChoice::Wrong);
    }
    fs::create_dir_all(&dir).map_err(error)?;
    #[cfg(all(target_os = "macos", feature = "store"))]
    remembered::remember(app, target, &dir)?;
    Ok(skill::FolderChoice::Chosen {
        path: real_path(&dir).to_string_lossy().into_owned(),
    })
}

#[cfg(all(target_os = "macos", feature = "store"))]
mod remembered {
    use super::*;
    use tauri::Manager as _;
    fn file<R: Runtime>(app: &AppHandle<R>, target: Target) -> Result<PathBuf, CmdError> {
        let name = match target {
            Target::Claude => "claude",
            Target::Codex => "codex",
            Target::Shared => "shared",
            Target::Gemini => "gemini",
        };
        Ok(crate::app_dirs::config_dir(app)
            .map_err(|_| CmdError::Skill("config folder not found".into()))?
            .join(format!("skill-catalog-{name}.bookmark")))
    }
    pub fn remember<R: Runtime>(
        app: &AppHandle<R>,
        target: Target,
        dir: &Path,
    ) -> Result<(), CmdError> {
        let bytes = gitoodo_scoped_folder::create(dir)
            .map_err(|_| CmdError::Skill("folder access needed".into()))?;
        let file = file(app, target)?;
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).map_err(error)?;
        }
        fs::write(file, bytes).map_err(error)
    }
    pub fn with_access<R: Runtime, T>(
        app: &AppHandle<R>,
        target: Target,
        expected: &Path,
        f: impl FnOnce(&Path) -> Result<T, CmdError>,
    ) -> Result<T, CmdError> {
        let needs_panel = || CmdError::Skill("folder access needed".into());
        let file = file(app, target)?;
        let bytes = fs::read(&file).map_err(|_| needs_panel())?;
        let resolved = gitoodo_scoped_folder::resolve(&bytes).map_err(|_| needs_panel())?;
        if !same(&resolved.path, expected) {
            fs::remove_file(file).ok();
            return Err(needs_panel());
        }
        if resolved.stale {
            remember(app, target, &resolved.path)?;
        }
        // Keep the resolved bookmark guard alive throughout the filesystem operation.
        f(&resolved.path)
    }
}

/// Skills sent with a worker setup. Desktop control comes from Agent Desktop itself, whose
/// version-matched skills the worker extracts after installing it.
pub(crate) fn worker_packages() -> Vec<gitoodo_core::worker_setup::Skill> {
    [QUESTIONS]
        .iter()
        .map(gitoodo_core::worker_setup::Skill::from_package)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_targets_and_codex_override() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        for (target, folder) in [
            (Target::Claude, ".claude"),
            (Target::Codex, ".codex"),
            (Target::Shared, ".agents"),
            (Target::Gemini, ".gemini"),
        ] {
            assert_eq!(
                target_dir(home, target, None),
                home.join(folder).join("skills")
            );
        }
        let custom = home.join("custom");
        assert_eq!(
            target_dir(home, Target::Codex, Some(&custom)),
            custom.join("skills")
        );
        for invalid in [Path::new("relative"), Path::new("/a/../b")] {
            assert_eq!(
                target_dir(home, Target::Codex, Some(invalid)),
                home.join(".codex/skills")
            );
        }
    }
}
