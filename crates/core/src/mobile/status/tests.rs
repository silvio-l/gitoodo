use super::*;
use crate::dispatcher_rpc::WorkerInfo;
use crate::mobile::orchestrator::SessionState;
use crate::mobile::orchestrator::tests::{NOW, sources};

/// A page as the window publishes it (`phoneStatus.ts`): two lines, one with a problem, and the
/// worker slots, in German and English.
pub(in crate::mobile) fn published() -> DesktopStatus {
    serde_json::from_value(serde_json::json!({
        "read_at": 1_800_000_000_000_i64,
        "summary": "needs",
        "count": 1,
        "rows": [
            { "id": "app_sync", "state": "running" },
            { "id": "services", "state": "needs_you", "restarting": false }
        ],
        "figures": [{ "id": "workers", "value": 2 }],
        "texts": {
            "de": {
                "summary": "1 Teil braucht dich",
                "rows": {
                    "app_sync": { "name": "App-Synchronisierung", "state": "Läuft" },
                    "services": {
                        "name": "Hintergrunddienste",
                        "state": "Braucht dich",
                        "reason": "Abgemeldet.",
                        "todo": "Am Rechner: Status öffnen und „Anmeldeobjekte öffnen“ wählen."
                    }
                },
                "figures": { "workers": { "label": "Worker", "value": "2", "hint": "von 4" } }
            },
            "en": {
                "summary": "1 part needs you",
                "rows": {
                    "app_sync": { "name": "App sync", "state": "Running" },
                    "services": {
                        "name": "Background services",
                        "state": "Needs you",
                        "reason": "macOS waits for the approval under Login Items.",
                        "todo": "On the computer: open Status and choose “Open Login Items”."
                    }
                },
                "figures": { "workers": { "label": "Workers", "value": "2", "hint": "of 4" } }
            }
        }
    }))
    .unwrap()
}

#[test]
fn the_page_is_worded_in_the_phones_language_and_falls_back_to_english() {
    let page = published();
    assert!(page.in_bounds());
    let de = page.localized(Some("de"));
    assert_eq!(de.summary, SummaryKind::Needs);
    assert_eq!(de.text, "1 Teil braucht dich");
    assert_eq!(de.rows[0].name, "App-Synchronisierung");
    assert_eq!(de.rows[0].reason, None);
    let services = &de.rows[1];
    assert_eq!(services.state, PartState::NeedsYou);
    assert_eq!(services.state_text, "Braucht dich");
    assert!(services.todo.as_deref().unwrap().starts_with("Am Rechner"));
    assert_eq!(de.figures[0].label, "Worker");
    // A language the window did not word, or none, reads English.
    for lang in [Some("fr"), None] {
        let other = page.localized(lang);
        assert_eq!(other.text, "1 part needs you");
        assert_eq!(other.rows[1].name, "Background services");
    }
    // A line without words keeps its id rather than showing nothing.
    let mut bare = page.clone();
    bare.texts.clear();
    let local = bare.localized(Some("de"));
    assert_eq!(local.rows[0].name, "app_sync");
    assert_eq!(local.figures[0].value, "2");
}

#[test]
fn a_page_out_of_bounds_is_refused() {
    let mut long = published();
    long.texts.get_mut("de").unwrap().summary = "x".repeat(MAX_TEXT + 1);
    assert!(!long.in_bounds());
    let mut many = published();
    many.rows = (0..=MAX_ENTRIES)
        .map(|n| StatusRow {
            id: format!("r{n}"),
            state: PartState::Running,
            restarting: false,
        })
        .collect();
    assert!(!many.in_bounds());
}

#[test]
fn the_window_reads_an_unknown_field_tolerantly() {
    let mut value = serde_json::to_value(published()).unwrap();
    value["weather"] = "fine".into();
    value["rows"][0]["extra"] = 1.into();
    let page: DesktopStatus = serde_json::from_value(value).unwrap();
    assert_eq!(page.rows.len(), 2);
}

#[test]
fn running_workers_name_repository_issue_and_start_the_oldest_first() {
    let mut sources = sources();
    let mut older = WorkerInfo {
        issue: "acc/o/paused#9".into(),
        host: String::new(),
        started_at: Some(NOW - 3600),
        limited: true,
        ..WorkerInfo::default()
    };
    older.limited_until = Some(NOW + 60);
    let workers = sources.workers.as_mut().unwrap();
    workers.push(older);
    // A hidden repository, a foreign account and a key that is no issue are left out.
    workers.push(WorkerInfo {
        issue: "acc/o/hidden#2".into(),
        ..WorkerInfo::default()
    });
    workers.push(WorkerInfo {
        issue: "gone/x/y#1".into(),
        ..WorkerInfo::default()
    });
    workers.push(WorkerInfo {
        issue: "nonsense".into(),
        ..WorkerInfo::default()
    });
    let list = running_workers(&sources, NOW);
    let keys: Vec<(&str, &str, u64)> = list
        .iter()
        .map(|w| (w.account.as_str(), w.repo.as_str(), w.session.number))
        .collect();
    assert_eq!(
        keys,
        vec![
            ("acc", "o/paused", 9),
            ("acc", "o/r", 1),
            ("acc", "o/r2", 7)
        ]
    );
    assert_eq!(list[0].session.state, SessionState::Limited);
    assert_eq!(list[0].session.host, None);
    let main = &list[1].session;
    assert_eq!(main.title, "Issue 1");
    assert_eq!((main.since, main.secs), (Some(NOW - 90), Some(90)));
    assert_eq!(main.host.as_deref(), Some("mac"));
    // The wire shape: the session's fields beside the repository.
    let wire = serde_json::to_value(&list[1]).unwrap();
    assert_eq!(wire["repo"], "o/r");
    assert_eq!(wire["number"], 1);
    assert_eq!(wire["state"], "working");
}

#[test]
fn the_view_holds_the_page_and_the_workers_and_direct_mode_none() {
    let sources = sources();
    let page = published();
    let view = status_view(Some(&page), &sources, Some("de"), NOW);
    assert!(view.orchestrator && view.dispatcher);
    assert_eq!(view.desktop.as_ref().unwrap().rows.len(), 2);
    assert_eq!(view.workers.len(), 2);
    // Before the window published anything, the workers still show.
    assert!(status_view(None, &sources, None, NOW).desktop.is_none());
    let mut direct = sources;
    direct.orchestrator = false;
    let view = status_view(Some(&page), &direct, None, NOW);
    assert!(view.workers.is_empty());
    assert!(view.desktop.is_some());
}

#[test]
fn the_version_follows_the_page_and_the_workers_but_not_the_time() {
    let sources = sources();
    let page = published();
    let base = status_version(Some(&page), &sources);
    assert_eq!(base, status_version(Some(&page), &sources));
    // A newer read of the same page is no change.
    let mut later = page.clone();
    later.read_at = Some(1_800_000_060_000);
    assert_eq!(status_version(Some(&later), &sources), base);
    // A fixed problem is.
    let mut fixed = page.clone();
    fixed.rows[1].state = PartState::Running;
    assert_ne!(status_version(Some(&fixed), &sources), base);
    let mut worded = page.clone();
    worded
        .texts
        .get_mut("en")
        .unwrap()
        .rows
        .get_mut("services")
        .unwrap()
        .reason = Some("Other".into());
    assert_ne!(status_version(Some(&worded), &sources), base);
    // So is a worker that ended, and a page that is not there yet.
    let mut ended = sources.clone();
    ended.workers.as_mut().unwrap().pop();
    assert_ne!(status_version(Some(&page), &ended), base);
    assert_ne!(status_version(None, &sources), base);
}
