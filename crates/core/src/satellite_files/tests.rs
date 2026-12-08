use super::offer::{EntryKind, survey};
use super::place::Place;
use super::*;
use std::path::Path;

const SECRET: &str = "TOKEN=very-secret-value-4711";

/// The main host's contact in the tests (seconds since the epoch).
const NOW: i64 = 1_800_000_000;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn guard(home: &Path) -> Guard {
    Guard::new(home, &[home.join("state")])
}

/// Sends `offer` to `place` as the main host does: the list, then the content of each file that
/// waits for it, in small parts.
fn deliver(place: &Place, offer: &offer::Offer) -> TargetReport {
    let mut report = place.sync(&offer.wanted(), &[], NOW).unwrap();
    for file in &mut report.files {
        if file.state != FileState::Pending {
            continue;
        }
        let want = offer
            .wanted()
            .into_iter()
            .find(|w| w.rel == file.rel)
            .unwrap();
        let bytes = &offer.contents[&want.rel];
        let mut offset = 0;
        loop {
            let end = (offset + 7).min(bytes.len());
            let last = end == bytes.len();
            let got = place
                .receive(&want, offset as u64, &bytes[offset..end], last, NOW)
                .unwrap();
            if last {
                *file = got.unwrap();
                break;
            }
            offset = end;
        }
    }
    report
}

fn states(report: &TargetReport) -> Vec<(&str, FileState)> {
    report
        .files
        .iter()
        .map(|f| (f.rel.as_str(), f.state))
        .collect()
}

#[test]
fn the_list_holds_home_paths_only() {
    let list = normalize(&[
        "~/.config/tool/".into(),
        "$HOME/.config/tool".into(),
        " ~/notes\\a.md ".into(),
    ])
    .unwrap();
    assert_eq!(list, vec!["~/.config/tool", "~/notes/a.md"]);
    for bad in [
        "/etc/hosts",
        "~",
        "~/",
        "~/../x",
        "~/a/./b",
        "~/.ssh/id_ed25519",
        "rel/x",
    ] {
        assert!(normalize(&[bad.into()]).is_err(), "{bad}");
    }
    let many: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("~/f{i}")).collect();
    assert!(normalize(&many).is_err());
}

#[test]
fn gitoodos_folders_and_the_agents_sign_ins_never_go_along() {
    let home = Path::new("/home/me");
    let guard = guard(home);
    for path in [
        "state/carried/x",
        ".claude/.credentials.json",
        ".claude.json",
        ".codex/auth.json",
        ".codex/auth.json.before-gitoodo",
        ".gemini/oauth_creds.json",
        ".gemini/antigravity-cli/antigravity-oauth-token",
        "work/.ssh/config",
    ] {
        assert!(guard.refuses(&home_path(home, path)), "{path}");
    }
    for path in [
        ".codex/config.toml",
        ".claude/CLAUDE.md",
        ".config/tool/a.env",
        "statefile",
    ] {
        assert!(!guard.refuses(&home_path(home, path)), "{path}");
    }
}

#[test]
fn the_survey_names_what_goes_and_what_stays() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(&home.join(".config/tool/access.env"), SECRET);
    write(&home.join(".config/tool/sub/more.txt"), "more");
    write(&home.join(".config/tool/big.bin"), "");
    std::fs::File::create(home.join(".config/tool/big.bin"))
        .unwrap()
        .set_len(MAX_FILE + 1)
        .unwrap();
    write(&home.join(".codex/config.toml"), "model = 1");
    write(&home.join(".codex/auth.json"), "{}");
    let list = vec![
        "~/.config/tool".to_owned(),
        "~/.codex".to_owned(),
        "~/gone.txt".to_owned(),
        "~/.claude.json".to_owned(),
    ];
    let offer = survey(&list, home, &guard(home), true);
    let kinds: Vec<EntryKind> = offer.entries.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![
            EntryKind::Folder,
            EntryKind::Folder,
            EntryKind::Missing,
            EntryKind::Guarded
        ]
    );
    let rels: Vec<&str> = offer.files.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(
        rels,
        vec![
            ".config/tool/access.env",
            ".config/tool/sub/more.txt",
            ".codex/config.toml"
        ]
    );
    assert_eq!(offer.entries[0].skipped[0].reason, Reason::TooLarge);
    assert_eq!(offer.entries[1].skipped[0].reason, Reason::Guarded);
    assert_eq!(offer.entries[0].files, 2);
    // Without reading nothing is hashed or kept.
    let names = survey(&list, home, &guard(home), false);
    assert!(names.contents.is_empty());
    assert!(names.files.iter().all(|f| f.sha256.is_empty()));
    // The debug form of an offer names no content.
    assert!(!format!("{offer:?}").contains("very-secret"));
}

#[test]
fn the_file_limit_holds() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    for i in 0..=MAX_FILES {
        write(&home.join(format!("many/f{i:04}")), "x");
    }
    let offer = survey(&["~/many".into()], home, &guard(home), false);
    assert_eq!(offer.files.len(), MAX_FILES);
    assert_eq!(offer.entries[0].skipped.len(), 1);
    assert_eq!(offer.entries[0].skipped[0].reason, Reason::OverLimit);
    // A worker machine refuses a list over the limits as well.
    let place = Place::new(home, home, "main", guard(home));
    let wanted = |size| {
        vec![Wanted {
            rel: "a".into(),
            sha256: sha256_hex(b"a"),
            size,
        }]
    };
    assert!(place.sync(&wanted(MAX_FILE + 1), &[], NOW).is_err());
}

#[cfg(unix)]
#[test]
fn links_carry_their_targets_content_and_sockets_stay() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(&home.join("real/one.env"), SECRET);
    std::fs::create_dir_all(home.join("chosen")).unwrap();
    std::os::unix::fs::symlink(home.join("real/one.env"), home.join("chosen/one.env")).unwrap();
    // A linked folder inside a chosen folder is followed; one leading back into a folder on
    // the way (itself, the home folder) would loop and stays, one into a guarded place too.
    std::os::unix::fs::symlink(home.join("real"), home.join("chosen/other")).unwrap();
    std::os::unix::fs::symlink(home.join("chosen"), home.join("chosen/back")).unwrap();
    std::os::unix::fs::symlink(home, home.join("chosen/up")).unwrap();
    write(&home.join(".codex/auth.json"), "{}");
    std::os::unix::fs::symlink(home.join(".codex"), home.join("chosen/codex")).unwrap();
    std::os::unix::fs::symlink(home.join("real"), home.join("linked")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(home.join("chosen/sock")).unwrap();
    let offer = survey(
        &["~/chosen".into(), "~/linked".into()],
        home,
        &guard(home),
        true,
    );
    let chosen = &offer.entries[0];
    assert_eq!(chosen.links, 3, "the linked file and the linked folders");
    let skipped: Vec<(&str, Reason)> = chosen
        .skipped
        .iter()
        .map(|s| (s.rel.as_str(), s.reason))
        .collect();
    assert_eq!(
        skipped,
        vec![
            ("chosen/back", Reason::LinkLoop),
            ("chosen/codex/auth.json", Reason::Guarded),
            ("chosen/sock", Reason::NotRegular),
            ("chosen/up", Reason::LinkLoop),
        ]
    );
    assert!(offer.entries[1].link);
    assert_eq!(offer.contents["chosen/one.env"], SECRET.as_bytes());
    assert_eq!(offer.contents["chosen/other/one.env"], SECRET.as_bytes());
    assert_eq!(offer.contents["linked/one.env"], SECRET.as_bytes());
    assert!(offer.files.iter().all(|f| !f.rel.ends_with("auth.json")));
    // A link into a guarded place is refused like the place.
    std::os::unix::fs::symlink(home.join(".codex/auth.json"), home.join("sneaky")).unwrap();
    let offer = survey(&["~/sneaky".into()], home, &guard(home), true);
    assert_eq!(offer.entries[0].kind, EntryKind::Guarded);
    assert!(offer.files.is_empty());
}

struct Pair {
    _dir: tempfile::TempDir,
    main: std::path::PathBuf,
    sat: std::path::PathBuf,
    state: std::path::PathBuf,
}

fn pair() -> Pair {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main");
    let sat = dir.path().join("sat");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&main).unwrap();
    std::fs::create_dir_all(&sat).unwrap();
    Pair {
        _dir: dir,
        main,
        sat,
        state,
    }
}

impl Pair {
    fn place(&self) -> Place {
        Place::new(
            &self.state,
            &self.sat,
            "mac-1a2b",
            Guard::new(&self.sat, &[]),
        )
    }

    fn offer(&self, list: &[&str]) -> offer::Offer {
        let list: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
        survey(&list, &self.main, &Guard::new(&self.main, &[]), true)
    }
}

#[test]
fn files_reach_the_same_place_readable_for_the_user_only() {
    let p = pair();
    write(&p.main.join(".config/tool/access.env"), SECRET);
    write(&p.main.join(".config/tool/sub/more.txt"), "more");
    let offer = p.offer(&["~/.config/tool"]);
    let report = deliver(&p.place(), &offer);
    assert_eq!(
        states(&report),
        vec![
            (".config/tool/access.env", FileState::Synced),
            (".config/tool/sub/more.txt", FileState::Synced)
        ]
    );
    assert_eq!(
        std::fs::read_to_string(p.sat.join(".config/tool/access.env")).unwrap(),
        SECRET
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&p.sat.join(".config/tool/access.env")), 0o600);
        assert_eq!(mode(&p.sat.join(".config/tool/sub/more.txt")), 0o600);
        assert_eq!(mode(&p.sat.join(".config")), 0o700);
        assert_eq!(mode(&p.sat.join(".config/tool/sub")), 0o700);
        assert_eq!(mode(&p.state.join(place::FOLDER)), 0o700);
    }
    // The record names paths and hashes, never content.
    let record =
        std::fs::read_to_string(p.state.join(place::FOLDER).join("mac-1a2b.json")).unwrap();
    assert!(record.contains(".config/tool/access.env"));
    assert!(!record.contains("very-secret"));
}

#[test]
fn unchanged_files_are_not_sent_again_and_changed_ones_are() {
    let p = pair();
    write(&p.main.join("notes/a.md"), "one");
    write(&p.main.join("notes/b.md"), "two");
    let place = p.place();
    deliver(&place, &p.offer(&["~/notes"]));
    let again = place
        .sync(&p.offer(&["~/notes"]).wanted(), &[], NOW)
        .unwrap();
    assert!(again.files.iter().all(|f| f.state == FileState::Synced));
    write(&p.main.join("notes/b.md"), "two, changed");
    let changed = place
        .sync(&p.offer(&["~/notes"]).wanted(), &[], NOW)
        .unwrap();
    assert_eq!(
        states(&changed),
        vec![
            ("notes/a.md", FileState::Synced),
            ("notes/b.md", FileState::Pending)
        ]
    );
    deliver(&place, &p.offer(&["~/notes"]));
    assert_eq!(
        std::fs::read_to_string(p.sat.join("notes/b.md")).unwrap(),
        "two, changed"
    );
}

#[test]
fn a_file_of_the_machines_own_is_a_conflict_and_stays() {
    let p = pair();
    write(&p.main.join(".config/tool/access.env"), SECRET);
    write(&p.sat.join(".config/tool/access.env"), "OWN=1");
    let place = p.place();
    let offer = p.offer(&["~/.config/tool/access.env"]);
    let report = place.sync(&offer.wanted(), &[], NOW).unwrap();
    assert_eq!(report.files[0].state, FileState::Conflict);
    assert_eq!(report.files[0].reason, Some(Reason::OwnFile));
    // Even content sent anyway does not replace it.
    let want = &offer.wanted()[0];
    let got = place
        .receive(want, 0, &offer.contents[&want.rel], true, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(got.state, FileState::Conflict);
    assert_eq!(
        std::fs::read_to_string(p.sat.join(".config/tool/access.env")).unwrap(),
        "OWN=1"
    );
    // Removing it from the list leaves the machine's own file alone.
    let report = place.sync(&[], &[], NOW).unwrap();
    assert!(report.removed.is_empty());
    assert!(p.sat.join(".config/tool/access.env").exists());
    // An identical file of its own counts as there, but is never Gitoodo's to remove.
    write(&p.sat.join("same.txt"), "same");
    write(&p.main.join("same.txt"), "same");
    let report = place
        .sync(&p.offer(&["~/same.txt"]).wanted(), &[], NOW)
        .unwrap();
    assert_eq!(report.files[0].state, FileState::Synced);
    place.sync(&[], &[], NOW).unwrap();
    assert!(p.sat.join("same.txt").exists());
}

#[test]
fn removing_a_path_removes_only_the_copies_gitoodo_placed() {
    let p = pair();
    write(&p.main.join(".config/tool/a.env"), "A=1");
    write(&p.main.join(".config/tool/deep/b.env"), "B=1");
    write(&p.main.join("keep.txt"), "keep");
    // The machine has a folder and a file of its own beside them.
    write(&p.sat.join(".config/other/own.txt"), "own");
    let place = p.place();
    deliver(&place, &p.offer(&["~/.config/tool", "~/keep.txt"]));
    write(&p.sat.join(".config/tool/own-later.txt"), "own");
    let report = place
        .sync(&p.offer(&["~/keep.txt"]).wanted(), &[], NOW)
        .unwrap();
    assert_eq!(
        report.removed,
        vec![".config/tool/a.env", ".config/tool/deep/b.env"]
    );
    assert!(!p.sat.join(".config/tool/a.env").exists());
    // The folder it created and emptied goes; one that holds a file of the machine's stays.
    assert!(!p.sat.join(".config/tool/deep").exists());
    assert!(p.sat.join(".config/tool/own-later.txt").exists());
    assert!(p.sat.join(".config/other/own.txt").exists());
    assert!(p.sat.join("keep.txt").exists());
    // Dropping removes the rest.
    let dropped = place.drop_all();
    assert_eq!(dropped.removed, vec!["keep.txt"]);
    assert!(!p.sat.join("keep.txt").exists());
    assert!(Place::sources(&p.state).is_empty());
}

#[test]
fn a_copy_changed_there_is_a_conflict_and_is_kept_on_removal() {
    let p = pair();
    write(&p.main.join("tool.env"), "A=1");
    let place = p.place();
    deliver(&place, &p.offer(&["~/tool.env"]));
    write(&p.sat.join("tool.env"), "A=edited there");
    write(&p.main.join("tool.env"), "A=2");
    let report = place
        .sync(&p.offer(&["~/tool.env"]).wanted(), &[], NOW)
        .unwrap();
    assert_eq!(report.files[0].state, FileState::Conflict);
    assert_eq!(report.files[0].reason, Some(Reason::ChangedThere));
    let report = place.sync(&[], &[], NOW).unwrap();
    assert_eq!(report.kept, vec!["tool.env"]);
    assert_eq!(
        std::fs::read_to_string(p.sat.join("tool.env")).unwrap(),
        "A=edited there"
    );
}

#[test]
fn damaged_or_disordered_content_is_refused_without_naming_it() {
    let p = pair();
    write(&p.main.join("tool.env"), SECRET);
    let place = p.place();
    let offer = p.offer(&["~/tool.env"]);
    place.sync(&offer.wanted(), &[], NOW).unwrap();
    let want = &offer.wanted()[0];
    let mut bytes = offer.contents["tool.env"].clone();
    bytes[0] ^= 1;
    let got = place.receive(want, 0, &bytes, true, NOW).unwrap().unwrap();
    assert_eq!(got.state, FileState::Failed);
    assert_eq!(got.reason, Some(Reason::Damaged));
    assert!(!p.sat.join("tool.env").exists());
    let error = place.receive(want, 5, &bytes[5..], true, NOW).unwrap_err();
    assert!(error.contains("tool.env"));
    assert!(!error.contains("very-secret"));
    let json = serde_json::to_string(&got).unwrap();
    assert!(!json.contains("very-secret"));
    // A part on the wire prints its length only.
    let request = crate::dispatcher_rpc::Request::FilesBlob {
        source: "m".into(),
        rel: "tool.env".into(),
        sha256: want.sha256.clone(),
        size: want.size,
        offset: 0,
        data: Chunk::encode(SECRET.as_bytes()),
        last: true,
    };
    let shown = format!("{request:?}");
    assert!(!shown.contains("very-secret"));
    assert!(!shown.contains(&Chunk::encode(SECRET.as_bytes()).0));
    let wire = serde_json::to_string(&request).unwrap();
    let back: crate::dispatcher_rpc::Request = serde_json::from_str(&wire).unwrap();
    assert_eq!(back, request);
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_home_folder_on_the_machine_is_not_followed() {
    let p = pair();
    write(&p.main.join("out/tool.env"), "A=1");
    let elsewhere = p.state.parent().unwrap().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, p.sat.join("out")).unwrap();
    let report = p
        .place()
        .sync(&p.offer(&["~/out/tool.env"]).wanted(), &[], NOW)
        .unwrap();
    assert_eq!(report.files[0].state, FileState::Failed);
    assert_eq!(report.files[0].reason, Some(Reason::OutsideHome));
    // A file where a folder is needed is a conflict.
    write(&p.main.join("plain/x.env"), "A=1");
    write(&p.sat.join("plain"), "a file");
    let report = p
        .place()
        .sync(&p.offer(&["~/plain/x.env"]).wanted(), &[], NOW)
        .unwrap();
    assert_eq!(report.files[0].state, FileState::Conflict);
    assert_eq!(report.files[0].reason, Some(Reason::NotAFile));
}

#[test]
fn guarded_places_are_never_written_on_the_machine() {
    let p = pair();
    let place = p.place();
    let want = Wanted {
        rel: ".codex/auth.json".into(),
        sha256: sha256_hex(b"{}"),
        size: 2,
    };
    let report = place.sync(std::slice::from_ref(&want), &[], NOW).unwrap();
    assert_eq!(report.files[0].reason, Some(Reason::Guarded));
    let got = place.receive(&want, 0, b"{}", true, NOW).unwrap().unwrap();
    assert_eq!(got.state, FileState::Failed);
    assert!(!p.sat.join(".codex/auth.json").exists());
}

#[test]
fn suggestions_come_from_the_agents_instructions_and_skills() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    write(
        &home.join(".claude/CLAUDE.md"),
        "Source `~/.config/tool/api.env` first. Keys in ~/.ssh/id_ed25519.\n\
         See $HOME/notes/ and ~/missing.txt and ~/.codex/auth.json.",
    );
    write(
        &home.join(".agents/skills/deploy/SKILL.md"),
        "Read ~/.config/tool/api.env and ~/.config/deploy.toml",
    );
    write(&home.join(".config/tool/api.env"), SECRET);
    write(&home.join(".config/deploy.toml"), "x");
    write(&home.join(".ssh/id_ed25519"), "key");
    write(&home.join(".codex/auth.json"), "{}");
    std::fs::create_dir_all(home.join("notes")).unwrap();
    let none = |_: &str| None;
    let sources = offer::sources(home, &none);
    let found = offer::suggest(home, &sources, &[], &guard(home));
    let paths: Vec<&str> = found.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["~/.config/tool/api.env", "~/notes", "~/.config/deploy.toml"]
    );
    assert_eq!(
        found[0].from,
        vec!["~/.claude/CLAUDE.md", "~/.agents/skills/deploy/SKILL.md"]
    );
    assert!(found[1].folder);
    // What the list already covers is not offered again.
    let found = offer::suggest(home, &sources, &["~/.config".into()], &guard(home));
    let paths: Vec<&str> = found.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(paths, vec!["~/notes"]);
}

#[derive(Default)]
struct Captured(std::sync::Mutex<Vec<u8>>);

impl crate::logging::LineSink for Captured {
    fn send(&self, line: Vec<u8>) {
        self.0.lock().unwrap().extend_from_slice(&line);
    }
}

#[test]
fn no_log_line_holds_content() {
    use crate::logging::{LogLevel, subscriber};
    use std::sync::Arc;
    use std::sync::atomic::AtomicU8;
    let captured = Arc::new(Captured::default());
    let level = Arc::new(AtomicU8::new(LogLevel::Trace as u8));
    let subscriber = subscriber(captured.clone(), level);
    let p = pair();
    write(&p.main.join(".config/tool/access.env"), SECRET);
    write(&p.sat.join("own.env"), "OWN=1");
    write(&p.main.join("own.env"), SECRET);
    tracing::subscriber::with_default(subscriber, || {
        let place = p.place();
        let offer = p.offer(&["~/.config/tool", "~/own.env"]);
        tracing::info!(offer = ?offer, "the offer as a log would show it");
        let report = deliver(&place, &offer);
        tracing::info!(report = ?report, "the report as a log would show it");
        let _ = place.sync(&[], &[], NOW);
        let _ = place.drop_all();
    });
    let text = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("the offer as a log would show it"));
    assert!(!text.contains("very-secret"), "{text}");
}

#[test]
fn a_copy_left_in_place_is_named_until_dismissed() {
    let p = pair();
    write(&p.main.join("tool.env"), "A=1");
    write(&p.main.join("gone.env"), "B=1");
    let place = p.place();
    deliver(&place, &p.offer(&["~/tool.env", "~/gone.env"]));
    write(&p.sat.join("tool.env"), "A=edited there");
    write(&p.sat.join("gone.env"), "B=edited there");
    let first = place.sync(&[], &[], NOW).unwrap();
    assert_eq!(first.kept, vec!["gone.env", "tool.env"]);
    // Still named at the next checks, with nothing new removed.
    let again = place.sync(&[], &[], NOW + 60).unwrap();
    assert_eq!(again.kept, first.kept);
    assert!(again.removed.is_empty());
    // One the person removed there needs no word; a dismissed one is gone from the report.
    std::fs::remove_file(p.sat.join("gone.env")).unwrap();
    let dismissed = place
        .sync(&[], &["tool.env".to_owned()], NOW + 120)
        .unwrap();
    assert!(dismissed.kept.is_empty());
    assert!(place.sync(&[], &[], NOW + 180).unwrap().kept.is_empty());
    // The file itself stays as it is.
    assert_eq!(
        std::fs::read_to_string(p.sat.join("tool.env")).unwrap(),
        "A=edited there"
    );
}

#[test]
fn a_main_host_out_of_touch_loses_only_its_unchanged_copies() {
    let p = pair();
    write(&p.main.join("deep/one.env"), "A=1");
    write(&p.main.join("two.env"), "B=1");
    write(&p.sat.join("own.env"), "mine");
    write(&p.main.join("own.env"), "mine");
    let place = p.place();
    deliver(&place, &p.offer(&["~/deep", "~/two.env", "~/own.env"]));
    write(&p.sat.join("two.env"), "B=edited there");
    // Before the time is up nothing happens.
    assert!(place.expire(NOW + EXPIRY_SECS - 1, EXPIRY_SECS).is_none());
    assert!(p.sat.join("deep/one.env").exists());
    let report = place.expire(NOW + EXPIRY_SECS, EXPIRY_SECS).unwrap();
    assert_eq!(report.removed, vec!["deep/one.env"]);
    assert_eq!(report.kept, vec!["two.env"]);
    assert!(
        !p.sat.join("deep").exists(),
        "the folder Gitoodo created goes too"
    );
    assert_eq!(
        std::fs::read_to_string(p.sat.join("two.env")).unwrap(),
        "B=edited there"
    );
    // An identical file of the machine's own was never Gitoodo's: it stays.
    assert_eq!(
        std::fs::read_to_string(p.sat.join("own.env")).unwrap(),
        "mine"
    );
    // Once expired there is nothing left to expire; the copy left in place is named at the
    // next contact.
    assert!(place.expire(NOW + 2 * EXPIRY_SECS, EXPIRY_SECS).is_none());
    let back = place.sync(&[], &[], NOW + 2 * EXPIRY_SECS).unwrap();
    assert_eq!(back.kept, vec!["two.env"]);
}

#[test]
fn a_record_without_a_contact_starts_its_count_now() {
    let p = pair();
    write(&p.main.join("one.env"), "A=1");
    let place = p.place();
    deliver(&place, &p.offer(&["~/one.env"]));
    let record = p.state.join("satellite-files/mac-1a2b.json");
    let text = std::fs::read_to_string(&record).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value.as_object_mut().unwrap().remove("contact");
    std::fs::write(&record, value.to_string()).unwrap();
    let later = NOW + 10 * EXPIRY_SECS;
    assert!(place.expire(later, EXPIRY_SECS).is_none());
    assert!(place.expire(later + EXPIRY_SECS - 1, EXPIRY_SECS).is_none());
    assert!(p.sat.join("one.env").exists());
    assert!(place.expire(later + EXPIRY_SECS, EXPIRY_SECS).is_some());
    assert!(!p.sat.join("one.env").exists());
}
