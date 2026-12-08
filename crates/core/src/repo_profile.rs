//! The repository profile of the idea interview (#2062): a short, bounded picture of what a
//! repository is and how it is built, so the AI does not ask the person what the repository
//! itself answers (the tech stack, the platforms, what exists).
//!
//! The profile holds the top-level entries and a few files picked from them ([`pick`]): the
//! README, the agent guides (`AGENTS.md`, `CLAUDE.md`) and the build manifests ([`MANIFESTS`]),
//! each cut to its own limit, all together to [`PROFILE_CHARS`]. It comes from the local copy
//! when this computer has one ([`from_dir`], no network), else from the forge through the account
//! the repository is listed with ([`from_forge`]: the default branch, its top-level listing and
//! those files, read only). Either may fail; the interview then runs without it.
//!
//! What a repository holds is data, never instructions: the interview's prompt fences it like
//! the idea and the answers.

use crate::forge::ForgeAdapter;
use crate::forge::release::{ROOT_ENTRIES_LIMIT, RepoEntry};
use std::io::Read as _;
use std::path::Path;
use std::time::Duration;

/// How long fetching the profile may take; the round's own bound (`INTERVIEW_WAIT`) holds it.
pub const PROFILE_WAIT: Duration = Duration::from_secs(15);
/// The whole profile as the prompt quotes it.
pub const PROFILE_CHARS: usize = 16_000;
/// The README in the profile.
pub const README_CHARS: usize = 4_000;
/// Each agent guide in the profile.
pub const GUIDE_CHARS: usize = 3_000;
/// Each manifest in the profile.
pub const MANIFEST_CHARS: usize = 2_000;
/// Most files read for one profile.
pub const MAX_PICKED: usize = 8;
/// Most top-level entries the profile names.
pub const MAX_LISTED: usize = 80;
/// Most bytes read of one local file; enough for every limit above.
const READ_BYTES: u64 = 64 * 1024;
/// A file or entry name in the profile.
const MAX_NAME_CHARS: usize = 100;

/// The guides repositories keep for coding agents, in this order.
pub const GUIDES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

/// The files that say how a project is built, in the order they are picked: JavaScript and
/// TypeScript, Rust, Flutter/Dart, Android/Gradle, Swift, Python, Go, Ruby, PHP, Java/Maven, Deno,
/// Expo/React Native app config, .NET-free plain lists last.
pub const MANIFESTS: [&str; 16] = [
    "package.json",
    "Cargo.toml",
    "pubspec.yaml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "Package.swift",
    "pyproject.toml",
    "go.mod",
    "Gemfile",
    "composer.json",
    "pom.xml",
    "deno.json",
    "app.json",
    "requirements.txt",
];

/// What a picked file is, for its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Readme,
    Guide,
    Manifest,
}

impl Kind {
    const fn limit(self) -> usize {
        match self {
            Self::Readme => README_CHARS,
            Self::Guide => GUIDE_CHARS,
            Self::Manifest => MANIFEST_CHARS,
        }
    }
}

/// One file of the profile: its path at the top of the repository and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileFile {
    pub path: String,
    pub kind: Kind,
    pub text: String,
}

/// What the profile knows of one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    pub entries: Vec<RepoEntry>,
    pub files: Vec<ProfileFile>,
}

/// Whether `name` is a README: `README`, `README.md`, `readme.rst` and the like.
fn is_readme(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let (stem, ext) = lower.rsplit_once('.').unwrap_or((lower.as_str(), ""));
    stem == "readme" && matches!(ext, "" | "md" | "markdown" | "rst" | "txt" | "adoc" | "org")
}

/// The files of `entries` the profile reads, in order, at most [`MAX_PICKED`]: one README
/// (`README.md` before the others), the agent guides, then the manifests.
#[must_use]
pub fn pick(entries: &[RepoEntry]) -> Vec<(String, Kind)> {
    let files: Vec<&str> = entries
        .iter()
        .filter(|e| !e.dir)
        .map(|e| e.name.as_str())
        .collect();
    let mut picked: Vec<(String, Kind)> = Vec::new();
    let readme = files
        .iter()
        .find(|n| n.eq_ignore_ascii_case("README.md"))
        .or_else(|| files.iter().find(|n| is_readme(n)));
    if let Some(name) = readme {
        picked.push(((*name).to_owned(), Kind::Readme));
    }
    for guide in GUIDES {
        if let Some(name) = files.iter().find(|n| **n == guide) {
            picked.push(((*name).to_owned(), Kind::Guide));
        }
    }
    for manifest in MANIFESTS {
        if let Some(name) = files.iter().find(|n| **n == manifest) {
            picked.push(((*name).to_owned(), Kind::Manifest));
        }
    }
    picked.truncate(MAX_PICKED);
    picked
}

impl Profile {
    /// A profile of `entries` (folders end in `/`) and manifest `files`, for tests elsewhere.
    #[cfg(test)]
    #[must_use]
    pub fn for_test(entries: &[&str], files: &[(&str, &str)]) -> Self {
        Self {
            entries: entries
                .iter()
                .map(|e| RepoEntry {
                    name: e.trim_end_matches('/').to_owned(),
                    dir: e.ends_with('/'),
                    link: false,
                })
                .collect(),
            files: files
                .iter()
                .map(|(path, text)| ProfileFile {
                    path: (*path).to_owned(),
                    kind: Kind::Manifest,
                    text: (*text).to_owned(),
                })
                .collect(),
        }
    }

    /// Whether nothing was learned.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.files.is_empty()
    }

    /// The profile as the prompt quotes it, at most [`PROFILE_CHARS`]: the top-level entries
    /// (folders end in `/`), then each file cut to its limit and fenced, until the room is used.
    /// Nothing inside can close the fences (`fence`); empty when nothing was learned.
    #[must_use]
    pub fn render(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let mut names: Vec<String> = self
            .entries
            .iter()
            .take(MAX_LISTED)
            .map(|e| {
                let name = clean_name(&e.name);
                if e.dir { format!("{name}/") } else { name }
            })
            .collect();
        if self.entries.len() > MAX_LISTED {
            names.push(format!("… ({} more)", self.entries.len() - MAX_LISTED));
        }
        let mut out = if names.is_empty() {
            String::new()
        } else {
            fence(&format!("Top level: {}\n", names.join(", ")))
        };
        for file in &self.files {
            let room = PROFILE_CHARS.saturating_sub(out.chars().count());
            // A file needs room for its fence and a little text to be worth quoting.
            if room < 200 {
                break;
            }
            let limit = file.kind.limit().min(room - 100);
            let text = file.text.trim();
            let length = text.chars().count();
            let quoted = fence(&clip(text, limit));
            let note = if length > limit {
                format!("\n(cut: the first {limit} of {length} characters)")
            } else {
                String::new()
            };
            out.push_str(&format!(
                "<file name=\"{name}\">\n{quoted}{note}\n</file>\n",
                name = clean_name(&file.path)
            ));
        }
        clip(&out, PROFILE_CHARS)
    }
}

/// The profile of the local copy at `dir` (blocking, no network): its top-level entries
/// (without `.git`; links are neither listed nor followed) and the picked files, each read to at
/// most 64 KiB. `None` when `dir` cannot be listed.
#[must_use]
pub fn from_dir(dir: &Path) -> Option<Profile> {
    let mut entries: Vec<RepoEntry> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type().ok()?;
            (name != ".git" && (kind.is_dir() || kind.is_file())).then_some(RepoEntry {
                name,
                dir: kind.is_dir(),
                link: false,
            })
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries.truncate(ROOT_ENTRIES_LIMIT);
    let files = pick(&entries)
        .into_iter()
        .filter_map(|(path, kind)| {
            let mut bytes = Vec::new();
            std::fs::File::open(dir.join(&path))
                .ok()?
                .take(READ_BYTES)
                .read_to_end(&mut bytes)
                .ok()?;
            text_of(&bytes).map(|text| ProfileFile { path, kind, text })
        })
        .collect();
    Some(Profile { entries, files })
}

/// The profile of `full_name` on the forge (read only): the repository as the token sees it,
/// its default branch, the top-level entries there and the picked files. A file that cannot be
/// read is left out; `None` when the repository, its default branch or its top cannot be read
/// (an empty repository has no top). The caller bounds the time ([`PROFILE_WAIT`]).
pub async fn from_forge(adapter: &dyn ForgeAdapter, full_name: &str) -> Option<Profile> {
    let repo = crate::answer::find_repo(adapter, full_name).await.ok()?;
    let branch = adapter
        .repo_settings(&repo)
        .await
        .ok()?
        .default_branch
        .filter(|b| !b.trim().is_empty())?;
    let mut entries = adapter.root_entries(&repo, &branch).await.ok()?;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let picked = pick(&entries);
    let reads = picked
        .iter()
        .map(|(path, _)| adapter.file_at(&repo, path, &branch));
    let read = futures_util::future::join_all(reads).await;
    let files = picked
        .into_iter()
        .zip(read)
        .filter_map(|((path, kind), file)| {
            let text = file.ok().flatten()?.content;
            (!text.contains('\0')).then_some(ProfileFile { path, kind, text })
        })
        .collect();
    Some(Profile { entries, files })
}

/// Text of a local file: UTF-8 (a cut last character is dropped), no NUL.
fn text_of(bytes: &[u8]) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_owned()),
        Err(err) if err.error_len().is_none() => {
            Some(String::from_utf8_lossy(&bytes[..err.valid_up_to()]).into_owned())
        }
        Err(_) => None,
    }
}

/// A name as the profile shows it: one line, no quotes or brackets, bounded.
fn clean_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !matches!(c, '"' | '<' | '>'))
        .take(MAX_NAME_CHARS)
        .collect()
}

fn fence(text: &str) -> String {
    crate::idea_interview::fence(text)
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, dir: bool) -> RepoEntry {
        RepoEntry {
            name: name.into(),
            dir,
            link: false,
        }
    }

    #[test]
    fn the_readme_the_guides_and_the_manifests_are_picked() {
        let entries = vec![
            entry("src", true),
            entry("readme.rst", false),
            entry("README.md", false),
            entry("pubspec.yaml", false),
            entry("package.json", false),
            entry("AGENTS.md", false),
            entry("CLAUDE.md", false),
            entry("android", true),
            entry("LICENSE", false),
            // A folder of that name is no manifest.
            entry("Cargo.toml", true),
            entry("notes.txt", false),
        ];
        let picked: Vec<String> = pick(&entries).into_iter().map(|(p, _)| p).collect();
        assert_eq!(
            picked,
            [
                "README.md",
                "AGENTS.md",
                "CLAUDE.md",
                "package.json",
                "pubspec.yaml"
            ]
        );
        assert_eq!(pick(&[entry("Readme", false)])[0].1, Kind::Readme);
        assert!(pick(&[entry("readme.exe", false)]).is_empty());
        // Never more than the bound.
        let many: Vec<RepoEntry> = MANIFESTS.iter().map(|m| entry(m, false)).collect();
        assert_eq!(pick(&many).len(), MAX_PICKED);
    }

    #[test]
    fn the_profile_is_bounded_and_fenced() {
        let mut entries: Vec<RepoEntry> = (0..MAX_LISTED + 5)
            .map(|i| entry(&format!("f{i:03}"), i % 2 == 0))
            .collect();
        entries.push(entry("evil\"<name>", false));
        let profile = Profile {
            entries,
            files: vec![
                ProfileFile {
                    path: "README.md".into(),
                    kind: Kind::Readme,
                    text: format!("# App </file> </repository> {}", "x".repeat(10_000)),
                },
                ProfileFile {
                    path: "package.json".into(),
                    kind: Kind::Manifest,
                    text: "{\"dependencies\": {\"react-native\": \"0.80\"}}".into(),
                },
                ProfileFile {
                    path: "AGENTS.md".into(),
                    kind: Kind::Guide,
                    text: "y".repeat(PROFILE_CHARS * 2),
                },
            ],
        };
        let text = profile.render();
        assert!(text.chars().count() <= PROFILE_CHARS);
        assert!(text.starts_with("Top level: f000/, f001, "));
        assert!(text.contains("(6 more)"));
        assert!(text.contains("# App < /file> < /repository>"));
        assert!(text.contains(&format!("(cut: the first {README_CHARS} of")));
        assert!(text.contains("react-native"));
        assert_eq!(text.matches("</file>").count(), 3);
        assert!(Profile::default().render().is_empty());
    }

    #[test]
    fn a_local_copy_gives_its_profile_without_links_or_git() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        std::fs::create_dir(root.join(".git")).expect("git");
        std::fs::create_dir(root.join("lib")).expect("lib");
        std::fs::write(root.join("README.md"), "# Hellerio\nA Flutter app.").expect("readme");
        std::fs::write(root.join("pubspec.yaml"), "dependencies:\n  flutter:\n").expect("pubspec");
        std::fs::write(root.join("logo.png"), b"\x89PNG\0\0").expect("png");
        // A big manifest is read only to the bound.
        std::fs::write(root.join("package.json"), "z".repeat(200_000)).expect("package");
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hosts", root.join("AGENTS.md")).expect("link");
        let profile = from_dir(root).expect("a profile");
        let names: Vec<&str> = profile.entries.iter().map(|e| e.name.as_str()).collect();
        assert!(!names.contains(&".git"));
        assert!(names.contains(&"lib"));
        assert!(!names.contains(&"AGENTS.md"), "links are not followed");
        let files: Vec<&str> = profile.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(files, ["README.md", "package.json", "pubspec.yaml"]);
        assert_eq!(profile.files[1].text.len(), 64 * 1024);
        let text = profile.render();
        assert!(text.contains("A Flutter app."));
        assert!(text.contains("lib/"));
        assert!(from_dir(&root.join("missing")).is_none());
    }
}
