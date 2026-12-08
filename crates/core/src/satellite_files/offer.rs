//! This computer's side of the files for worker machines: what the list amounts to here
//! ([`survey`]), and the paths the agents' instruction files and skills name ([`suggest`]).

use super::{
    Guard, MAX_DEPTH, MAX_FILE, MAX_FILES, MAX_TOTAL, Reason, home_path, rel_below, rel_of,
    sha256_hex,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// What one entry of the list is on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    File,
    Folder,
    /// Not here (any more).
    Missing,
    /// A guarded place ([`Guard`]): it never goes along.
    Guarded,
    /// No plain file or folder (a socket, a device, a pipe).
    NotRegular,
}

/// One file of an entry that stays here, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skip {
    pub rel: String,
    pub reason: Reason,
}

/// One entry of the list as it is here: paths, counts and sizes, never content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryReport {
    /// As the list has it (`~/…`).
    pub path: String,
    pub kind: EntryKind,
    /// Files that go along.
    pub files: usize,
    /// Their bytes.
    pub size: u64,
    /// The entry itself is a link: its target's content goes along.
    pub link: bool,
    /// Files and folders inside it that are links (their targets' content goes along).
    pub links: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skip>,
}

/// One file that goes along.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferFile {
    pub rel: String,
    /// Empty when the content was not read ([`survey`] without `read`).
    pub sha256: String,
    pub size: u64,
}

/// The list on this computer.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Offer {
    pub entries: Vec<EntryReport>,
    pub files: Vec<OfferFile>,
    /// The content of each file by its `rel` (only with `read`).
    pub contents: BTreeMap<String, Vec<u8>>,
}

impl std::fmt::Debug for Offer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Offer")
            .field("entries", &self.entries)
            .field("files", &self.files)
            .field("contents", &self.contents.len())
            .finish()
    }
}

impl Offer {
    /// What each worker machine is to hold.
    #[must_use]
    pub fn wanted(&self) -> Vec<super::Wanted> {
        self.files
            .iter()
            .map(|f| super::Wanted {
                rel: f.rel.clone(),
                sha256: f.sha256.clone(),
                size: f.size,
            })
            .collect()
    }

    /// The hash of [`Self::wanted`]: whether anything changed since.
    #[must_use]
    pub fn stamp(&self) -> String {
        let lines: Vec<String> = self
            .files
            .iter()
            .map(|f| format!("{} {}", f.sha256, f.rel))
            .collect();
        sha256_hex(lines.join("\n").as_bytes())
    }
}

struct Walk<'a> {
    home: &'a Path,
    guard: &'a Guard,
    read: bool,
    total: u64,
    offer: Offer,
    /// The real places of the folders being walked, outermost first: a linked folder that
    /// leads to one of them, or above one, would loop.
    walking: Vec<PathBuf>,
}

/// Reads at most [`MAX_FILE`] + 1 bytes of `path`.
fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Walk<'_> {
    /// Whether the real place of `path` (through links) is guarded.
    fn guarded_target(&self, path: &Path) -> bool {
        std::fs::canonicalize(path).is_ok_and(|real| {
            self.guard.refuses(&real)
                || std::fs::canonicalize(self.home)
                    .ok()
                    .and_then(|home| rel_below(&real, &home))
                    .is_some_and(|rel| self.guard.refuses(&home_path(self.home, &rel)))
        })
    }

    /// Whether the linked folder at `path` leads to a folder being walked or one above it.
    fn loops(&self, path: &Path) -> bool {
        std::fs::canonicalize(path).map_or(true, |real| {
            self.walking
                .iter()
                .any(|walking| walking.starts_with(&real))
        })
    }

    /// Takes the file at `path` (`rel` below the home folder) into the offer, or the reason it
    /// stays here into `entry`.
    fn file(&mut self, entry: &mut EntryReport, rel: String, path: &Path, size: u64) {
        if self.offer.files.iter().any(|f| f.rel == rel) {
            // Two entries name it (a folder and a file in it): it goes once.
            return;
        }
        let skip = |entry: &mut EntryReport, reason| {
            entry.skipped.push(Skip {
                rel: rel.clone(),
                reason,
            });
        };
        if size > MAX_FILE {
            return skip(entry, Reason::TooLarge);
        }
        if self.offer.files.len() >= MAX_FILES || self.total + size > MAX_TOTAL {
            return skip(entry, Reason::OverLimit);
        }
        let (sha256, size) = if self.read {
            let Ok(bytes) = read_bounded(path) else {
                return skip(entry, Reason::Unreadable);
            };
            let size = bytes.len() as u64;
            if size > MAX_FILE {
                return skip(entry, Reason::TooLarge);
            }
            if self.total + size > MAX_TOTAL {
                return skip(entry, Reason::OverLimit);
            }
            let sha = sha256_hex(&bytes);
            self.offer.contents.insert(rel.clone(), bytes);
            (sha, size)
        } else {
            (String::new(), size)
        };
        self.total += size;
        entry.files += 1;
        entry.size += size;
        self.offer.files.push(OfferFile { rel, sha256, size });
    }

    fn folder(&mut self, entry: &mut EntryReport, rel: &str, dir: &Path, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        self.walking
            .push(std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()));
        self.children(entry, rel, read, depth);
        self.walking.pop();
    }

    fn children(
        &mut self,
        entry: &mut EntryReport,
        rel: &str,
        read: std::fs::ReadDir,
        depth: usize,
    ) {
        let mut children: Vec<_> = read.flatten().collect();
        children.sort_by_key(std::fs::DirEntry::file_name);
        for child in children {
            let name = child.file_name().to_string_lossy().into_owned();
            let child_rel = format!("{rel}/{name}");
            let path = child.path();
            if !super::valid_rel(&child_rel) {
                continue;
            }
            // Its real place counts too: below a linked folder the path alone does not show
            // where it lies.
            if self.guard.refuses(&path) || self.guarded_target(&path) {
                entry.skipped.push(Skip {
                    rel: child_rel,
                    reason: Reason::Guarded,
                });
                continue;
            }
            let Ok(own) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            let link = own.file_type().is_symlink();
            let meta = if link {
                match std::fs::metadata(&path) {
                    Ok(meta) => meta,
                    Err(_) => continue,
                }
            } else {
                own
            };
            if meta.is_dir() {
                if link && self.loops(&path) {
                    entry.skipped.push(Skip {
                        rel: child_rel,
                        reason: Reason::LinkLoop,
                    });
                    continue;
                }
                if link {
                    entry.links += 1;
                }
                self.folder(entry, &child_rel, &path, depth + 1);
                continue;
            }
            if !meta.is_file() {
                entry.skipped.push(Skip {
                    rel: child_rel,
                    reason: Reason::NotRegular,
                });
                continue;
            }
            if link {
                entry.links += 1;
            }
            self.file(entry, child_rel, &path, meta.len());
        }
    }
}

/// The list `entries` (`~/…`) on this computer below `home`: every file that goes along, with
/// its hash and content when `read`, and per entry what it is and what stays here. A link is
/// followed to its target (its content goes along), a link to a folder inside a chosen folder
/// too, unless it leads to a guarded place or back into a folder on its way ([`Reason::LinkLoop`]).
/// Reads no content without `read`.
#[must_use]
pub fn survey(entries: &[String], home: &Path, guard: &Guard, read: bool) -> Offer {
    let mut walk = Walk {
        home,
        guard,
        read,
        total: 0,
        offer: Offer::default(),
        walking: Vec::new(),
    };
    for path in entries {
        let rel = rel_of(path).to_owned();
        let full = home_path(home, &rel);
        let mut entry = EntryReport {
            path: path.clone(),
            kind: EntryKind::Missing,
            files: 0,
            size: 0,
            link: false,
            links: 0,
            skipped: Vec::new(),
        };
        if !super::valid_rel(&rel) || guard.refuses(&full) {
            entry.kind = EntryKind::Guarded;
            walk.offer.entries.push(entry);
            continue;
        }
        let Ok(own) = std::fs::symlink_metadata(&full) else {
            walk.offer.entries.push(entry);
            continue;
        };
        entry.link = own.file_type().is_symlink();
        let meta = if entry.link {
            match std::fs::metadata(&full) {
                Ok(meta) => meta,
                Err(_) => {
                    walk.offer.entries.push(entry);
                    continue;
                }
            }
        } else {
            own
        };
        if entry.link && walk.guarded_target(&full) {
            entry.kind = EntryKind::Guarded;
        } else if meta.is_file() {
            entry.kind = EntryKind::File;
            walk.file(&mut entry, rel, &full, meta.len());
        } else if meta.is_dir() {
            entry.kind = EntryKind::Folder;
            walk.folder(&mut entry, &rel, &full, 0);
        } else {
            entry.kind = EntryKind::NotRegular;
        }
        walk.offer.entries.push(entry);
    }
    walk.offer
}

/// A path the agents' instructions name that exists here and is not in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    /// `~/…`
    pub path: String,
    pub folder: bool,
    /// The instruction files and skills that name it (`~/…`).
    pub from: Vec<String>,
}

/// Most suggestions offered at once.
pub const MAX_SUGGESTIONS: usize = 40;
/// Largest instruction file read for its paths.
const MAX_TEXT: u64 = 1024 * 1024;

/// The texts suggestions come from: the agents' user-level instruction files
/// (`knowledge::scan::instruction_files`) and the `SKILL.md` of every skill in the agents' skill
/// folders (`agent_desktop::skill_dirs`).
#[must_use]
pub fn sources(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out = crate::knowledge::scan::instruction_files(home, env);
    for dir in crate::agent_desktop::skill_dirs(home) {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut skills: Vec<PathBuf> = read
            .flatten()
            .map(|e| e.path().join("SKILL.md"))
            .filter(|f| f.is_file())
            .collect();
        skills.sort();
        out.extend(skills);
    }
    out
}

/// The paths below `home` that the texts `sources` name, that exist here, are not guarded and
/// not yet covered by `listed`; each with the texts that name it. Nothing is added: the person
/// confirms each one.
#[must_use]
pub fn suggest(
    home: &Path,
    sources: &[PathBuf],
    listed: &[String],
    guard: &Guard,
) -> Vec<Suggestion> {
    let covered = |rel: &str| {
        listed.iter().any(|entry| {
            let have = rel_of(entry);
            rel == have || rel.starts_with(&format!("{have}/"))
        })
    };
    let mut out: Vec<Suggestion> = Vec::new();
    for source in sources {
        let Ok(meta) = std::fs::metadata(source) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_TEXT {
            continue;
        }
        let Ok(bytes) = std::fs::read(source) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let base = source.parent().unwrap_or(home);
        let from = crate::checkout_files::shown(source, home);
        for path in crate::knowledge::discover::references(&text, base, home) {
            let Some(rel) = rel_below(&path, home) else {
                continue;
            };
            let full = home_path(home, &rel);
            if !super::valid_rel(&rel)
                || full == *source
                || covered(&rel)
                || guard.refuses(&full)
                || crate::checkout_files::shown(&full, home) == from
            {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&full) else {
                continue;
            };
            if !meta.is_file() && !meta.is_dir() {
                continue;
            }
            let shown = format!("~/{rel}");
            if let Some(known) = out.iter_mut().find(|s| s.path == shown) {
                if !known.from.contains(&from) {
                    known.from.push(from.clone());
                }
                continue;
            }
            if out.len() >= MAX_SUGGESTIONS {
                continue;
            }
            out.push(Suggestion {
                path: shown,
                folder: meta.is_dir(),
                from: vec![from.clone()],
            });
        }
    }
    out
}
