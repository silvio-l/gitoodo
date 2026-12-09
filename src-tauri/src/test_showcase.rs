//! Showcase data of the test access build (`GITOODO_TEST_FIXTURE_LANG=de|en`): a small, invented
//! open-source team with three repositories, questions, workers, pull requests, a week of history
//! and a scripted orchestrator chat, written in the page language of the landing page shots. Without the variable the plain fixture of
//! [`crate::test_access`] stays as it is. Compiled only with the `test-access` feature.

use gitoodo_core::agent::{AgentChannel, AgentKind};
use gitoodo_core::dispatcher_rpc::{DispatcherStatus, WorkerInfo};
use gitoodo_core::forge::maintenance::Milestone;
use gitoodo_core::forge::release::{ForgeRelease, TagRef};
use gitoodo_core::metrics::IssueTimes;
use gitoodo_core::metrics::loops::ThreadHead;
use gitoodo_core::model::{
    ChecksState, Comment, FailedCheck, Issue, IssueKind, Mergeable, PullStatus, Repo,
};
use gitoodo_core::orchestration::config::ReleaseFocus;
use gitoodo_core::orchestration::read_model::{
    IssueModel, LeaseHolder, LinkedPull, ReadModel, Readiness, RepoModel,
};
use gitoodo_core::orchestration::release::{
    self, Input, Item, PlannedRelease, Reason, ReleaseModel, State,
};
use gitoodo_core::orchestrator_chat::{ChatEvent, Usage};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use time::{Duration, OffsetDateTime};

/// Language of the showcase data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
}

impl Lang {
    /// `de` or `en`; anything else (or nothing) keeps the plain fixture.
    pub fn parse(value: Option<&str>) -> Option<Self> {
        match value.map(str::trim) {
            Some("de") => Some(Self::De),
            Some("en") => Some(Self::En),
            _ => None,
        }
    }
}

/// The showcase language of this run, read once from `GITOODO_TEST_FIXTURE_LANG`.
pub fn lang() -> Option<Lang> {
    static LANG: OnceLock<Option<Lang>> = OnceLock::new();
    *LANG.get_or_init(|| Lang::parse(std::env::var("GITOODO_TEST_FIXTURE_LANG").ok().as_deref()))
}

/// The showcase of this run, if one is switched on.
pub fn current() -> Option<&'static Showcase> {
    static DATA: OnceLock<Option<Showcase>> = OnceLock::new();
    DATA.get_or_init(|| lang().map(Showcase::new)).as_ref()
}

/// The worker machine that holds a ready issue back in `GITOODO_TEST_HOST_WAIT` runs.
const HOST_WAIT_MACHINE: &str = "werkbank";

/// One ready issue waits for the machine [`HOST_WAIT_MACHINE`] (#1643):
/// `GITOODO_TEST_HOST_WAIT=offline`, `machine_paused`, `disk_low` or `build_budget` (#1804);
/// anything else adds none.
fn host_wait_reason() -> Option<&'static str> {
    match std::env::var("GITOODO_TEST_HOST_WAIT").ok()?.as_str() {
        "offline" => Some("offline"),
        "machine_paused" => Some("machine_paused"),
        "disk_low" => Some("disk_low"),
        "build_budget" => Some("build_budget"),
        _ => None,
    }
}

/// Every ready issue of the second repository waits for a Windows machine nobody has
/// (`GITOODO_TEST_BLOCKADE=1`, #2531): the repository card and page show "nothing can start".
fn blockade() -> bool {
    std::env::var("GITOODO_TEST_BLOCKADE").as_deref() == Ok("1")
}

/// The weekly review card shows at start (`GITOODO_TEST_WEEKLY_REVIEW=1`): the page forgets the
/// week it last offered the review, so the review is due.
pub fn weekly_review_due() -> bool {
    current().is_some() && std::env::var("GITOODO_TEST_WEEKLY_REVIEW").as_deref() == Ok("1")
}

/// The board's services are down while the file `GITOODO_TEST_SERVICES_DOWN` names exists
/// (#1649): the classifier's read model fails as a failed start and the dispatcher reads as
/// offline. Creating and removing the file during a run lets a check watch the services fail and
/// come back without a real orchestrator.
pub fn services_down() -> bool {
    current().is_some()
        && std::env::var_os("GITOODO_TEST_SERVICES_DOWN")
            .is_some_and(|path| !path.is_empty() && std::path::Path::new(&path).exists())
}

/// The dispatcher runs without a worker (`GITOODO_TEST_SHOWCASE_IDLE=1`, #1649), so the setup
/// assistant's last step waits for the first worker. The board keeps its sessions; the repos hold
/// the whole label catalogue, so the steps before the worker step are done.
pub fn idle() -> bool {
    std::env::var("GITOODO_TEST_SHOWCASE_IDLE").as_deref() == Ok("1")
}

/// Running sessions besides the board's own (`GITOODO_TEST_SHOWCASE_SESSIONS=N`, N the total, at
/// most 24): a crowded grid for checks of the real app (#915).
pub fn extra_sessions() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("GITOODO_TEST_SHOWCASE_SESSIONS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .map_or(0, |total| total.min(24).saturating_sub(BOARD_WORKERS))
    })
}

/// Ready issues in no release in the first repository (`GITOODO_TEST_SHOWCASE_BACKLOG=N`, at most
/// 300, numbered from [`BACKLOG_FIRST`]): a long "add issues" list for real-app checks of the
/// release dialogs, e.g. adding more than a membership change takes at once (#1685).
pub fn backlog() -> u64 {
    static N: OnceLock<u64> = OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("GITOODO_TEST_SHOWCASE_BACKLOG")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map_or(0, |n| n.min(300))
    })
}

/// First issue number of the backlog issues.
const BACKLOG_FIRST: u64 = 1000;

/// Workers of the board itself (its in-progress issues).
const BOARD_WORKERS: usize = 2 + 1;

/// First issue number of the extra sessions.
const EXTRA_FIRST: u64 = 300;

/// Every text of one language. Logins, hosts and repositories are invented.
struct Texts {
    /// Gitoodo's own notes on the card issue as the forge holds them (triage, resolver, lease),
    /// so the detail view shows their collapsed HTML (#1536).
    notes: [&'static str; 3],
    account_label: &'static str,
    base_url: &'static str,
    login: &'static str,
    name: &'static str,
    bot: &'static str,
    mates: [&'static str; 2],
    outsider: &'static str,
    /// The two repositories that plan releases and a third one that plans none (#1540).
    repos: [(&'static str, u64); 3],
    hosts: [&'static str; 2],
    /// Titles of the extra running sessions (`GITOODO_TEST_SHOWCASE_SESSIONS`, #915), cycled.
    extra: [&'static str; 6],
    /// Title stem of the backlog issues (`GITOODO_TEST_SHOWCASE_BACKLOG`, #1685).
    backlog: &'static str,
    hint: &'static str,
    /// Title of the next release; the one after it is [`LATER_TITLE`].
    milestone: &'static str,
    /// Titles of the release items merged last week.
    merged: [&'static str; 3],
    /// Titles of the second repository's release items merged last week ([`MERGED_SECOND`]).
    merged_second: [&'static str; 2],
    q_channel: Question,
    q_cache: (&'static str, &'static str),
    q_overdue: Question,
    q_approval: Question,
    /// `(repo index, number, title, readiness, labels)` of the issues nobody asks about.
    board: [(usize, u64, &'static str, Readiness, &'static [&'static str]); 11],
    /// `(repo index, number, title, linked issue, checks, mergeable)`.
    pulls: [(usize, u64, &'static str, u64, ChecksState, Mergeable); 3],
    failed_check: &'static str,
    chat: ChatTexts,
}

/// `(question, options as (label, consequence), recommendation)`.
type QuestionItem = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
);

struct Question {
    title: &'static str,
    context: &'static str,
    items: &'static [QuestionItem],
}

/// Texts of the scripted chat turn ([`FixtureChat`]).
struct ChatTexts {
    overview: &'static str,
    proposal_intro: &'static str,
    proposal_comment: &'static str,
    closing: &'static str,
}

const DE: Texts = Texts {
    notes: [
        "<details>\n<summary>Triage: Funktion, Priorität p2, Größe mittel</summary>\n\n\
         Priorität: Die Karte ist der Einstieg der App.  \nBereit für einen Worker.  \n\
         Gesetzte Labels: `feature`, `p2`\n\n<sub>Gesetzt von der Triage von Gitoodo mit einem \
         kleinen Modell. Änderst oder entfernst du ein Label, gilt deine Wahl.</sub>\n\n\
         </details>\n\n<!-- gitoodo:triage v1 type=feature priority=p2 size=m readiness=ready -->",
        "<details>\n<summary>gitoodo: Der Resolver hat dieses Issue wieder in Gang gebracht\
         </summary>\n\n- Festgefahren: Der Pull Request hat Konflikte mit seinem Basis-Branch.\n\
         - Erledigt: Auf dev neu aufgesetzt, zwei Tests angepasst.\n- Pull Request: #219\n\n\
         </details>\n\n<!-- gitoodo:resolver run=r-214 -->",
        "<details>\n<summary>Gitoodo arbeitet daran (macbook)</summary>\n\n\
         Details: Issue einem Worker zugewiesen.\n\n</details>\n",
    ],
    account_label: "Kiezwerk",
    base_url: "https://git.kiezwerk.dev",
    login: "jule-brandt",
    name: "Jule",
    bot: "kiezwerk-bot",
    mates: ["tobias-renner", "aylin-demir"],
    outsider: "hafenkran42",
    repos: [
        ("kiezwerk/pegelstand", 4127),
        ("kiezwerk/radkeller", 4133),
        ("kiezwerk/hofladen", 4139),
    ],
    hosts: ["werkbank", "mac-mini"],
    extra: [
        "Offline-Modus für die Messwerte",
        "Pegelwarnung als Mitteilung",
        "Export der Messreihe als CSV",
        "Barrierefreie Beschriftung der Karte",
        "Ladezeit der Startseite halbieren",
        "Stellplatz-Suche nach Entfernung",
    ],
    backlog: "Aufgabe aus dem Rückstand",
    hint: "(Antwort z. B. `1a` oder `2 ja`)",
    milestone: "1.4",
    merged: [
        "Pegelverlauf der letzten 48 Stunden",
        "Messstellen nach Entfernung sortieren",
        "Einheiten in den Einstellungen wählbar",
    ],
    merged_second: [
        "Öffnungszeiten der Werkstatt pflegen",
        "Termin ohne Konto buchen",
    ],
    q_channel: Question {
        title: "Hochwasser-Warnung: Datenquelle und Schwelle festlegen",
        context: "Die Warnung ist fertig, PR #216 wartet nur noch auf diese zwei Entscheidungen.",
        items: &[
            (
                "Woher sollen die Warnstufen kommen?",
                &[
                    ("Pegelonline-Daten", "amtlich, alle 15 Minuten aktualisiert"),
                    (
                        "Eigene Schwellen je Messstelle",
                        "flexibel, aber Pflegeaufwand",
                    ),
                ],
                "a",
            ),
            (
                "Push-Mitteilung schon ab Warnstufe 1 senden? (yes/no)",
                &[],
                "no",
            ),
        ],
    },
    q_cache: (
        "Offline-Modus: Wie lange sollen Messwerte im Cache bleiben?",
        "Ich kann die letzten Messwerte lokal speichern, damit die App auch ohne Netz etwas \
         zeigt. 24 Stunden reichen für die Diagramme, eine Woche bräuchte etwa 3 MB pro \
         Messstelle. Was ist dir lieber?",
    ),
    q_overdue: Question {
        title: "Android 8 nicht mehr unterstützen?",
        context: "Die neue Kalender-Bibliothek braucht Android 9; laut Statistik nutzen 1,7 % \
                  noch Android 8.",
        items: &[("Mindestversion auf Android 9 anheben? (yes/no)", &[], "yes")],
    },
    q_approval: Question {
        title: "Ersatzteile per Kamera erfassen",
        context: "Das Issue stammt von einem Konto ohne Schreibrechte. Erst nach deiner Freigabe \
                  übernimmt es ein Worker.",
        items: &[("Issue für die Worker freigeben? (yes/no)", &[], "yes")],
    },
    board: [
        (
            0,
            198,
            "Messstellen-Karte: Pegel bei kleinem Zoom bündeln",
            Readiness::InProgress,
            &["in-progress", "enhancement"],
        ),
        (
            0,
            203,
            "Widget für den Sperrbildschirm",
            Readiness::InProgress,
            &["in-progress", "enhancement"],
        ),
        (
            0,
            217,
            "Diagramm: Zeitachse in Ortszeit anzeigen",
            Readiness::InReview,
            &["in-review", "bug"],
        ),
        (
            0,
            224,
            "Dunkles Kartenthema",
            Readiness::Ready,
            &["ready", "enhancement"],
        ),
        (
            0,
            226,
            "Favoriten zwischen Geräten synchronisieren",
            Readiness::Ready,
            &["ready", "enhancement"],
        ),
        (
            0,
            229,
            "Messstelle Dömitz liefert seit Montag keine Werte",
            Readiness::Blocked,
            &["blocked", "bug"],
        ),
        (
            1,
            79,
            "Terminbuchung: Erinnerung per E-Mail",
            Readiness::InProgress,
            &["in-progress", "enhancement"],
        ),
        (
            1,
            84,
            "Ersatzteilliste als CSV exportieren",
            Readiness::Ready,
            &["ready", "enhancement"],
        ),
        (
            1,
            91,
            "Kontraste im Buchungsformular verbessern",
            Readiness::Ready,
            &["ready", "accessibility"],
        ),
        (
            2,
            12,
            "Öffnungszeiten auf der Startseite zeigen",
            Readiness::Ready,
            &["ready", "enhancement"],
        ),
        (
            2,
            15,
            "Bestellbestätigung landet im Spam",
            Readiness::Ready,
            &["ready", "bug"],
        ),
    ],
    pulls: [
        (
            0,
            216,
            "Hochwasser-Warnung aus Pegelonline-Daten",
            214,
            ChecksState::Success,
            Mergeable::Yes,
        ),
        (
            0,
            219,
            "Zeitachse der Diagramme in Ortszeit",
            217,
            ChecksState::Failure,
            Mergeable::Yes,
        ),
        (
            1,
            90,
            "Erinnerungsmail mit Kalenderdatei",
            79,
            ChecksState::Pending,
            Mergeable::Unknown,
        ),
    ],
    failed_check: "Fehlgeschlagen nach 2 min",
    chat: ChatTexts {
        overview: "Drei Worker laufen: pegelstand #198 (Karte), #203 (Sperrbildschirm-Widget) \
                   und radkeller #79 (Erinnerungsmail). Sechs Issues warten auf einen freien Platz.\n\n\
                   Auf dich warten vier Fragen, eine davon ist überfällig: radkeller #87 \
                   (Android 8). In pegelstand #219 schlägt `ci/test` fehl, der Test der \
                   Zeitzonen-Umrechnung.",
        proposal_intro: "Ich schlage vor, den Worker von #217 mit einem Hinweis auf den \
                         fehlgeschlagenen Test weiterarbeiten zu lassen:",
        proposal_comment: "`ci/test` schlägt in PR #219 fehl: Die Zeitzonen-Umrechnung erwartet \
                           UTC. Bitte den Test auf Europe/Berlin umstellen und die Sommerzeit \
                           prüfen.",
        closing: "Der Kommentar geht erst raus, wenn du ihn übernimmst.",
    },
};

const EN: Texts = Texts {
    notes: [
        "<details>\n<summary>Triage: feature, priority p2, size medium</summary>\n\n\
         Priority: the map is the app's way in.  \nReady for a worker.  \n\
         Labels set: `feature`, `p2`\n\n<sub>Set by Gitoodo's triage with a small model. Change \
         or remove a label and your choice stays.</sub>\n\n\
         </details>\n\n<!-- gitoodo:triage v1 type=feature priority=p2 size=m readiness=ready -->",
        "<details>\n<summary>gitoodo: the resolver got this issue moving again</summary>\n\n\
         - Stuck: the pull request conflicts with its base branch.\n\
         - Done: Rebased onto dev and fixed two tests.\n- Pull request: #219\n\n\
         </details>\n\n<!-- gitoodo:resolver run=r-214 -->",
        "<details>\n<summary>Gitoodo is working on this (macbook)</summary>\n\n\
         Details: Issue assigned to worker.\n\n</details>\n",
    ],
    account_label: "Harborlight",
    base_url: "https://git.harborlight.dev",
    login: "maya-quinn",
    name: "Maya",
    bot: "harborlight-bot",
    mates: ["theo-lindgren", "priya-raman"],
    outsider: "saltmarsh-dev",
    repos: [
        ("harborlight/tidewatch", 4127),
        ("harborlight/trailkit", 4133),
        ("harborlight/driftlog", 4139),
    ],
    hosts: ["workbench", "mac-mini"],
    extra: [
        "Offline mode for the readings",
        "Water level alert as a notification",
        "Export the series as CSV",
        "Accessible labels on the map",
        "Halve the start page's load time",
        "Find a parking spot by distance",
    ],
    backlog: "Backlog task",
    hint: "(answer e.g. `1a` or `2 yes`)",
    milestone: "1.4",
    merged: [
        "Tide chart for the last 48 hours",
        "Sort stations by distance",
        "Choose units in the settings",
    ],
    merged_second: ["Offline maps for saved routes", "Share a route as a link"],
    q_channel: Question {
        title: "Storm alerts: pick the data source and threshold",
        context: "The alert is done; PR #216 only waits for these two decisions.",
        items: &[
            (
                "Where should the alert levels come from?",
                &[
                    ("NOAA tide stations", "official, updated every 6 minutes"),
                    (
                        "Our own threshold per station",
                        "flexible, but needs upkeep",
                    ),
                ],
                "a",
            ),
            (
                "Send a push notification from level 1 on? (yes/no)",
                &[],
                "no",
            ),
        ],
    },
    q_cache: (
        "Offline mode: how long should readings stay cached?",
        "I can keep the latest readings on the device so the app still shows something without \
         a connection. 24 hours is enough for the charts; a week would need about 3 MB per \
         station. Which do you prefer?",
    ),
    q_overdue: Question {
        title: "Drop support for Android 8?",
        context: "The new map library needs Android 9; 1.7 % of our users are still on \
                  Android 8.",
        items: &[(
            "Raise the minimum version to Android 9? (yes/no)",
            &[],
            "yes",
        )],
    },
    q_approval: Question {
        title: "Import routes from GPX files",
        context: "This issue comes from an account without write access. A worker picks it up \
                  only after your approval.",
        items: &[("Release the issue to the workers? (yes/no)", &[], "yes")],
    },
    board: [
        (
            0,
            198,
            "Station map: cluster markers when zoomed out",
            Readiness::InProgress,
            &["in-progress", "enhancement"],
        ),
        (
            0,
            203,
            "Lock screen widget",
            Readiness::InProgress,
            &["in-progress", "enhancement"],
        ),
        (
            0,
            217,
            "Charts: show the time axis in local time",
            Readiness::InReview,
            &["in-review", "bug"],
        ),
        (
            0,
            224,
            "Dark map theme",
            Readiness::Ready,
            &["ready", "enhancement"],
        ),
        (
            0,
            226,
            "Sync favourite stations across devices",
            Readiness::Ready,
            &["ready", "enhancement"],
        ),
        (
            0,
            229,
            "Station Half Moon Bay has sent no readings since Monday",
            Readiness::Blocked,
            &["blocked", "bug"],
        ),
        (
            1,
            79,
            "Elevation profile for every route",
            Readiness::InProgress,
            &["in-progress", "enhancement"],
        ),
        (
            1,
            84,
            "Export routes as GPX",
            Readiness::Ready,
            &["ready", "enhancement"],
        ),
        (
            1,
            91,
            "Improve contrast on the trail cards",
            Readiness::Ready,
            &["ready", "accessibility"],
        ),
        (
            2,
            12,
            "Show the latest log entry on the start page",
            Readiness::Ready,
            &["ready", "enhancement"],
        ),
        (
            2,
            15,
            "Sync stalls on slow connections",
            Readiness::Ready,
            &["ready", "bug"],
        ),
    ],
    pulls: [
        (
            0,
            216,
            "Storm alerts from NOAA tide stations",
            214,
            ChecksState::Success,
            Mergeable::Yes,
        ),
        (
            0,
            219,
            "Show chart time axis in local time",
            217,
            ChecksState::Failure,
            Mergeable::Yes,
        ),
        (
            1,
            90,
            "Elevation profile from the route's track points",
            79,
            ChecksState::Pending,
            Mergeable::Unknown,
        ),
    ],
    failed_check: "Failing after 2m",
    chat: ChatTexts {
        overview: "Three workers are running: tidewatch #198 (map), #203 (lock screen widget) \
                   and trailkit #79 (elevation profile). Six issues wait for a free slot.\n\n\
                   Four questions wait for you, one of them overdue: trailkit #87 (Android 8). \
                   In tidewatch #219 `ci/test` fails, the time zone conversion test.",
        proposal_intro: "I suggest letting the worker of #217 continue with a note on the \
                         failing test:",
        proposal_comment: "`ci/test` fails in PR #219: the time zone conversion expects UTC. \
                           Please switch the test to America/Los_Angeles and check daylight \
                           saving time.",
        closing: "Nothing is posted until you apply it.",
    },
};

/// The data of one showcase run.
pub struct Showcase {
    texts: &'static Texts,
    /// The releases of each repository, in the order of [`Texts::repos`]; the release dialogs
    /// change them (#1552, #1540).
    plans: Vec<Mutex<Plan>>,
}

/// Forge ids of the planned releases of the first repository (#1552): the next one and the one
/// after it.
const NEXT_RELEASE: u64 = 41;
const LATER_RELEASE: u64 = 42;
const LATER_TITLE: &str = "1.5";
/// Forge ids and titles of the planned releases of the second repository (#1540).
const SECOND_NEXT: u64 = 61;
const SECOND_LATER: u64 = 62;
const SECOND_NEXT_TITLE: &str = "2.0";
const SECOND_LATER_TITLE: &str = "2.1";
/// Tags each repository holds from an earlier release (#1540): naming a release like one of them
/// in "Bearbeiten …" warns that completing it would meet that tag.
const EARLIER_TAGS: [&str; 2] = ["1.3", "1.9"];
/// The commit the earlier tags point to (invented).
const EARLIER_COMMIT: &str = "9e41b07c2d5a8f63e1047b9cd8a2f5e6c3b1d470";
/// Issues of the next release merged last week; their titles are [`Texts::merged`].
const MERGED: [u64; 3] = [205, 208, 211];
/// The same in the second repository; their titles are [`Texts::merged_second`].
const MERGED_SECOND: [u64; 2] = [82, 85];
/// `(issue, issue it depends on)` in the first repository: the parent 224 pulls its sub-issues,
/// the question 221 and 226, into the next release without making them members (#1530).
/// Its blocker 229 belongs to the later release.
const DEPENDS: [(u64, u64); 3] = [(224, CACHE), (224, 226), (224, 229)];

/// The releases of one repository as the test forge has them (#1552): its milestones,
/// which issue sits in which, and the autopilot's release focus. The release dialogs change it
/// through the test forge ([`crate::test_access`]) until the app exits.
#[derive(Debug, Clone)]
pub struct Plan {
    pub milestones: Vec<Milestone>,
    /// Issue number to the id of its milestone.
    pub member: BTreeMap<u64, u64>,
    /// As the person last chose it ("Autopilot works on").
    pub focus: ReleaseFocus,
    /// Whether the autopilot may take ready issues in no release while the focus holds.
    pub overflow: bool,
    pub admitted: Vec<u64>,
    /// Id of the next milestone created in the app.
    next_id: u64,
    /// Tags of an earlier release ([`EARLIER_TAGS`]) and those completing a release created
    /// (#1139).
    pub tags: Vec<TagRef>,
    /// Forge releases completing a release created (#1139).
    pub releases: Vec<ForgeRelease>,
}

impl Plan {
    /// The plan of repository `repo`: the first two plan a next and a later release with due
    /// dates and issues open, in progress and merged; the third plans none (#1540).
    fn new(t: &Texts, repo: usize) -> Self {
        let milestone = |id, title: &str, due| Milestone {
            id,
            title: title.into(),
            open: true,
            due: Some(day(due)),
            description: String::new(),
            group_id: None,
        };
        let tag = |name: &str| TagRef {
            name: name.into(),
            commit: EARLIER_COMMIT.into(),
        };
        let (milestones, member, tags) = match repo {
            0 => (
                vec![
                    milestone(NEXT_RELEASE, t.milestone, 12),
                    milestone(LATER_RELEASE, LATER_TITLE, 40),
                ],
                [CARD, 198, 203, 217, 224]
                    .into_iter()
                    .chain(MERGED)
                    .map(|n| (n, NEXT_RELEASE))
                    .chain([(229, LATER_RELEASE)])
                    .collect(),
                vec![tag(EARLIER_TAGS[0])],
            ),
            1 => (
                vec![
                    milestone(SECOND_NEXT, SECOND_NEXT_TITLE, 19),
                    milestone(SECOND_LATER, SECOND_LATER_TITLE, 54),
                ],
                [79, 84]
                    .into_iter()
                    .chain(MERGED_SECOND)
                    .map(|n| (n, SECOND_NEXT))
                    .chain([(91, SECOND_LATER)])
                    .collect(),
                vec![tag(EARLIER_TAGS[1])],
            ),
            _ => (Vec::new(), BTreeMap::new(), Vec::new()),
        };
        Self {
            milestones,
            member,
            focus: ReleaseFocus::Next,
            overflow: false,
            admitted: Vec::new(),
            next_id: 50 + 20 * repo as u64,
            tags,
            releases: Vec::new(),
        }
    }

    /// The milestone issue `number` sits in.
    pub fn milestone_of(&self, number: u64) -> Option<&Milestone> {
        let id = self.member.get(&number)?;
        self.milestones.iter().find(|m| m.id == *id)
    }

    /// Adds an open milestone and returns it.
    pub fn create(&mut self, title: &str, description: &str, due: Option<String>) -> Milestone {
        let created = Milestone {
            id: self.next_id,
            title: title.into(),
            open: true,
            due,
            description: description.into(),
            group_id: None,
        };
        self.next_id += 1;
        self.milestones.push(created.clone());
        created
    }

    /// Deletes the milestone `id`; its issues are in none any more, as on a forge.
    pub fn delete(&mut self, id: u64) {
        self.milestones.retain(|m| m.id != id);
        self.member.retain(|_, m| *m != id);
    }
}

/// Issue numbers of the questions: the deadline card, the free text, the overdue and the
/// approval question.
pub const CARD: u64 = 214;
const CACHE: u64 = 221;
const OVERDUE: u64 = 87;
const APPROVAL: u64 = 93;
/// Issue the chat proposes a comment on.
pub const CHAT_TARGET: u64 = 217;

fn day(days: i64) -> String {
    let date = (OffsetDateTime::now_utc() + Duration::days(days)).date();
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn ago(minutes: i64) -> OffsetDateTime {
    OffsetDateTime::now_utc() - Duration::minutes(minutes)
}

impl Showcase {
    /// The extra running sessions as `(repo index, number, title)`.
    fn extras(&self) -> Vec<(usize, u64, String)> {
        let t = self.texts;
        (0..extra_sessions())
            .map(|k| {
                let title = t.extra[k % t.extra.len()];
                let title = if k < t.extra.len() {
                    title.to_owned()
                } else {
                    format!("{title} ({})", k / t.extra.len() + 1)
                };
                (k % 2, EXTRA_FIRST + k as u64, title)
            })
            .collect()
    }

    /// Title of the issue a worker (`account/owner/name#n`) works on, for its terminal.
    pub fn title_of(&self, issue: &str) -> String {
        let number = issue
            .rsplit_once('#')
            .and_then(|(_, n)| n.parse::<u64>().ok())
            .unwrap_or(0);
        self.texts
            .board
            .iter()
            .find(|b| b.1 == number)
            .map(|b| b.2.to_owned())
            .or_else(|| {
                self.extras()
                    .into_iter()
                    .find(|e| e.1 == number)
                    .map(|e| e.2)
            })
            .unwrap_or_default()
    }

    pub(crate) fn new(lang: Lang) -> Self {
        let texts = match lang {
            Lang::De => &DE,
            Lang::En => &EN,
        };
        Self {
            texts,
            plans: (0..texts.repos.len())
                .map(|repo| Mutex::new(Plan::new(texts, repo)))
                .collect(),
        }
    }

    /// The releases of repository `repo` (its index) as they are now (#1552).
    pub fn plan(&self, repo: usize) -> Option<MutexGuard<'_, Plan>> {
        self.plans
            .get(repo)
            .map(|plan| plan.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Stores the autopilot's release focus of `repo` (its full name).
    pub fn set_focus(&self, repo: &str, focus: ReleaseFocus) {
        let index = self.texts.repos.iter().position(|r| r.0 == repo);
        if let Some(mut plan) = index.and_then(|i| self.plan(i)) {
            plan.focus = focus;
        }
    }

    /// Stores whether the focus of `repo` may overflow to the issues in no release.
    pub fn set_overflow(&self, repo: &str, on: bool) {
        let index = self.texts.repos.iter().position(|r| r.0 == repo);
        if let Some(mut plan) = index.and_then(|i| self.plan(i)) {
            plan.overflow = on;
        }
    }

    /// Lets the issues `numbers` of `repo` start without a release.
    pub fn admit(&self, repo: &str, numbers: &[u64]) {
        let index = self.texts.repos.iter().position(|r| r.0 == repo);
        if let Some(mut plan) = index.and_then(|i| self.plan(i)) {
            plan.admitted.extend_from_slice(numbers);
        }
    }

    /// `(number, title)` of the issues of repository `repo` merged last week, members of its
    /// next release.
    fn merged(&self, repo: usize) -> Vec<(u64, &'static str)> {
        let t = self.texts;
        match repo {
            0 => MERGED.into_iter().zip(t.merged).collect(),
            1 => MERGED_SECOND.into_iter().zip(t.merged_second).collect(),
            _ => Vec::new(),
        }
    }

    /// The closed issues of repository `repo`'s next release (merged last week), for the
    /// forge's milestone reads.
    pub fn merged_issues(&self, repo: usize) -> Vec<Issue> {
        let t = self.texts;
        self.merged(repo)
            .into_iter()
            .map(|(number, title)| Issue {
                open: false,
                ..self.issue(
                    repo,
                    number,
                    title,
                    String::new(),
                    &[],
                    Vec::new(),
                    t.bot,
                    ago(3 * 24 * 60),
                )
            })
            .collect()
    }

    /// The release view of repository `repo` and, per issue, what the board shows of it:
    /// computed like the classifier does it from the forge's milestones ([`Plan`]).
    fn releases(&self, repo: usize, plan: &Plan, issues: &mut [IssueModel]) -> ReleaseModel {
        let merged = self.merged(repo);
        let depends: &[(u64, u64)] = if repo == 0 { &DEPENDS } else { &[] };
        let open = issues.iter().map(|i| (i.number, true));
        let inputs: Vec<Input> = open
            .chain(merged.iter().map(|(n, _)| (*n, false)))
            .map(|(number, open)| Input {
                number,
                open,
                labels: BTreeSet::new(),
                dependencies: depends
                    .iter()
                    .filter(|(n, _)| *n == number)
                    .map(|(_, dep)| *dep)
                    .collect(),
                milestone: plan.member.get(&number).copied(),
            })
            .collect();
        let title_of = |number: u64| {
            issues
                .iter()
                .find(|i| i.number == number)
                .map(|i| i.title.clone())
                .or_else(|| {
                    merged
                        .iter()
                        .find(|(n, _)| *n == number)
                        .map(|(_, title)| (*title).to_owned())
                })
                .unwrap_or_default()
        };
        let state_of = |number: u64| match issues.iter().find(|i| i.number == number) {
            None => State::Merged,
            Some(i) if matches!(i.readiness, Readiness::InProgress | Readiness::InReview) => {
                State::InProgress
            }
            Some(_) => State::Open,
        };
        let next = release::next_release(&plan.milestones);
        let scope = release::scope(&inputs, next);
        let via = release::pulled_by(&inputs, &scope);
        let item = |input: &Input, reason: Reason, via: Option<u64>| Item {
            number: input.number,
            title: title_of(input.number),
            html_url: self.url(repo, "issues", input.number),
            state: state_of(input.number),
            reason,
            blockers: release::blockers(input, &inputs),
            late_blockers: Default::default(),
            via,
            repo: None,
            labels: issues
                .iter()
                .find(|i| i.number == input.number)
                .map(|i| i.labels.clone())
                .unwrap_or_default(),
            queue: None,
        };
        let mut items: Vec<Item> = inputs
            .iter()
            .filter_map(|i| {
                let reason = scope.get(&i.number)?;
                Some(item(i, *reason, via.get(&i.number).copied()))
            })
            .collect();
        release::sort(&mut items);
        let planned = release::planning_order(&plan.milestones);
        let releases = planned
            .iter()
            .map(|m| {
                let is_next = next == Some(m.id);
                let mut own: Vec<Item> = if is_next {
                    items.clone()
                } else {
                    inputs
                        .iter()
                        .filter(|i| i.milestone == Some(m.id))
                        .map(|i| item(i, Reason::Milestone, None))
                        .collect()
                };
                release::sort(&mut own);
                PlannedRelease {
                    id: m.id,
                    title: m.title.clone(),
                    due: m.due.clone(),
                    next: is_next,
                    items: own,
                    forecast: None,
                }
            })
            .collect();
        let titles: Vec<(u64, String)> = planned.iter().map(|m| (m.id, m.title.clone())).collect();
        let focus = release::focus(&plan.focus, &inputs, next, Some(&titles))
            .allowing_overflow(plan.overflow)
            .admitting(&plan.admitted, &inputs);
        let first = release::first_in_queue(&inputs, next);
        let next_title = planned
            .iter()
            .find(|m| Some(m.id) == next)
            .map(|m| m.title.clone());
        for issue in issues.iter_mut() {
            let number = issue.number;
            let own = plan.milestone_of(number);
            issue.milestone = own.map(|m| m.title.clone());
            issue.release = scope.get(&number).copied();
            issue.next_release = first.contains(&number);
            issue.release_title = own
                .filter(|m| planned.iter().any(|p| p.id == m.id))
                .map(|m| m.title.clone())
                .or_else(|| next_title.clone().filter(|_| issue.release.is_some()));
            issue.outside_focus = !focus.admits(number);
        }
        let mut model = ReleaseModel {
            enabled: true,
            items,
            releases,
            focus,
            closed: release::closed_releases(&plan.milestones),
        };
        release::mark_late_blockers(&mut model);
        model
    }

    pub fn account_label(&self) -> &'static str {
        self.texts.account_label
    }

    pub fn base_url(&self) -> &'static str {
        self.texts.base_url
    }

    pub fn login(&self) -> &'static str {
        self.texts.login
    }

    /// Display name of the fixture user.
    pub fn display_name(&self) -> String {
        let [first, last] = match self.texts.login.split_once('-') {
            Some((a, b)) => [a, b],
            None => [self.texts.login, ""],
        };
        let cap = |s: &str| {
            let mut c = s.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        };
        format!("{} {}", cap(first), cap(last)).trim().to_owned()
    }

    /// Whether `login` holds write access in the showcase repos (forwarding candidates).
    pub fn trusted(&self, login: &str) -> bool {
        self.texts.mates.contains(&login) || login == self.texts.login
    }

    pub fn repos(&self) -> Vec<Repo> {
        self.texts
            .repos
            .iter()
            .map(|(full_name, id)| Repo {
                full_name: (*full_name).into(),
                owner: full_name.split('/').next().unwrap_or_default().into(),
                size_kb: None,
                forge_id: *id,
                html_url: format!("{}/{full_name}", self.texts.base_url),
            })
            .collect()
    }

    fn url(&self, repo: usize, path: &str, number: u64) -> String {
        format!(
            "{}/{}/{path}/{number}",
            self.texts.base_url, self.texts.repos[repo].0
        )
    }

    fn block(&self, id: &str, kind: &str, q: &Question, deadline: Option<String>) -> String {
        let t = self.texts;
        let mut out = format!(
            "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"{kind}\" -->\n@{} **{}** {}\n{}\n",
            t.login, t.name, t.hint, q.context
        );
        if let Some(deadline) = deadline {
            out.push_str(&format!("Deadline: {deadline}\n"));
        }
        for (n, (question, options, recommendation)) in q.items.iter().enumerate() {
            out.push_str(&format!("{}. {question}\n", n + 1));
            for (key, (label, consequence)) in ["a", "b", "c", "d"].iter().zip(options.iter()) {
                out.push_str(&format!("   {key}) {label} – {consequence}\n"));
            }
            out.push_str(&format!("   Recommendation: {recommendation}\n"));
        }
        out.push_str("<!-- /gitoodo:questions -->");
        out
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one literal issue per call keeps the data readable"
    )]
    fn issue(
        &self,
        repo: usize,
        number: u64,
        title: &str,
        body: String,
        labels: &[&str],
        assignees: Vec<String>,
        author: &str,
        updated: OffsetDateTime,
    ) -> Issue {
        Issue {
            repo: self.texts.repos[repo].0.into(),
            number,
            kind: IssueKind::Issue,
            title: title.into(),
            body,
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            assignees,
            author: author.into(),
            last_commenter: Some(author.into()),
            comments: 0,
            open: true,
            updated_at: updated,
            html_url: self.url(repo, "issues", number),
        }
    }

    /// Open issues per repository: the four questions to the user and the board's issues.
    pub fn issues(&self) -> Vec<Vec<Issue>> {
        let t = self.texts;
        let me = || vec![t.login.to_owned()];
        let mut repos = vec![
            vec![
                self.issue(
                    0,
                    CARD,
                    t.q_channel.title,
                    self.block("alert-source", "worker", &t.q_channel, Some(day(1))),
                    &["needs-human", "in-review"],
                    vec![
                        t.login.to_owned(),
                        t.mates[0].to_owned(),
                        t.mates[1].to_owned(),
                    ],
                    t.bot,
                    ago(23),
                ),
                self.issue(
                    0,
                    CACHE,
                    t.q_cache.0,
                    t.q_cache.1.into(),
                    &["needs-human"],
                    vec![t.login.to_owned(), t.mates[0].to_owned()],
                    t.bot,
                    ago(97),
                ),
            ],
            vec![
                self.issue(
                    1,
                    OVERDUE,
                    t.q_overdue.title,
                    self.block("min-sdk", "worker", &t.q_overdue, Some(day(-2))),
                    &["needs-human"],
                    me(),
                    t.bot,
                    ago(3 * 24 * 60 + 41),
                ),
                self.issue(
                    1,
                    APPROVAL,
                    t.q_approval.title,
                    self.block("approve-93", "approval", &t.q_approval, None),
                    &["needs-human", "needs-approval"],
                    me(),
                    t.outsider,
                    ago(5 * 60 + 12),
                ),
            ],
            Vec::new(),
        ];
        for (i, (repo, number, title, _, labels)) in t.board.iter().enumerate() {
            let minutes = 60 * (i as i64 * 7 + 3) + 17;
            repos[*repo].push(self.issue(
                *repo,
                *number,
                title,
                String::new(),
                labels,
                Vec::new(),
                t.bot,
                ago(minutes),
            ));
        }
        for (k, (repo, number, title)) in self.extras().into_iter().enumerate() {
            repos[repo].push(self.issue(
                repo,
                number,
                &title,
                String::new(),
                &["in-progress", "enhancement"],
                Vec::new(),
                t.bot,
                ago(30 + k as i64 * 11),
            ));
        }
        for k in 0..backlog() {
            repos[0].push(self.issue(
                0,
                BACKLOG_FIRST + k,
                &format!("{} {}", t.backlog, k + 1),
                String::new(),
                &["ready", "enhancement"],
                Vec::new(),
                t.bot,
                ago(24 * 60 + k as i64 * 37),
            ));
        }
        repos
    }

    pub fn pulls(&self, repo: usize) -> Vec<PullStatus> {
        let t = self.texts;
        t.pulls
            .iter()
            .filter(|p| p.0 == repo)
            .map(|(_, number, title, linked, checks, mergeable)| PullStatus {
                body: String::new(),
                head_branch: String::new(),
                labels: Vec::new(),
                author: String::new(),
                by_orchestrator: false,
                author_gone: false,
                outside_care: false,
                orphan: None,
                number: *number,
                title: (*title).into(),
                html_url: self.url(repo, "pulls", *number),
                linked_issues: vec![*linked],
                checks: *checks,
                failed_checks: if *checks == ChecksState::Failure {
                    vec![FailedCheck {
                        name: "ci/test".into(),
                        description: Some(t.failed_check.into()),
                        url: Some(format!(
                            "{}/{}/actions/runs/{}",
                            t.base_url, t.repos[repo].0, 1873
                        )),
                    }]
                } else {
                    Vec::new()
                },
                mergeable: *mergeable,
                updated_at: Some(ago(38 + *number as i64 % 50)),
                draft: false,
                fork: false,
            })
            .collect()
    }

    /// Gitoodo's own notes on the card issue, oldest first: `(issue number, comment)`.
    pub fn notes(&self) -> Vec<(u64, Comment)> {
        let t = self.texts;
        t.notes
            .iter()
            .zip(1u64..)
            .map(|(body, n)| {
                let id = CARD * 100 + n;
                let comment = Comment {
                    id,
                    author: t.bot.into(),
                    body: (*body).to_owned(),
                    created_at: ago(240 - 60 * i64::try_from(n).unwrap_or(0)),
                    html_url: format!("{}#comment-{id}", self.url(0, "issues", CARD)),
                };
                (CARD, comment)
            })
            .collect()
    }

    /// Last week's threads for the weekly review: closed issues, merged pulls and questions the
    /// user answered from the app, each with its comments.
    pub fn threads(&self, repo: usize) -> Vec<(ThreadHead, Vec<Comment>)> {
        let t = self.texts;
        // (number, pull, days ago closed, answered question)
        let rows: &[(u64, bool, i64, bool)] = if repo == 0 {
            &[
                (205, false, 6, false),
                (207, true, 6, false),
                (208, false, 4, true),
                (210, true, 4, false),
                (211, false, 2, true),
                (213, true, 1, false),
            ]
        } else if repo == 1 {
            &[
                (82, false, 5, false),
                (85, false, 3, true),
                (86, true, 3, false),
            ]
        } else {
            &[(9, false, 4, false)]
        };
        rows.iter()
            .map(|(number, pull, days, answered)| {
                let closed = ago(days * 24 * 60 + 113);
                let asked = closed - Duration::hours(26);
                let mut comments = Vec::new();
                let body = if *answered {
                    comments.push(Comment {
                        id: number * 10 + 1,
                        author: t.login.into(),
                        body: format!("<!-- gitoodo:answer v2 id=\"q{number}\" -->\n1a"),
                        created_at: asked + Duration::minutes(47),
                        html_url: format!(
                            "{}#comment-{}",
                            self.url(repo, "issues", *number),
                            number * 10 + 1
                        ),
                    });
                    self.block(&format!("q{number}"), "worker", &t.q_channel, None)
                } else {
                    String::new()
                };
                let head = ThreadHead {
                    number: *number,
                    pull: *pull,
                    author: t.bot.into(),
                    body,
                    created_at: asked,
                    updated_at: closed,
                    open: false,
                    closed_at: Some(closed),
                    merged_at: pull.then_some(closed),
                    comments: u32::try_from(comments.len()).unwrap_or(0),
                };
                (head, comments)
            })
            .collect()
    }

    /// Closed issues of the last eight weeks for the overview's throughput chart.
    pub fn closed_times(&self, repo: usize) -> Vec<IssueTimes> {
        let per_week: [i64; 8] = match repo {
            0 => [2, 4, 3, 5, 2, 6, 4, 3],
            1 => [1, 0, 2, 1, 3, 1, 2, 1],
            _ => [0, 1, 0, 0, 1, 0, 0, 1],
        };
        let mut out = Vec::new();
        for (week, count) in per_week.iter().enumerate() {
            for n in 0..*count {
                let closed = ago(((week as i64) * 7 + n + 1) * 24 * 60 - 97);
                out.push(IssueTimes {
                    created_at: closed - Duration::hours(19 + n * 11),
                    closed_at: Some(closed),
                    open: false,
                });
            }
        }
        out
    }

    /// The classifier's view of the same issues: workers, queue, questions, release progress.
    pub fn read_model(&self, account: &str) -> ReadModel {
        let t = self.texts;
        let lease = |worker: &str, host: &str| LeaseHolder {
            worker: worker.into(),
            host: host.into(),
            expires_at: OffsetDateTime::now_utc() + Duration::minutes(173),
            active: true,
            origin: None,
            ours: host == "local",
            id: String::new(),
        };
        let mut repos: Vec<RepoModel> = (0..t.repos.len())
            .map(|repo| RepoModel {
                account_id: account.into(),
                full_name: t.repos[repo].0.into(),
                state: gitoodo_core::orchestration::config::RepoState::Active,
                issues: Vec::new(),
                release: ReleaseModel::default(),
                findings: Vec::new(),
                poll_error: None,
                poll_problem: None,
                polled_at: None,
            })
            .collect();
        let model =
            |repo: usize, number: u64, title: &str, readiness, labels: &[&str], score| IssueModel {
                number,
                title: title.into(),
                html_url: self.url(repo, "issues", number),
                labels: labels.iter().map(|l| (*l).to_owned()).collect(),
                readiness,
                created_at: None,
                dependencies: Vec::new(),
                cycle: false,
                cycle_parts: Vec::new(),
                score,
                milestone: None,
                boosted: false,
                reason: None,
                author: None,
                lease: None,
                host_wait: None,
                desktop_wait: None,
                overlap_wait: None,
                resource_wait: None,
                stall: None,
                resolver: None,
                passing: false,
                resolved_by: None,
                triage_waiting: None,
                desktop_moved: None,
                pull: None,
                ready: None,
                release: None,
                next_release: false,
                release_title: None,
                outside_focus: false,
                emergency_stop: None,
            };
        let questions = [
            (0, CARD, t.q_channel.title, Readiness::NeedsHuman, 412),
            (0, CACHE, t.q_cache.0, Readiness::NeedsHuman, 236),
            (1, OVERDUE, t.q_overdue.title, Readiness::NeedsHuman, 318),
            (
                1,
                APPROVAL,
                t.q_approval.title,
                Readiness::NeedsApproval,
                97,
            ),
        ];
        for (repo, number, title, readiness, score) in questions {
            repos[repo].issues.push(model(
                repo,
                number,
                title,
                readiness,
                &["needs-human"],
                score,
            ));
        }
        let mut worker = 0;
        for (i, (repo, number, title, readiness, labels)) in t.board.iter().enumerate() {
            let score = 540 - (i as i64) * 37 + (*number as i64 % 11);
            let mut row = model(*repo, *number, title, *readiness, labels, score);
            if *readiness == Readiness::InProgress {
                row.lease = Some(lease(&format!("w-{number}"), t.hosts[worker % 2]));
                worker += 1;
            }
            if let Some(pull) = t.pulls.iter().find(|p| p.3 == *number && p.0 == *repo) {
                row.pull = Some(LinkedPull {
                    number: pull.1,
                    html_url: self.url(*repo, "pulls", pull.1),
                    auto_merge: pull.4 == ChecksState::Success,
                    wait: None,
                });
            }
            repos[*repo].issues.push(row);
        }
        for (k, (repo, number, title)) in self.extras().into_iter().enumerate() {
            let mut row = model(
                repo,
                number,
                &title,
                Readiness::InProgress,
                &["in-progress", "enhancement"],
                200 - k as i64,
            );
            row.lease = Some(lease(&format!("w-{number}"), t.hosts[(worker + k) % 2]));
            repos[repo].issues.push(row);
        }
        for k in 0..backlog() {
            repos[0].issues.push(model(
                0,
                BACKLOG_FIRST + k,
                &format!("{} {}", t.backlog, k + 1),
                Readiness::Ready,
                &["ready", "enhancement"],
                90 - k as i64,
            ));
        }
        if blockade() {
            // Autopilot on, every ready issue waits for a Windows machine nobody has (#2531).
            for issue in &mut repos[1].issues {
                if matches!(issue.readiness, Readiness::InProgress | Readiness::Ready) {
                    issue.readiness = Readiness::Ready;
                    issue.lease = None;
                    issue.labels = vec!["ready".to_owned(), "host:win".to_owned()];
                    issue.host_wait = Some(gitoodo_core::host_wait::HostWait {
                        os: None,
                        host: Some("win".to_owned()),
                        since: 0,
                        reason: Some(gitoodo_core::host_wait::WaitReason::NoPlatform),
                        limit: None,
                        login: None,
                        machines: Vec::new(),
                        tools: Vec::new(),
                        unusable: Vec::new(),
                        held_by: Vec::new(),
                        release: None,
                        favored: None,
                        escalated: false,
                        cause: None,
                    });
                }
            }
        }
        for repo in &mut repos {
            repo.issues
                .sort_by_key(|issue| std::cmp::Reverse(issue.score));
        }
        for (index, repo) in repos.iter_mut().enumerate() {
            let Some(plan) = self.plan(index).map(|p| p.clone()) else {
                continue;
            };
            repo.release = self.releases(index, &plan, &mut repo.issues);
            gitoodo_core::orchestration::read_model::settle_focus(repo);
            // As the classifier does it (#477): findings come from the forge's milestones, so
            // two releases tied for "next" in the release dialogs show the finding card (#1218).
            repo.findings = gitoodo_core::orchestration::findings::detect(&plan.milestones);
        }
        ReadModel {
            release_only: Vec::new(),
            polled_at: Some(ago(1)),
            repos,
        }
    }

    /// The running workers (`account/owner/name#n`), as the dispatcher lists them.
    pub fn workers(&self, account: &str) -> Vec<WorkerInfo> {
        use gitoodo_core::agent::issue_model::{Choice, Fallback, Property, Rule};

        let t = self.texts;
        let mut out = Vec::new();
        let mut index = 0;
        for (repo, number, _, readiness, _) in &t.board {
            if *readiness != Readiness::InProgress {
                continue;
            }
            out.push(WorkerInfo {
                model_choice: Some(Choice {
                    model: Some("sonnet".into()),
                    rule: match index {
                        0 => Rule::Table {
                            properties: vec![Property::SizeS],
                        },
                        1 => Rule::Label {
                            label: "model:retired".into(),
                        },
                        _ => Rule::Default,
                    },
                    fallback: (index == 1).then(|| Fallback {
                        requested: "retired".into(),
                        reason: "unknown_or_unavailable_model".into(),
                    }),
                }),
                issue: format!("{account}/{}#{number}", t.repos[*repo].0),
                worker: format!("w-{number}"),
                host: t.hosts[index % 2].into(),
                restarts: u32::from(index == 1),
                agent: Some(AgentKind::ClaudeCode),
                // Running for 12, 47 and 95 minutes: the sidebar shows how long each one runs.
                started_at: Some(ago([12, 47, 95][index % 3]).unix_timestamp()),
                held: false,
                disk_paused: false,
                limited: false,
                limited_until: None,
                idle: false,
                live: None,
                network_lost: false,
            });
            index += 1;
        }
        for (repo, number, _) in self.extras() {
            out.push(WorkerInfo {
                model_choice: None,
                issue: format!("{account}/{}#{number}", t.repos[repo].0),
                worker: format!("w-{number}"),
                host: t.hosts[index % 2].into(),
                restarts: 0,
                agent: Some(AgentKind::ClaudeCode),
                started_at: Some(ago(5 + 9 * index as i64).unix_timestamp()),
                held: false,
                disk_paused: false,
                limited: false,
                limited_until: None,
                idle: false,
                live: None,
                network_lost: false,
            });
            index += 1;
        }
        // Steering of the simulated dispatcher (#915): ended sessions leave, held ones say so.
        out.retain_mut(|w| {
            let steered = crate::test_showcase_dispatcher::steered(&w.issue);
            w.held = steered.held;
            w.restarts += steered.restarts;
            !steered.gone
        });
        out
    }

    /// Usage and worker counts for the status bar.
    pub fn dispatcher_status(&self) -> Option<DispatcherStatus> {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let usage = json!({
            "five_hour": { "percent": 18, "resets_at": now + 2 * 3600 + 1260 },
            "seven_day": { "percent": 37, "resets_at": now + 3 * 86_400 + 7200 },
            "models": {},
            "updated_at": now - 140,
            "stale": false,
            "source": "status_line"
        });
        // Per agent, as the coding agents page reads it (#2206): Claude Code with the bar's
        // windows, Codex with its own, below any warning.
        let codex = json!({
            "five_hour": { "percent": 42, "resets_at": now + 3600 + 1200 },
            "seven_day": { "percent": 22, "resets_at": now + 5 * 86_400 },
            "models": {},
            "updated_at": now - 90,
            "stale": false,
            "source": "status_line"
        });
        serde_json::from_value(json!({
            "usage_agent": "claude_code",
            "providers": [
                { "agent": "claude_code", "ready": true, "usage": usage, "blocked": false,
                  "locked_until": null, "share": 100 },
                { "agent": "codex", "ready": true, "usage": codex, "blocked": false,
                  "locked_until": null, "share": 0 }
            ],
            "usage": usage,
            "threshold_percent": 90,
            "throttled": false,
            "locked_until": null,
            "workers": if idle() { 0 } else { BOARD_WORKERS + extra_sessions() },
            "max_workers": (BOARD_WORKERS + extra_sessions()).max(4),
            "queued": 6
        }))
        .map_err(|err| tracing::warn!(event = "showcase_status_failed", error = %err))
        .ok()
        .map(|mut status: DispatcherStatus| {
            if let Some(reason) = host_wait_reason() {
                status.host_waits = 1;
                status.host_wait_reasons.insert(reason.to_owned(), 1);
                status
                    .host_wait_machines
                    .entry(reason.to_owned())
                    .or_default()
                    .insert(HOST_WAIT_MACHINE.to_owned(), 1);
            }
            status
        })
    }

    /// The scripted answer to any chat message: a look at the ledger, a summary and one proposed
    /// comment the user can apply (`chat-proposal-…-apply`).
    pub fn chat_turn(&self, account: &str) -> Vec<ChatEvent> {
        let chat = &self.texts.chat;
        let tool = |id: &str, name: &str, input: serde_json::Value, result: &str| {
            [
                ChatEvent::ToolUse {
                    id: id.into(),
                    name: format!("mcp__gitoodo__{name}"),
                    input,
                },
                ChatEvent::ToolResult {
                    id: id.into(),
                    text: result.into(),
                    is_error: false,
                },
            ]
        };
        let key = format!("{account}/{}#{CHAT_TARGET}", self.texts.repos[0].0);
        let mut events = Vec::new();
        events.extend(tool(
            "toolu_showcase_1",
            "ledger_list_items",
            json!({ "readiness": "in-progress" }),
            "3 items",
        ));
        events.extend(tool(
            "toolu_showcase_2",
            "ledger_list_questions",
            json!({}),
            "4 questions",
        ));
        events.push(ChatEvent::Text {
            text: chat.overview.into(),
        });
        events.push(ChatEvent::Text {
            text: chat.proposal_intro.into(),
        });
        events.extend(tool(
            "toolu_showcase_3",
            "forge_propose_change",
            json!({ "change": "comment", "key": key, "body": chat.proposal_comment }),
            "proposed",
        ));
        events.push(ChatEvent::Text {
            text: chat.closing.into(),
        });
        events.push(ChatEvent::TurnDone {
            session_id: Some(SESSION.into()),
            is_error: false,
            result: chat.closing.into(),
            usage: Usage::default(),
            cost_usd: None,
        });
        events
    }
}

const SESSION: &str = "showcase-session";

/// The orchestrator chat of the showcase: no agent runs; every message gets the scripted turn of
/// [`Showcase::chat_turn`], streamed with short pauses like a real answer.
pub struct FixtureChat {
    emit: Arc<dyn Fn(ChatEvent) + Send + Sync>,
    account: String,
}

impl FixtureChat {
    pub fn start(emit: Arc<dyn Fn(ChatEvent) + Send + Sync>, account: &str) -> Self {
        let started = Arc::clone(&emit);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            started(ChatEvent::Started {
                session_id: SESSION.into(),
                model: Some("claude-sonnet".into()),
                tools: Vec::new(),
            });
        });
        Self {
            emit,
            account: account.to_owned(),
        }
    }
}

#[async_trait::async_trait]
impl AgentChannel for FixtureChat {
    async fn send(&self, _text: &str) -> Result<(), String> {
        let show = current().ok_or_else(|| "showcase is off".to_owned())?;
        if crate::test_access::chat_send_fails() {
            return Err("the chat session did not take the message (test switch)".to_owned());
        }
        let events = show.chat_turn(&self.account);
        let emit = Arc::clone(&self.emit);
        let pause = crate::test_access::chat_pause();
        tauri::async_runtime::spawn(async move {
            for event in events {
                tokio::time::sleep(pause).await;
                emit(event);
            }
        });
        Ok(())
    }

    async fn stop(&self) {
        (self.emit)(ChatEvent::Ended { code: Some(0) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_de_and_en_switch_the_showcase_on() {
        assert_eq!(Lang::parse(Some("de")), Some(Lang::De));
        assert_eq!(Lang::parse(Some("en")), Some(Lang::En));
        assert_eq!(Lang::parse(Some("fr")), None);
        assert_eq!(Lang::parse(None), None);
    }

    #[test]
    fn the_first_repository_plans_two_releases_that_follow_the_dialogs() {
        let show = Showcase::new(Lang::En);
        let release = |show: &Showcase| show.read_model("acc").repos[0].release.clone();
        let now = release(&show);
        let titles: Vec<(&str, bool)> = now
            .releases
            .iter()
            .map(|r| (r.title.as_str(), r.next))
            .collect();
        assert_eq!(titles, [("1.4", true), (LATER_TITLE, false)]);
        let pulled = now.items.iter().find(|i| i.number == CACHE).unwrap();
        assert_eq!((pulled.reason, pulled.via), (Reason::Dependency, Some(224)));
        assert_eq!(now.count(State::Merged), MERGED.len());
        assert_eq!(now.focus.release_id, Some(NEXT_RELEASE));
        let issue = |show: &Showcase, n: u64| {
            show.read_model("acc").repos[0]
                .issues
                .iter()
                .find(|i| i.number == n)
                .cloned()
                .unwrap()
        };
        assert_eq!(issue(&show, 229).milestone.as_deref(), Some(LATER_TITLE));
        assert_eq!(issue(&show, 226).milestone, None);
        // Removing the next release: the later one is next, its issues are in no release.
        show.plan(0).unwrap().delete(NEXT_RELEASE);
        show.set_focus(
            DE.repos[0].0,
            ReleaseFocus::All, // another repository's name: ignored
        );
        let after = release(&show);
        assert_eq!(after.releases.len(), 1);
        assert!(after.releases[0].next);
        assert_eq!(issue(&show, 224).milestone, None);
        assert_eq!(after.focus.choice, ReleaseFocus::Next);
        show.set_focus(EN.repos[0].0, ReleaseFocus::All);
        assert!(!release(&show).focus.active);
    }

    #[test]
    fn two_repositories_plan_a_current_and_a_later_release_and_a_third_plans_none() {
        for lang in [Lang::De, Lang::En] {
            let show = Showcase::new(lang);
            let model = show.read_model("acc");
            assert_eq!(model.repos.len(), 3, "{lang:?}");
            for (repo, next, later) in [
                (0, NEXT_RELEASE, LATER_RELEASE),
                (1, SECOND_NEXT, SECOND_LATER),
            ] {
                let release = &model.repos[repo].release;
                let planned: Vec<(u64, bool, bool)> = release
                    .releases
                    .iter()
                    .map(|r| (r.id, r.next, r.due.is_some()))
                    .collect();
                assert_eq!(
                    planned,
                    [(next, true, true), (later, false, true)],
                    "{lang:?} repo {repo}"
                );
                for state in [State::Open, State::InProgress, State::Merged] {
                    assert!(release.count(state) > 0, "{lang:?} repo {repo} {state:?}");
                }
                assert!(
                    !release.releases[1].items.is_empty(),
                    "{lang:?} repo {repo}"
                );
                assert_eq!(release.focus.release_id, Some(next), "{lang:?} repo {repo}");
                assert!(
                    model.repos[repo].findings.is_empty(),
                    "{lang:?} repo {repo}"
                );
            }
            let none = &model.repos[2].release;
            assert!(none.enabled && none.releases.is_empty(), "{lang:?}");
            assert!(model.repos[2].issues.iter().all(|i| i.release.is_none()));
            // Ids differ between the repositories, so no release of one stands for another's.
            let ids: BTreeSet<u64> = model
                .repos
                .iter()
                .flat_map(|r| r.release.releases.iter().map(|p| p.id))
                .collect();
            assert_eq!(ids.len(), 4, "{lang:?}");
        }
    }

    #[test]
    fn the_parent_issue_pulls_its_sub_issues_into_the_next_release() {
        let show = Showcase::new(Lang::De);
        let release = show.read_model("acc").repos[0].release.clone();
        for sub in [CACHE, 226] {
            let item = release.items.iter().find(|i| i.number == sub).unwrap();
            assert_eq!((item.reason, item.via), (Reason::Dependency, Some(224)));
        }
        let parent = release.items.iter().find(|i| i.number == 224).unwrap();
        assert_eq!(parent.reason, Reason::Milestone);
        assert_eq!(parent.blockers, [CACHE, 226, 229]);
        assert_eq!(
            parent.late_blockers,
            BTreeMap::from([(CACHE, None), (226, None), (229, Some(LATER_TITLE.into()))])
        );
    }

    #[test]
    fn each_planning_repository_holds_an_earlier_tag_and_the_third_none() {
        let show = Showcase::new(Lang::En);
        let tags = |repo| {
            show.plan(repo)
                .unwrap()
                .tags
                .iter()
                .map(|t| t.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(tags(0), ["1.3"]);
        assert_eq!(tags(1), ["1.9"]);
        assert!(tags(2).is_empty());
        assert!(show.plan(3).is_none());
        // The second repository's focus is its own.
        show.set_focus(EN.repos[1].0, ReleaseFocus::All);
        let model = show.read_model("acc");
        assert!(model.repos[0].release.focus.active);
        assert!(!model.repos[1].release.focus.active);
    }

    #[test]
    fn two_releases_tied_for_next_show_the_finding_until_one_is_kept() {
        let show = Showcase::new(Lang::En);
        let findings = |show: &Showcase| show.read_model("acc").repos[0].findings.clone();
        assert!(findings(&show).is_empty());
        let due = show.plan(0).unwrap().milestones[0].due.clone();
        let twin = show.plan(0).unwrap().create("1.4", "", due).id;
        let shown = findings(&show);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].subjects.len(), 2);
        show.plan(0)
            .unwrap()
            .milestones
            .iter_mut()
            .find(|m| m.id == twin)
            .unwrap()
            .open = false;
        assert!(findings(&show).is_empty());
    }

    #[test]
    fn every_question_block_parses_with_a_recommendation() {
        for lang in [Lang::De, Lang::En] {
            let show = Showcase::new(lang);
            let issues = show.issues();
            let blocks: Vec<_> = issues
                .iter()
                .flatten()
                .filter(|i| i.body.contains("gitoodo:questions"))
                .collect();
            assert_eq!(blocks.len(), 3, "{lang:?}");
            for issue in blocks {
                let parsed = gitoodo_core::question::parse_questions(&issue.body);
                assert!(!parsed.is_empty(), "{lang:?} #{}", issue.number);
            }
        }
    }

    #[test]
    fn workers_hold_the_leases_of_the_read_model() {
        let show = Showcase::new(Lang::De);
        let model = show.read_model("acc");
        let leased: Vec<String> = model
            .repos
            .iter()
            .flat_map(|r| {
                r.issues
                    .iter()
                    .filter(|i| i.lease.is_some())
                    .map(move |i| format!("acc/{}#{}", r.full_name, i.number))
            })
            .collect();
        let mut workers: Vec<String> = show.workers("acc").into_iter().map(|w| w.issue).collect();
        workers.sort();
        let mut leased = leased;
        leased.sort();
        assert_eq!(workers, leased);
        assert!(show.dispatcher_status().is_some());
    }

    #[test]
    fn the_chat_turn_carries_a_proposal_the_book_accepts() {
        use gitoodo_core::orchestrator_chat::ProposalBook;
        for lang in [Lang::De, Lang::En] {
            let mut book = ProposalBook::default();
            let events = Showcase::new(lang).chat_turn("acc");
            for event in &events {
                book.observe(event);
            }
            assert!(book.get("toolu_showcase_3").is_some(), "{lang:?}");
            assert!(matches!(events.last(), Some(ChatEvent::TurnDone { .. })));
        }
    }

    #[test]
    fn the_display_name_comes_from_the_login() {
        assert_eq!(Showcase::new(Lang::De).display_name(), "Jule Brandt");
        assert_eq!(Showcase::new(Lang::En).display_name(), "Maya Quinn");
    }
}
