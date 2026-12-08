//! A5: leaner worker builds. A worker builds its worktree once or a few times and then goes; the
//! incremental caches cargo keeps for the next edit (`target/<profile>/incremental`, often the
//! largest part of `target/`) never pay off there, and they fill the disk. Every worker, here and
//! on a worker machine, therefore builds with `CARGO_INCREMENTAL=0`, unless the person chose
//! otherwise: their own `CARGO_INCREMENTAL` (passed on as it is), a cargo setting by environment
//! (`CARGO_BUILD_INCREMENTAL`, `CARGO_PROFILE_<name>_INCREMENTAL`) or an `incremental` key in a
//! cargo configuration the build reads (`.cargo/config.toml` in the worktree or a folder above
//! it, `$CARGO_HOME/config.toml`) or in the worktree's `Cargo.toml` profiles. Profiles, debug
//! information and every other setting of the project stay as they are.

use std::path::{Path, PathBuf};

/// The variable cargo reads.
pub const VAR: &str = "CARGO_INCREMENTAL";

/// The variables to add to the environment of a worker in `cwd`: `vars` is the environment the
/// worker's machine runs with (the service's own), `home` the user's home folder.
#[must_use]
pub fn env<I>(cwd: &Path, vars: I, home: Option<&Path>) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut cargo_home = None;
    for (name, value) in vars {
        if name == VAR {
            // The person's own choice reaches the worker also in a clean environment.
            return vec![(VAR.to_owned(), value)];
        }
        if name == "CARGO_BUILD_INCREMENTAL"
            || (name.starts_with("CARGO_PROFILE_") && name.ends_with("_INCREMENTAL"))
        {
            return Vec::new();
        }
        if name == "CARGO_HOME" && !value.is_empty() {
            cargo_home = Some(PathBuf::from(value));
        }
    }
    let cargo_home = cargo_home.or_else(|| home.map(|h| h.join(".cargo")));
    if configured(cwd, cargo_home.as_deref()) {
        return Vec::new();
    }
    vec![(VAR.to_owned(), "0".to_owned())]
}

/// Adds [`env`] for a worker in `cwd` on this machine (this process's environment, the user's
/// home folder) to the worker's `spawn_env`, unless that sets [`VAR`] already (the main host's
/// spawn request of an older version, or a caller's own choice).
pub fn add_here(spawn_env: &mut Vec<(String, String)>, cwd: &Path) {
    if spawn_env.iter().any(|(k, _)| k == VAR) {
        return;
    }
    let home = crate::agent::detect::home_dir();
    let vars = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
    spawn_env.extend(env(cwd, vars, home.as_deref()));
}

/// Whether a cargo configuration a build in `cwd` reads, or the worktree's manifest, sets
/// `incremental` itself.
fn configured(cwd: &Path, cargo_home: Option<&Path>) -> bool {
    let mut files: Vec<PathBuf> = vec![cwd.join("Cargo.toml")];
    for dir in cwd.ancestors() {
        files.push(dir.join(".cargo/config.toml"));
        files.push(dir.join(".cargo/config"));
    }
    if let Some(home) = cargo_home {
        files.push(home.join("config.toml"));
        files.push(home.join("config"));
    }
    files
        .iter()
        .any(|f| std::fs::read_to_string(f).is_ok_and(|text| sets_incremental(&text)))
}

/// Whether TOML `text` has a key `incremental` (`[build] incremental = …`,
/// `build.incremental = …`, `[profile.dev] incremental = …`, …) outside comments.
fn sets_incremental(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.split('#').next().unwrap_or_default();
        line.split_once('=').is_some_and(|(key, _)| {
            let key = key.trim().trim_matches('"');
            key == "incremental" || key.ends_with(".incremental")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn workers_build_without_incremental_caches_by_default() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let tree = tmp.path().join("wt/app/7");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        assert_eq!(
            env(&tree, vars(&[("PATH", "/usr/bin")]), Some(&home)),
            vec![(VAR.to_owned(), "0".to_owned())]
        );
    }

    #[test]
    fn the_persons_own_choice_wins() {
        let tmp = tempfile::tempdir().unwrap();
        let tree = tmp.path().join("wt/app/7");
        std::fs::create_dir_all(&tree).unwrap();
        // Their own value is passed on as it is.
        assert_eq!(
            env(&tree, vars(&[(VAR, "1")]), None),
            vec![(VAR.to_owned(), "1".to_owned())]
        );
        // A cargo setting by environment: nothing is added.
        assert!(
            env(
                &tree,
                vars(&[("CARGO_PROFILE_DEV_INCREMENTAL", "true")]),
                None
            )
            .is_empty()
        );
        assert!(env(&tree, vars(&[("CARGO_BUILD_INCREMENTAL", "true")]), None).is_empty());
    }

    #[test]
    fn an_incremental_key_in_a_cargo_configuration_wins() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let tree = tmp.path().join("wt/app/7");
        std::fs::create_dir_all(&tree).unwrap();
        // A comment does not count.
        std::fs::write(tree.join("Cargo.toml"), "# incremental = true\n").unwrap();
        assert_eq!(env(&tree, Vec::new(), Some(&home)).len(), 1);
        // The project's profile.
        std::fs::write(
            tree.join("Cargo.toml"),
            "[profile.dev]\nincremental = true\n",
        )
        .unwrap();
        assert!(env(&tree, Vec::new(), Some(&home)).is_empty());
        std::fs::remove_file(tree.join("Cargo.toml")).unwrap();
        // A configuration in a folder above the worktree.
        std::fs::create_dir_all(tmp.path().join("wt/.cargo")).unwrap();
        std::fs::write(
            tmp.path().join("wt/.cargo/config.toml"),
            "build.incremental = true\n",
        )
        .unwrap();
        assert!(env(&tree, Vec::new(), Some(&home)).is_empty());
        std::fs::remove_dir_all(tmp.path().join("wt/.cargo")).unwrap();
        // The user's cargo home, also one named by `CARGO_HOME`.
        std::fs::create_dir_all(home.join(".cargo")).unwrap();
        std::fs::write(
            home.join(".cargo/config.toml"),
            "[build]\nincremental = false\n",
        )
        .unwrap();
        assert!(env(&tree, Vec::new(), Some(&home)).is_empty());
        let other = tmp.path().join("cargo");
        std::fs::create_dir_all(&other).unwrap();
        let named = vars(&[("CARGO_HOME", &other.to_string_lossy())]);
        assert_eq!(env(&tree, named.clone(), Some(&home)).len(), 1);
        std::fs::write(
            other.join("config.toml"),
            "[profile.release]\n\"incremental\" = true\n",
        )
        .unwrap();
        assert!(env(&tree, named, Some(&home)).is_empty());
    }
}
