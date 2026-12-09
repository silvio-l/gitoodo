// Wire shapes of the Tauri commands and events (mirrors src-tauri and crates/core serde output).
// Tokens never cross this boundary.

import type { CarryHostStatus, FilesHostStatus, UnreachCause } from "./hostsApi";
import type { QuestionBlock } from "../question/types";
import type { SyncCause } from "./errors";
import type { FolderCheck, SetupPlan } from "./api";
import type { AgentBilling } from "./apiBudget";

/** One open question issue, as `QuestionEntry` in crates/core/src/sync/questions.rs. */
export interface QuestionEntry {
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  /** Who opened the issue or pull request (#705); absent in older snapshots. */
  readonly author?: string;
  readonly url: string;
  readonly last_commenter: string;
  /** RFC 3339 time of the last comment; the start of the wait. */
  readonly waiting_since: string;
  readonly blocks: readonly QuestionBlock[];
  readonly kind: IssueKind;
  /** Issue body as Markdown (untrusted; render sanitized). */
  readonly body: string;
  /** Latest comments (at most three), oldest first. */
  readonly comments: readonly Comment[];
  /** Task list of the body (`- [ ] …`); absent from older cores. */
  readonly checklist?: readonly ChecklistItem[];
}

/** One task-list item of an issue body, as `ChecklistItem` in crates/core/src/human_task.rs. */
export interface ChecklistItem {
  readonly index: number;
  readonly text: string;
  readonly checked: boolean;
}

/**
 * What waits, as `Counts` in crates/core/src/sync/counts.rs: the one source for the tray and the
 * tab badges. `questions` leaves out the tasks for the human (items without a question block) and
 * the approvals of foreign contributions, which count apart (#705); `total` is all three. List
 * filters never change it.
 */
export interface Counts {
  readonly questions: number;
  /** Open tasks for the human ("Aufgaben"); absent from older cores. */
  readonly tasks?: number;
  /** Open approvals of foreign contributions ("Freigaben"); absent from older cores. */
  readonly approvals?: number;
  readonly total: number;
  /** Counted items not seen in the app yet (red tray check). */
  readonly unseen: number;
  /**
   * Items of `total` found only by views whose tray counter is off (#1376): the window counts
   * them, the tray leaves them out. Absent from older cores.
   */
  readonly quiet?: number;
  /** Items of `unseen` among `quiet`; absent from older cores. */
  readonly quiet_unseen?: number;
}

/** Unseen item keys per account (`q:<repo>#<number>`); accounts without any are left out. */
export type Unseen = Readonly<Record<string, readonly string[]>>;

/** Open issues of one status label in one repo (`LabelCount` in crates/core/src/model.rs). */
export interface LabelCount {
  readonly label: string;
  readonly open: number;
  /** Web list of the open issues with this label. */
  readonly url: string;
}

/** Summary of a pull request's status checks (`ChecksState` in crates/core/src/model.rs). */
export type ChecksState = "none" | "pending" | "success" | "failure";

/** Whether a pull request can be merged (`Mergeable` in crates/core/src/model.rs). */
export type Mergeable = "yes" | "conflict" | "blocked" | "unknown";

/** An open pull request and its gate (`PullStatus` in crates/core/src/model.rs). */
export interface PullStatus {
  readonly number: number;
  readonly title: string;
  readonly html_url: string;
  /** Same-repo issues the description closes ("Closes #12"), ascending. */
  readonly linked_issues: readonly number[];
  readonly checks: ChecksState;
  /** What failed, in the forge's order; absent in older events, empty unless `checks` fails. */
  readonly failed_checks?: readonly FailedCheck[];
  readonly mergeable: Mergeable;
  /** Login that opened it; absent in older events. */
  readonly author?: string;
  /** RFC 3339 time of the last update; absent or `null` when the forge did not say. */
  readonly updated_at?: string | null;
  /** Opened by a separate orchestrator account (#709): it repairs it itself, so it never waits for the user. */
  readonly by_orchestrator?: boolean;
  /** The account that opened it was deleted (the forge's placeholder); absent otherwise. */
  readonly author_gone?: boolean;
  /** A person's pull outside Gitoodo's care: no care label, no worker's pull; absent otherwise. */
  readonly outside_care?: boolean;
  /** What the dispatcher did with it as an orphaned pull request (#2604); absent otherwise. */
  readonly orphan?: OrphanMark;
  /** Start of the description (first 4000 characters) for search; absent in older events. */
  readonly body?: string;
  /** Label names as the forge returned them; absent in older events. */
  readonly labels?: readonly string[];
}

/** One failed check of a pull request (`FailedCheck` in crates/core/src/model.rs). */
export interface FailedCheck {
  /** Status context or check name, e.g. `ci/test`. */
  readonly name: string;
  /** The forge's short text, e.g. "Failing after 2m". */
  readonly description: string | null;
  /** The CI run page (http/https). */
  readonly url: string | null;
}

/** One dashboard row (`RepoCounts` in crates/core/src/sync/dashboard.rs). */
export interface RepoCounts {
  readonly full_name: string;
  /** In the order of the configured dashboard labels. */
  readonly counts: readonly LabelCount[];
  /** Open pull requests, ascending by number. */
  readonly pulls: readonly PullStatus[];
  /** Open issues with their single status, ascending by number (#191); absent in older events. */
  readonly issues?: readonly IssueRow[];
}

/** The one status of an open issue, as `Status` in crates/core/src/status.rs. */
export type IssueState = "open" | "in_progress" | "in_review" | "blocked" | "needs_user";

/** One open issue of the dashboard, as `IssueRow` in crates/core/src/sync/dashboard.rs. */
export interface IssueRow {
  readonly number: number;
  readonly title: string;
  readonly html_url: string;
  readonly status: {
    readonly status: IssueState;
    readonly source: "mapping" | "standard_label" | "derived";
  };
  /** Nothing moved on the issue for longer than the repo's stale threshold. */
  readonly stale: boolean;
  /** RFC 3339 time of the newest movement. */
  readonly last_movement: string;
  /** Assigned logins (#195); missing in events from older versions. */
  readonly assignees?: readonly string[];
  /** Label names as the forge returned them; absent in older events. */
  readonly labels?: readonly string[];
  /** Start of the description (first 4000 characters) for search; absent in older events. */
  readonly body?: string;
}

export type IssueKind = "issue" | "pull";

/** A forge comment, as `Comment` in crates/core/src/model.rs. */
export interface Comment {
  readonly id: number;
  readonly author: string;
  /** Markdown (untrusted; render sanitized). */
  readonly body: string;
  /** RFC 3339. */
  readonly created_at: string;
  readonly html_url: string;
}

/** An issue or pull as the forge reads it (`Issue` in crates/core/src/model.rs). */
export interface ForgeIssue {
  readonly repo: string;
  readonly number: number;
  readonly kind: IssueKind;
  readonly title: string;
  /** Markdown (untrusted; render sanitized). */
  readonly body: string;
  readonly labels: readonly string[];
  readonly assignees: readonly string[];
  readonly author: string;
  readonly last_commenter: string | null;
  readonly comments: number;
  readonly open: boolean;
  /** RFC 3339. */
  readonly updated_at: string;
  readonly html_url: string;
}

/** An issue or pull with every comment, oldest first (`IssueThread` in crates/core/src/answer.rs). */
export interface IssueThread {
  readonly issue: ForgeIssue;
  readonly comments: readonly Comment[];
}

/** A closed issue or pull of an [`IssuePage`] (`ClosedIssue` in crates/core/src/model.rs). */
export interface ClosedIssue extends ForgeIssue {
  /** RFC 3339: when it was closed or merged; `null` where the forge does not say. */
  readonly closed_at: string | null;
  /** A pull that was merged, not closed unmerged; always `false` for issues. */
  readonly merged: boolean;
  /** Why an issue was closed, where the forge records it (GitHub); absent elsewhere. */
  readonly reason?: CloseReason;
}

/** `CloseReason` in crates/core/src/model.rs: done, or closed without doing it. */
type CloseReason = "completed" | "not_planned";

/** `DonePull` in crates/core/src/done.rs: the merged pull request that closed a done issue. */
interface DonePull {
  readonly number: number;
  readonly html_url: string;
}

/** `DoneIssue` in crates/core/src/done.rs: one closed issue of the board's "Done" group (#1458). */
export interface DoneIssue {
  readonly number: number;
  readonly title: string;
  readonly html_url: string;
  readonly labels: readonly string[];
  /** RFC 3339; `null` where the forge does not say. */
  readonly closed_at: string | null;
  /** Absent where the forge records no reason (Forgejo, Gitea, GitLab). */
  readonly reason?: CloseReason;
  /** Absent when no page read so far names a merged pull request that closes it. */
  readonly pull?: DonePull;
}

/** `DoneList` in crates/core/src/done.rs: the done issues read so far, newest close first. */
export interface DoneList {
  readonly items: readonly DoneIssue[];
  /** Forge pages read. */
  readonly pages: number;
  /** The forge has a further page. */
  readonly more: boolean;
  /** The forge could not be reached; this is an older copy. */
  readonly stale: boolean;
}

/** One page of a repo's closed issues and pulls (`IssuePage` in crates/core/src/model.rs). */
export interface IssuePage {
  readonly items: readonly ClosedIssue[];
  /** The forge has a further page. */
  readonly more: boolean;
  /** Closed issues and pulls of the repo in all, where the forge says so. */
  readonly total: number | null;
}

/** One answer of a question card, as `Answer` in crates/core/src/answer.rs. */
export type CoreAnswer =
  | { readonly kind: "choice"; readonly number: number; readonly keys: readonly string[] }
  | { readonly kind: "yesno"; readonly number: number; readonly yes: boolean }
  | { readonly kind: "text"; readonly number: number; readonly text: string }
  | { readonly kind: "explain"; readonly number: number; readonly note?: string }
  | { readonly kind: "other"; readonly number: number; readonly text: string };

/** Payload of the `snapshot` event and items of `get_snapshots`. */
export interface SnapshotEvent {
  readonly account: string;
  readonly questions: readonly QuestionEntry[];
  /** Last dashboard rows; may be older than `questions` while the account fails. */
  readonly dashboard: readonly RepoCounts[];
  /** English text of the last failed poll, for logs; never shown, never contains a token. */
  readonly error: string | null;
  /** What the UI shows of that failure (#1088); absent from older apps. */
  readonly cause?: SyncCause | null;
  /** Enabled repos of the account from the last repo listing; `null` until the first one. */
  readonly repos: readonly string[] | null;
  /**
   * How many repos of that listing are hidden (Settings → Repos, "Hidden"); absent until the
   * first listing and from older apps.
   */
  readonly hidden?: number | null;
  /**
   * The rows were not read yet in this run (the first poll leaves them out, the next follows at
   * once): an empty `dashboard` then means "not known yet", never "none". Absent from older apps.
   */
  readonly rows_pending?: boolean;
  /** False until the account's first poll finished. */
  readonly synced: boolean;
  /**
   * Repos with the autopilot on (#897): only what waits there counts and shows first in "Fragen
   * an mich"; `null` (or absent) when every repo counts.
   */
  readonly autopilot?: readonly string[] | null;
  /**
   * Questions hidden by a snooze, with their wake-up time, earliest first (#1065); absent when
   * none is snoozed and from older apps.
   */
  readonly snoozed?: readonly SnoozedQuestion[];
}

/** A snoozed question (`SnoozedQuestion` in crates/core/src/sync/counts.rs). */
export interface SnoozedQuestion extends QuestionEntry {
  /** Wake-up time, unix seconds. */
  readonly until: number;
}

/** Payload of the core's `repo-progress` event (`RepoProgress` in src-tauri/src/sync.rs, #940). */
export interface RepoProgressEvent {
  readonly account: string;
  /** The account's enabled repos, once listed; `null` on a repo step. */
  readonly listed: readonly string[] | null;
  /** The repo a pass starts reading; `null` (or absent) on other steps. */
  readonly reading?: string | null;
  /** With `reading`: the questions pass or the issues and pull requests (dashboard). */
  readonly pass?: "questions" | "issues" | null;
  /** The repo that is through; `null` on the listing. */
  readonly repo: string | null;
  /** Its dashboard row, when this poll reads the dashboard and the repo has one. */
  readonly row: RepoCounts | null;
  /** With `repo`: it could not be read this round; the poll went on with the others. */
  readonly failed?: boolean;
}

/**
 * The repo list of an account changed: a poll, the sync button, the settings or a focused
 * window listed it. `repos` is every repo the forge lists for the account (switched off ones
 * too), sorted; `added` and `removed` compare it with the listing before (both empty for the
 * first listing since the start).
 */
export interface RepoListEvent {
  readonly account: string;
  readonly repos: readonly string[];
  readonly added: readonly string[];
  readonly removed: readonly string[];
}

/** A repository of an account got another name on the forge (#2524); full names. */
export interface RepoRenamedEvent {
  readonly account: string;
  readonly from: string;
  readonly to: string;
}

/** Sync state of one account (`account` is "" for the overall state). */
export interface SyncStatus {
  readonly account: string;
  /** A sync is running right now. */
  readonly running: boolean;
  /** True until the first sync attempt ended; differs from "synced, no questions". */
  readonly neverSynced: boolean;
  /** Unix milliseconds of the last successful sync. */
  readonly lastSuccessAt: number | null;
  /** Short English text of the last failed sync, for logs; cleared by the next success. */
  readonly lastError: string | null;
  /** What the UI shows of that failure (#1088); absent from older apps. */
  readonly lastCause?: SyncCause | null;
  /** Consecutive failed polls since the last success; absent from older apps (#1491). */
  readonly failures?: number;
  /** Unix milliseconds of the first failure in the current failing streak (#1491). */
  readonly failedSince?: number | null;
}

/** Result of `get_sync_state`. */
export interface SyncState {
  readonly accounts: readonly SyncStatus[];
  readonly overall: SyncStatus;
}

/** Payload of the `sync-started` and `sync-finished` events. */
export interface SyncStateEvent {
  readonly account: SyncStatus;
  readonly overall: SyncStatus;
}

/** Keychain read result for one account (`TokenState` in crates/core/src/secrets.rs). */
export type TokenState = "available" | "missing" | "accessNeeded" | "denied" | "failed";

export type ForgeKind = "gitea" | "github" | "gitlab";

export interface AccountConfig {
  readonly id: string;
  readonly kind: ForgeKind;
  readonly label: string;
  readonly base_url: string;
  readonly login: string;
}

/** Who the agents' questions of one account go to (`ask_to_list`, #1511). */
export interface AskTo {
  readonly account_id: string;
  /** The login the questions go to now. */
  readonly login: string;
  /** The account's own login, the default. */
  readonly own: string;
  /** The user chose the login; otherwise it is the default. */
  readonly chosen: boolean;
  /** The default is no person (a system or worker account): ask instead of assuming. */
  readonly unsure: boolean;
}

/** Serialized `CmdError` (src-tauri/src/error.rs). */
export interface CmdError {
  readonly kind: string;
  readonly message: string;
  readonly missing_scope?: string;
  /** Set on `rate_limited` when the forge named a wait (`Retry-After`), in seconds. */
  readonly retry_after_secs?: number;
  /**
   * Set on `import_rejected`: not_json, foreign_file, newer_version, invalid_content, …; on
   * `keychain`: `access_needed` or `denied` when the keychain waits for or refused approval.
   */
  readonly reason?: string;
  /** Set on `attachment` (#1459): the file at fault and the issue a retry continues. */
  readonly file?: string;
  readonly issue?: number;
  /** Set on `already_answered` from a paired phone (#1873): the name it paired under. */
  readonly device?: string;
}

/**
 * `AnsweredBy` in crates/core/src/answer_lock.rs (#1873): where an answer came from, this
 * computer's app, a paired phone or the forge itself (answered elsewhere).
 */
export type AnsweredBy =
  | { readonly via: "computer" }
  | { readonly via: "phone"; readonly name: string }
  | { readonly via: "forge" };

/**
 * `AnswerEvent` in src-tauri/src/sync.rs (#1873): an answer from any client is being sent, was
 * posted or failed; `at` is the core's mark after the change (RFC 3339), `null` when the question
 * is open again.
 */
export interface AnswerEvent {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly state: "sending" | "answered" | "failed";
  readonly at: string | null;
  readonly by: AnsweredBy;
  /** What the client did (#1876): answered, closed the issue, finished or handed back a task. */
  readonly action?: "answer" | "close" | "done" | "hand_back";
}

/**
 * A paired phone switched a repository's autopilot (#1895, `repo-steered` in
 * src-tauri/src/mobile.rs): the window reads the states again and says where it happened.
 */
export interface RepoSteeredEvent {
  readonly account: string;
  readonly repo: string;
  readonly action: "pause" | "activate";
  readonly by: AnsweredBy;
}

/** `ImportPreview` (crates/core/src/store/transfer.rs): what loading a settings file would change. */
export interface ImportPreview {
  readonly source_version: number;
  readonly migrated: boolean;
  readonly changed_settings: readonly string[];
  readonly accounts_added: readonly AccountConfig[];
  readonly accounts_removed: readonly AccountConfig[];
  readonly accounts_without_token: readonly string[];
}

/** Result of `import_settings` and `restore_settings_backup` (src-tauri/src/transfer.rs). */
export interface ImportResult {
  readonly source_version: number;
  readonly migrated: boolean;
  readonly accounts_without_token: readonly string[];
  readonly warnings: readonly CmdError[];
}

/** `Theme` in crates/core/src/store/settings.rs; `system` follows the OS appearance. */
export type ThemeChoice = "light" | "dark" | "system";

/** The six languages of the app (`Locale` in crates/core/src/forge_language.rs). */
export type ForgeLocale = "en" | "de" | "es" | "ar" | "hi" | "zh-Hans";

/**
 * `ForgeLanguage` in crates/core/src/forge_language.rs (#980): the app language, the language of
 * the issue (the app language when it is unclear), or a fixed one.
 */
export type ForgeLanguage = "app" | "issue" | ForgeLocale;

/**
 * `FirstWeekday` in crates/core/src/store/settings.rs (#1679): a fixed first day of the week, or
 * "auto" for the system region's (Germany: Monday, US: Sunday).
 */
export type FirstWeekday = "auto" | "monday" | "saturday" | "sunday";

/** `Settings` in crates/core/src/store/settings.rs. `views` is passed through untouched. */
export interface Settings {
  readonly schema_version: number;
  readonly accounts: readonly AccountConfig[];
  /** Seconds between polls; the core clamps it to 30..900. */
  readonly poll_interval_secs: number;
  readonly notifications: readonly "question"[];
  readonly language: "de" | "en" | "zh-Hans" | "hi" | "es" | "ar" | "system";
  readonly theme: ThemeChoice;
  /** `ForgeLanguage` (#980): which language Gitoodo writes in on the forge; absent = app language. */
  readonly forge_language?: ForgeLanguage;
  /** `Accent` (#489): colour of selection and focus; absent in older files (= teal). */
  readonly accent?: "teal" | "blue" | "violet" | "green" | "orange" | "graphite";
  /** Stronger text and border contrast (#489); absent = off. */
  readonly high_contrast?: boolean;
  /** Reduce motion in the app (#1387), also while the system allows it; absent = off. */
  readonly reduce_motion?: boolean;
  /** Session terminals always expose their lines to assistive technology (#1385); absent = off. */
  readonly terminal_screen_reader?: boolean;
  /** Text size in percent, 100–200 (#1079): the zoom of the app windows; absent = 100. */
  readonly text_size?: number;
  /** `FirstWeekday` (#1679): first day of every week; absent in older files (= "auto"). */
  readonly first_weekday?: FirstWeekday;
  /** Plain-key shortcuts beyond the focused control (#1045); absent = on. */
  readonly single_key_shortcuts?: boolean;
  readonly autostart: boolean;
  /** Start at login shows only the tray icon; a start by hand always opens the window. Absent = off. */
  readonly autostart_hidden?: boolean;
  /** The window docks to the tray icon as a panel instead of a regular window. Absent = off. */
  readonly docked?: boolean;
  /** Accelerator such as `CommandOrControl+Shift+G`; `null` = off. */
  readonly global_shortcut: string | null;
  readonly views: readonly unknown[];
  /** Repos the user switched off; every poll skips them. */
  readonly disabled_repos: readonly RepoRef[];
  /** Log verbosity; absent or `null` = build default. `GITOODO_LOG` overrides it. */
  readonly log_level?: "error" | "warn" | "info" | "debug" | "trace" | null;
  /** Disk budget of the log folder in MiB (20–500); absent or `null` = 75 (#749). */
  readonly log_budget_mb?: number | null;
  /** Days a log file is kept (1–90); absent or `null` = 14 (#749). */
  readonly log_max_age_days?: number | null;
  /** Saved filter/sort per list view; opaque to the core, validated by `core/listFilter.ts`. */
  readonly list_prefs?: Readonly<Record<string, unknown>>;
  /** Chat notification options; the webhook URL itself never appears here (keychain only). */
  readonly chat: ChatConfig;
  /** Local deadline reminder; `ReminderConfig` in crates/core/src/reminder.rs. */
  readonly reminder: ReminderConfig;
  /** First-run onboarding; absent or `null` in files from before it existed. */
  readonly onboarding?: OnboardingState | null;
  /**
   * Introduction tour after the onboarding (`Tour` in crates/core/src/store/settings.rs): `pending`
   * = offer it once, `seen` = started, finished or skipped; absent or `null` = never offered unasked.
   */
  readonly tour?: TourState | null;
  /** Prompts for an external AI; absent in files from before it existed. */
  readonly ai?: AiConfig;
  /** Who keeps labels and the queue (#305); absent in files from before it existed (= direct). */
  readonly app_mode?: AppMode;
  /** Native rating request in store builds (#76); absent = on. */
  readonly rating_prompt?: boolean;
  /** Offer the local weekly review once a week (#707); absent = on. */
  readonly weekly_review?: boolean;
  /** The direct macOS build installs new releases itself (#1569); absent = on. */
  readonly auto_update?: boolean;
  /** The one-time explanation of `auto_update` was closed; absent = not yet. */
  readonly auto_update_explained?: boolean;
  /** "Fragen an mich" and every counter take every repo, not only the ones with the autopilot on (#897). */
  readonly asked_all_repos?: boolean;
  /** Usage-limit warnings (#759); absent in files from before it existed (= on). */
  readonly limit_warnings?: LimitWarnings;
  /** What "Quit" does with running background services (#737); absent = ask. */
  readonly quit_services?: "ask" | "keep_running" | "stop_all";
  /** Label-to-status mapping per account id (#191); absent in files from before it existed. */
  readonly status_mapping?: Readonly<Record<string, StatusMapping>>;
  /** Stale threshold of the overview (#192); absent in files from before it existed. */
  readonly stale?: StaleConfig;
  /** Who the agents' questions go to, per account id (#1511); absent: the account's own login. */
  readonly ask_to?: Readonly<Record<string, string>>;
  /** Billing and monthly budget per agent id (#1713); absent: read from the login, no budget. */
  readonly agent_billing?: Readonly<Partial<Record<AgentKind, AgentBilling>>>;
}

/** `StatusMapping` in crates/core/src/status.rs: label name to status, case-insensitive. */
export type StatusMapping = Readonly<Record<string, IssueState>>;

/** `StaleConfig` in crates/core/src/stale.rs: global days and overrides per account and repo. */
export interface StaleConfig {
  readonly days: number;
  readonly repos: Readonly<Record<string, Readonly<Record<string, number>>>>;
}

/** `AppMode` in crates/core/src/store/settings.rs. */
export type AppMode = "direct" | "orchestrator";

/** `RepoState` in crates/core/src/orchestration (spec 3). */
type OrchestratorRepoState = "off" | "observed" | "paused" | "active";

/** `Readiness` in crates/core/src/orchestration/read_model.rs. */
export type Readiness =
  | "ready"
  | "blocked"
  | "needs-clarification"
  | "needs-approval"
  | "needs-human"
  | "in-progress"
  | "in-review"
  | "stalled"
  | "held";

/** `LeaseHolder` in crates/core/src/orchestration/read_model.rs. */
export interface LeaseHolder {
  readonly worker: string;
  readonly host: string;
  /** RFC 3339. */
  readonly expires_at: string;
  /**
   * The lease still held its issue at the poll (`Lease::holds`): not expired and the issue still
   * in progress or in review. Absent from older cores; read as `false` then.
   */
  readonly active?: boolean;
  /**
   * The machine name of the dispatcher that wrote a `local` lease (#337); absent from older
   * leases and for satellite leases, whose `host` names the machine.
   */
  readonly origin?: string;
  /**
   * This machine's dispatcher took the lease (#337): it counts as work only while that
   * dispatcher runs its worker. Absent from older cores; read as `false` then.
   */
  readonly ours?: boolean;
}

/** `Reason` in crates/core/src/orchestration/intake.rs. */
export type IntakeReason =
  | "trusted_author"
  | "approved"
  | "untrusted_author"
  /** A worker's follow-up or part in a repo that has them wait for approval (#950, #1677). */
  | "follow_up"
  | "incomplete"
  /** Opened before the repo was switched on with backlog "new": waits for a release. */
  | "backlog";

/** `MergeGate` in crates/core/src/control.rs: whether the dispatcher may merge a pull request. */
export type MergeGate = "open" | "held" | "vetoed";

/** `ControlState` in crates/core/src/control.rs (#568); keys are `<account>/<owner/repo>#<n>`. */
export interface ControlState {
  /** The global emergency stop ("Alles anhalten"): `halted` in the orchestration config. */
  readonly paused: boolean;
  readonly held: readonly string[];
  readonly vetoed: readonly string[];
  /** Workers over all hosts (`dispatch.max_workers`); absent from older cores (then 2). */
  readonly max_workers?: number;
}

/** `Why` in crates/core/src/hygiene/plan.rs: why the cleanup keeps a worktree or branch (#771). */
type LeftoverReason =
  "in_use" | "merged" | "issue_closed" | "abandoned" | "missing" | "orphan" | "unsaved";

/** `Leftover` in crates/core/src/hygiene/status.rs: work Gitoodo does not delete on its own. */
/** `Blocked` in crates/core/src/hygiene/status.rs. */
export type LeftoverBlocked = "not_git" | "unreadable" | "repo_unknown" | "no_branch" | "failed";

export interface Leftover {
  /** Stable id for actions: the worktree path, or `<checkout>#<branch>`. */
  readonly id: string;
  /** `local` or the satellite's name. */
  readonly host: string;
  /** Issue key `<account>/<owner/repo>#<n>`, when known. */
  readonly issue?: string | null;
  readonly repo?: string | null;
  readonly number?: number | null;
  readonly branch?: string | null;
  readonly path?: string | null;
  readonly checkout: string;
  readonly reason: LeftoverReason;
  /** Commits neither pushed nor merged. */
  readonly commits: number;
  /** Uncommitted files. */
  readonly dirty: boolean;
  /** Unix seconds since it is reported. */
  readonly since: number;
  /** "Push as backup branch" is possible; Gitoodo does it by itself an hour after `since`. */
  readonly can_backup: boolean;
  /** Why it cannot be saved as a backup branch (or the last try failed); then it stays. */
  readonly blocked?: LeftoverBlocked | null;
  /** Size on disk of an orphan folder. */
  readonly bytes?: number | null;
  /** Files of an orphan folder saved nowhere (neither build output nor on the remote). */
  readonly unsaved_files?: number | null;
}

/** `DiskState` in crates/core/src/hygiene/status.rs: the disk guard's last reading. */
interface DiskState {
  readonly free_bytes: number;
  readonly total_bytes: number;
  /** Below this no worker starts. */
  readonly min_free_bytes: number;
  readonly low: boolean;
}

/**
 * `StepStatus` in crates/core/src/step_status.rs: a background step's line on the status page
 * (triage and the like), the same shape for every step.
 */
export interface StepStatus {
  /** Switched on for at least one repository whose autopilot is on. */
  readonly on: boolean;
  /** Key (`account/owner/repo#n`) of the issue last worked on. */
  readonly last_issue: string | null;
  /** Unix seconds of that work. */
  readonly last_at: number | null;
  /** Issues that still wait. */
  readonly waiting: number;
  /** A fault that holds: no model to run, or calls that fail again and again. */
  readonly fault: {
    readonly kind: "no_model" | "failing";
    /** Token-free cause code (`timeout`, `invalid`, …). */
    readonly detail: string;
    /** Unix seconds of the first failure in the row. */
    readonly since: number;
  } | null;
  /** Key of the issue the step works on right now (the resolver's long runs). */
  readonly current?: string | null;
  /** The machine `current` runs on, named for people. */
  readonly current_host?: string | null;
  /** Unix seconds `current` started. */
  readonly current_since?: number | null;
  /** What waits is held back by a full disk, not by the step. */
  readonly held?: boolean;
  /** The system slots of triage and the resolver, how many they use, for the details. */
  readonly system?: { readonly total: number; readonly used: number };
  /** Triage's day per repository (#1471); triage's line only, absent while it is off. */
  readonly triage?: TriageDetail;
}

/** `Detail` in crates/core/src/triage/mod.rs: triage's budget and older issues today. */
interface TriageDetail {
  /** Unix seconds when the next day's calls start (midnight UTC). */
  readonly resets_at: number;
  readonly repos: readonly TriageRepoDetail[];
}

/** `RepoDetail` in crates/core/src/triage/mod.rs. */
export interface TriageRepoDetail {
  /** `account/owner/repo`. */
  readonly repo: string;
  /** Calls today. */
  readonly used: number;
  /** The daily cap the user chose; absent without one. */
  readonly limit?: number;
  /** A chosen cap is used up today; what waits goes on at `resets_at`. */
  readonly exhausted: boolean;
  /** New or changed issues waiting. */
  readonly waiting: number;
  /** Unix seconds since the first of them is first in line; 0 while none waits. */
  readonly waiting_since: number;
  /** Why they wait (`usage`, `budget`, `runaway`, …); absent when they are next. */
  readonly held?: string;
  /** The pass over the issues open before triage started; absent where it is off. */
  readonly backlog?: {
    readonly done: number;
    readonly left: number;
    /** Why it took none although some are left (`budget`, `usage`, …); empty when it ran. */
    readonly held?: string;
    readonly at: number;
    /** Unix seconds since the run goes on without a pause, and `done` then: its pace. */
    readonly since?: number;
    readonly from?: number;
  };
}

/** A deleted file still held open by a process on a machine. */
export interface UnlinkedFile {
  readonly pid: number;
  readonly process: string;
  readonly bytes: number;
  readonly issue?: string;
  readonly run_id?: string;
}

/** `HygieneStatus` in crates/core/src/hygiene/status.rs: the last cleanup round (#771). */
export interface HygieneStatus {
  /** Unix seconds of the last round; 0 before the first. */
  readonly checked_at: number;
  readonly removed: number;
  readonly remote_deleted: number;
  readonly leftovers: readonly Leftover[];
  readonly disk: DiskState | null;
  /** Findings of the last pressure pass per host (`local` or the satellite name). */
  readonly unlinked_files?: Readonly<Record<string, readonly UnlinkedFile[]>>;
  readonly errors: readonly string[];
  /** Leftovers Gitoodo saved by itself as backup branches (#873), newest first. */
  readonly saved?: readonly SavedLeftover[];
}

/** `Saved` in crates/core/src/hygiene/status.rs. */
interface SavedLeftover {
  readonly issue?: string | null;
  readonly branch: string;
  /** Unix seconds. */
  readonly at: number;
}

/**
 * `LeftoverAction` in crates/core/src/hygiene/status.rs; `reconcile` cleans up now,
 * `build_output` removes the ignored build folders of idle worktrees (#971).
 */
export type HygieneAction = "discard" | "backup" | "reconcile" | "build_output" | "suggestion";

/** `Freed` in crates/core/src/hygiene/storage.rs: one clean-up (#971). */
export interface StorageFreed {
  /** Unix seconds. */
  readonly at: number;
  readonly items: number;
  readonly bytes: number;
}

/** `AgentStorage` in crates/core/src/hygiene/storage.rs. */
export interface AgentStorage {
  readonly agent: AgentKind;
  /** Runs (worktrees) whose data the agent still holds. */
  readonly runs: number;
  readonly bytes: number;
  readonly last: StorageFreed | null;
}

/** `StorageOverview` in crates/core/src/hygiene/storage.rs: Settings → Storage (#971). */
export interface StorageOverview {
  /** Unix seconds of the dispatcher's last measurement; 0 before the first. */
  readonly measured_at: number;
  readonly agents: readonly AgentStorage[];
  readonly build_output: StorageFreed | null;
  /** The removal of build output that runs or ran last; `null` before the first. */
  readonly build_run?: BuildRun | null;
  /** What fills the worktree folder's disk (#970); `null` before the first measurement. */
  readonly disk?: DiskUsage | null;
  /** The working copies holding build output, largest first; absent while none does. */
  readonly copies?: readonly CopyUsage[];
  /** The automatic disk cleanup; `null` before its first pass. */
  readonly auto?: AutoClean | null;
  /** The budget for Gitoodo's own build output (#1418); absent before the first measurement. */
  readonly budget?: BuildBudget | null;
  /** A removal of build output the user asked for still waits for the dispatcher. */
  readonly build_pending?: boolean;
}

/**
 * `CopyUse` in crates/core/src/hygiene/storage.rs: `free` (no worker, removable), `worker` (a
 * worker runs in it here), `held` (a lease, a satellite's worker or a session holds it).
 */
type CopyUse = "free" | "worker" | "held";

/** `CopyUsage` in crates/core/src/hygiene/storage.rs: one working copy's build output. */
export interface CopyUsage {
  /** `owner/name`. */
  readonly repo: string;
  readonly number: number;
  readonly build_bytes: number;
  readonly build_folders: number;
  /** The largest folders, relative to the working copy. */
  readonly folders: readonly string[];
  readonly use: CopyUse;
  /** Unix seconds its worker was last reminded (typed); 0: never. */
  readonly reminded_at: number;
  /** A reminder waits for the worker's next turn boundary. */
  readonly reminder_pending: boolean;
  /** Removed by Gitoodo while its agent sat idle, and when; 0: never. */
  readonly cleared_bytes: number;
  readonly cleared_at: number;
}

/** `Overview` in crates/core/src/autoclean/status.rs: the automatic disk cleanup. */
export interface AutoClean {
  /** Unix seconds the running pass started; `null`: none runs. */
  readonly running_since: number | null;
  /** Bytes freed since the first pass. */
  readonly total_freed: number;
  readonly last_run: AutoCleanRun | null;
  /** What "other programs" hold; `null` before the first survey. */
  readonly breakdown: AutoCleanBreakdown | null;
  readonly suggestions: readonly CleanupSuggestion[];
  /** Per part of "other programs": what the cleanup freed and what stayed (older services: absent). */
  readonly parts?: readonly AutoCleanPart[];
  /** Finished worktrees removed by themselves (opt-in). */
  readonly auto_worktrees?: { readonly count: number; readonly freed: number; readonly at: number };
  /**
   * What "Remove your repositories' build output" takes (#1418), largest first. It goes by itself
   * when space is short (unless switched off), or at once on request. Absent from older services.
   */
  readonly repo_build?: readonly RepoBuild[];
  /** Where the removal the user asked for stands; absent from older services. */
  readonly repo_job?: RepoJob;
  /** What went within the last 24 hours (`Day` in status.rs); absent from older services. */
  readonly day?: AutoCleanDay;
}

/** `Day` in crates/core/src/autoclean/status.rs: what went within the last 24 hours. */
interface AutoCleanDay {
  /** Freed by itself: the automatic cleanup and Gitoodo's own build output. */
  readonly auto: number;
  /** Unix seconds of the last removal by itself in the day; 0: none. */
  readonly auto_at: number;
  /** Freed after the person's confirmation or on their request. */
  readonly confirmed: number;
}

/**
 * `RepoJobView` in crates/core/src/autoclean/status.rs: the removal of the repositories' build
 * output the user asked for – waiting, running with what went so far, or done (shown an hour).
 */
export type RepoJob =
  | { readonly state: "idle" }
  | { readonly state: "queued"; readonly at: number }
  | { readonly state: "running"; readonly since: number; readonly freed: number }
  | { readonly state: "done"; readonly at: number; readonly freed: number };

/** `RepoBuild` in crates/core/src/autoclean/status.rs: one folder in the user's repositories. */
export interface RepoBuild {
  readonly path: string;
  /** The item's code (`B1` …). */
  readonly item: string;
  readonly bytes: number;
}

/** `BuildBudget` in crates/core/src/hygiene/storage.rs (#1418, #1809): room for the builds. */
export interface BuildBudget {
  /** A cap on Gitoodo's build output from the file (`dispatch.build_budget_gb`); 0: none. */
  readonly bytes: number;
  readonly used: number;
  /** What stays free for the user ("Für dich frei halten"); 0: off. Absent from older cores. */
  readonly keep_free?: number;
  /** Build output new workers may still make; absent while unknown or unlimited. */
  readonly room?: number | null;
  /** Why new workers wait (`build_budget`, `build_space`); absent while they may start. */
  readonly hold?: "build_budget" | "build_space" | null;
  /** The repositories whose next worker's build does not fit, smallest shortfall first. */
  readonly held?: readonly HeldRepo[];
}

/** `HeldRepo` in crates/core/src/hygiene/storage.rs (#1809). */
interface HeldRepo {
  readonly repo: string;
  /** The build its next worker is expected to make. */
  readonly need: number;
  /** What is missing for it. */
  readonly short: number;
}

/** `PartAccount` in crates/core/src/autoclean/status.rs. */
export interface AutoCleanPart {
  readonly key: AutoCleanBreakdown["parts"][number]["key"];
  /** Bytes freed there since the first pass (not shown: it mixes in older versions' work). */
  readonly freed: number;
  /** Freed there by itself within the last 24 hours; absent from older services. */
  readonly auto_day?: number;
  /** Freed there after the person's confirmation within the last 24 hours. */
  readonly confirmed_day?: number;
  /** Candidates that stayed at the last pass, per reason (`Kept`). */
  readonly kept: Partial<Record<"recent" | "in_use" | "protected" | "unknown", number>>;
}

/** `LastRun` in crates/core/src/autoclean/status.rs. */
interface AutoCleanRun {
  /** Unix seconds. */
  readonly at: number;
  readonly reason:
    | { readonly kind: "scheduled" }
    | { readonly kind: "disk_low" }
    | { readonly kind: "confirmed" }
    | { readonly kind: "repos_short" };
  readonly freed: number;
}

/** `Breakdown` in crates/core/src/autoclean/breakdown.rs. */
export interface AutoCleanBreakdown {
  /** Unix seconds. */
  readonly at: number;
  readonly parts: readonly {
    readonly key: "build" | "projects" | "temp" | "caches" | "xcode" | "agents" | "apps";
    readonly bytes: number;
    /** `false`: at least this much. */
    readonly complete: boolean;
  }[];
}

/** `Suggestion` in crates/core/src/autoclean/suggest.rs: a large folder only the user decides on. */
export interface CleanupSuggestion {
  readonly id: string;
  readonly kind:
    | "build_elsewhere"
    | "worktree"
    | "xcode_archives"
    | "device_support"
    | "android_sdk"
    | "package_store"
    | "models"
    | "agent_history"
    | "transcripts"
    | "handoffs"
    | "unknown_cache";
  readonly path: string;
  readonly bytes: number;
  readonly complete: boolean;
  readonly act:
    | { readonly kind: "remove"; readonly scope: string }
    | { readonly kind: "worktree" }
    | { readonly kind: "build_output" }
    | {
        readonly kind: "history";
        readonly source: string;
        readonly root: string;
        readonly project: string | null;
      }
    | { readonly kind: "reveal" };
  /** An extra worktree's facts (absent for other kinds and older services). */
  readonly tree?: WorktreeFacts;
  /** A group of agent history with its age bands. */
  readonly history?: HistoryFacts;
  readonly advice?: CleanupAdvice;
  /** Why ([`decide::tree_advice`]): `in_use`, `unknown`, `unpushed`, `dirty`, `not_merged`, `recent`, `not_registered`, `safe`. */
  readonly why?: string;
}

/** `Advice` in crates/core/src/autoclean/decide.rs. */
export type CleanupAdvice = "safe" | "build_only" | "likely" | "check" | "keep";

/** `TreeFacts` in crates/core/src/autoclean/decide.rs. */
export interface WorktreeFacts {
  readonly branch: string | null;
  readonly base: string | null;
  readonly state: "merged" | "pushed" | "local" | "unknown";
  readonly dirty: boolean;
  readonly unpushed: number;
  /** Unix seconds of the newest change (modification time). */
  readonly changed: number | null;
  readonly in_use: string | null;
  readonly registered: boolean;
  readonly build: readonly string[];
  readonly build_bytes: number;
  /** The pull request of the branch (#1543); missing: the forge was not asked. */
  readonly pull?: WorktreePull;
}

/** `Pull` in crates/core/src/autoclean/decide.rs: what the forge says about a branch's pull request. */
type WorktreePull =
  | { readonly state: "open"; readonly number: number; readonly url: string }
  | {
      readonly state: "merged";
      readonly number: number;
      readonly url: string;
      readonly base?: string;
    }
  | { readonly state: "none" }
  | { readonly state: "unknown" };

/** `HistoryFacts` in crates/core/src/autoclean/decide.rs. */
export interface HistoryFacts {
  readonly source: "claude" | "codex" | "handoffs";
  readonly project: string | null;
  /** Unix seconds of the newest modification inside. */
  readonly changed: number | null;
  /** What works in the project right now. */
  readonly active: string | null;
  readonly in_use: number;
  /** Non-empty age bands, oldest first; `days` is the lower bound. */
  readonly bands: readonly {
    readonly days: number;
    readonly count: number;
    readonly bytes: number;
    readonly advice: CleanupAdvice;
  }[];
}

/** `BuildRun` in crates/core/src/hygiene/storage.rs: one removal of build output. */
export interface BuildRun {
  /** Unix seconds. */
  readonly started_at: number;
  /** Unix seconds; 0 while it runs. */
  readonly finished_at: number;
  /** Started by Gitoodo because the disk ran low. */
  readonly auto: boolean;
  /** Removed so far. */
  readonly folders: number;
  readonly bytes: number;
  /** Worktrees whose build output could not be removed, and the first reason. */
  readonly failed: number;
  readonly error?: string | null;
}

/**
 * `DiskUsage` in crates/core/src/hygiene/storage.rs (#970): what fills the worktree folder's
 * volume. The parts are disjoint; the build output is not part of `worktree_bytes`.
 */
export interface DiskUsage {
  /** Unix seconds. */
  readonly at: number;
  readonly total_bytes: number;
  readonly free_bytes: number;
  readonly worktrees: number;
  readonly worktree_bytes: number;
  /** Kept leftovers among the worktrees (they hold unsaved work). */
  readonly kept: number;
  readonly kept_bytes: number;
  /** What "Remove build output" would remove now. */
  readonly build_folders: number;
  readonly build_bytes: number;
  /** Build output in working copies a worker or a lease holds; only its worker removes it. */
  readonly busy_build_bytes?: number;
  readonly agent_bytes: number;
  readonly own_bytes: number;
  readonly other_bytes: number;
}

/** `WriteRecord` in crates/core/src/forge_log.rs: one forge write of the orchestrator. */
export interface ForgeWrite {
  readonly v: number;
  /** RFC 3339. */
  readonly at: string;
  readonly repo: string;
  readonly item?: number | null;
  readonly action: string;
  readonly detail?: string | null;
  readonly reason: string;
  readonly ok: boolean;
}

/** `IssueModel` in crates/core/src/orchestration/read_model.rs. */
export interface IssueModel {
  readonly number: number;
  readonly title: string;
  readonly html_url: string;
  readonly labels: readonly string[];
  readonly readiness: Readiness;
  /** "owner/repo#n". */
  readonly dependencies: readonly string[];
  readonly cycle: boolean;
  readonly score: number;
  /** Title of the milestone the issue belongs to (#569); absent without one. */
  readonly milestone?: string;
  /** The manual boost label is on the issue (#352); absent from older read models. */
  readonly boosted?: boolean;
  /** Why the intake decided as it did (spec 5.3, 5.4); absent while nothing special applies. */
  readonly reason?: IntakeReason;
  /** The author's login while it waits for an approval because of them (#1677); absent otherwise. */
  readonly author?: string;
  readonly lease?: LeaseHolder | null;
  /** Ready, but no online host matches its `os:`/`host:` labels yet (#565); absent otherwise. */
  readonly host_wait?: HostWait;
  /** Its running worker waits for a machine's desktop for its desktop check (#986, #995); absent otherwise. */
  readonly desktop_wait?: DesktopWait;
  /** Ready, but it waits for a running branch that changes the same files (#1576); absent otherwise. */
  readonly overlap_wait?: OverlapWait;
  /** Ready, but held while its worker waits for a busy shared resource; absent otherwise. */
  readonly resource_wait?: ResourceWait;
  /** The machine its run was moved to for its desktop tests, while that run lasts; absent otherwise. */
  readonly desktop_moved?: string;
  /** The emergency brake ended a process of its run (`EmergencyStop`, core `emergency_stop`, #2997). */
  readonly emergency_stop?: EmergencyStop;
  /** The pull request of an IN_REVIEW issue (#583); absent otherwise. */
  readonly pull?: LinkedPull;
  /** Why the issue is in the next release (spec 10); absent when it is not. */
  readonly release?: ReleaseReason;
  /**
   * The issue belongs to the next release (scope, next release milestone or a dependency), so the
   * queue takes it before every other issue but a boosted one; absent when it does not.
   */
  readonly next_release?: boolean;
  /**
   * The version of the release the issue is in (its open release milestone, else the next
   * release's when it is in its scope); absent outside every release and while the next release
   * has no version yet.
   */
  readonly release_title?: string;
  /** The repository's release focus leaves it out: the autopilot starts no worker on it (#1442). */
  readonly outside_focus?: boolean;
  /** Why the autopilot gave up on a `stalled` issue (#919); absent without a record. */
  readonly stall?: Stall;
  /** The resolver's attempt on a `stalled` issue while it waits or runs; absent otherwise. */
  readonly resolver?: ResolverView;
  /**
   * A `stalled` issue that moves again by itself (a working copy a run held, the resolver's
   * outcome on its way; core `resolver::stuck`, #1493): nobody's to look at, counted nowhere.
   */
  readonly passing?: boolean;
  /** What the resolver did when it got the issue moving, while it is open and not stuck (#1493). */
  readonly resolved_by?: ResolverDone;
  /** Its place in triage's line (0 = next) while it waits for triage; absent otherwise. */
  readonly triage_waiting?: number;
  /** When it was opened (RFC 3339), for its age in the release plan (#1439); absent from older services. */
  readonly created_at?: string;
}

/** `ResolverView` in crates/core/src/resolver.rs: an attempt in progress. */
export interface ResolverView {
  readonly state: "queued" | "running";
  /** Queued by the backlog sweep: waits for a slot new work leaves free. */
  readonly backlog?: boolean;
  /** Unix seconds since it is in this state. */
  readonly since: number;
  /** The coding agent of the running attempt. */
  readonly agent?: AgentKind;
  /** Not queued yet: the stall's trigger or the next backlog sweep queues it (`resolver::takes`). */
  readonly pending?: boolean;
  /** Waits for usage: its last run stopped at its agent's limit; `until` is the reset (unix seconds) when known; `host_time`: read in the main computer's time, as the worker machine reported no zone (an older satellite). */
  readonly usage?: { readonly until?: number; readonly host_time?: boolean };
}

/** `ResolverDone` in crates/core/src/resolver.rs: what the resolver did on an issue it got moving. */
export interface ResolverDone {
  /** The blocker had passed (a worker simply goes on), rather than fixed by the resolver. */
  readonly requeued?: boolean;
  /** What was stuck. */
  readonly cause: StallCause;
  /** Unix seconds of its outcome. */
  readonly at: number;
  /** The resolver's own sentence on what it did. */
  readonly reason?: string;
}

/** `StallCause` in crates/core/src/stall.rs. */
export type StallCause =
  | "hung"
  | "no_result"
  | "checks_failing"
  | "merge_failed"
  | "lease_refused"
  | "trust_prompt"
  | "login_prompt"
  | "conflict"
  | "update_failed"
  | "base_moving"
  | "checks_missing"
  /** Recorded afterwards for an issue stuck before the records: the resolver works it out. */
  | "unknown";

/** `Stall` in crates/core/src/stall.rs. */
export interface Stall {
  readonly cause: StallCause;
  /** Runs the issue got before the autopilot gave up; absent when not counted. */
  readonly runs?: number;
  /** Unix seconds. */
  readonly at: number;
  /** The cause looks passing, so "Try again" is the recommended way out. */
  readonly transient: boolean;
  /** `checks_missing`: the required checks that never reported; absent otherwise and in older records. */
  readonly checks?: readonly string[];
  /** `no_result`: why the run had none, when it showed; absent otherwise and in older records. */
  readonly reason?: NoResultReason;
  /** `no_result`: the line behind `reason` (the refusal, the open question); one line, scrubbed. */
  readonly detail?: string;
}

/** `NoResultReason` in crates/core/src/stall.rs. */
export type NoResultReason =
  | "delivery_refused"
  | "start_failed"
  | "wait_killed"
  | "asked_in_text"
  | "no_change"
  | "undelivered"
  | "wait_limit";

/** `Mark` in crates/core/src/care_order/orphan.rs: adopted by Gitoodo, asked, or left by a person. */
export type OrphanMark = "adopted" | "asked" | "left";

/** `LinkedPull` in crates/core/src/orchestration/read_model.rs. */
export interface LinkedPull {
  readonly number: number;
  readonly html_url: string;
  /** Forge auto-merge is on: the forge merges by itself, a hold no longer stops it. */
  readonly auto_merge: boolean;
  /** Why the dispatcher's merge waits right now; absent while nothing holds it. */
  readonly wait?: PrWait;
}

/** `Reason` in crates/core/src/orchestration/dispatch/pr_queue.rs. */
export type PrWaitReason =
  "review_slot" | "review_running" | "update_turn" | "host" | "approval" | "checks" | "conflicts";

/** `PrWait` in crates/core/src/orchestration/dispatch/pr_queue.rs. */
export interface PrWait {
  readonly reason: PrWaitReason;
  /** `update_turn`: the issue whose pull request updates first. */
  readonly behind?: number;
  /** Unix seconds since this reason holds. */
  readonly since: number;
}

/** Why no host takes a ready issue (#750); `WaitReason` in crates/core/src/orchestration/dispatch/host.rs. */
export type HostWaitReasonKind =
  | "unknown_host"
  | "no_platform"
  | "os_mismatch"
  /** The matching machine is a test machine: it never runs an AI worker. */
  | "test_machine"
  /** The matching machine is set up but does not answer. */
  | "offline"
  /** The matching machine is asleep or waking. */
  | "sleeping"
  /** The matching machine answers but is paused after a failed start until its retry (#982, #1643). */
  | "machine_paused"
  /** The matching machine answers but its disk is nearly full (#970, #1643). */
  | "disk_low"
  /**
   * The build output a new worker of the issue's repository would make does not fit into the
   * matching machine's build budget (#1418, #1804); issues of repositories with a smaller build
   * may still start there.
   */
  | "build_budget"
  /** The matching worker machine runs an older Gitoodo build and is being updated (#1181). */
  | "update_pending"
  | "agent_missing"
  | "usage_gate"
  /** The agent says its login on the matching machine no longer works (#994). */
  | "login_expired"
  | "low_memory"
  | "at_capacity"
  /** The matching machine runs the most workers the user set for it (#967). */
  | "host_limit"
  | "global_limit"
  /** Every machine that would take it lacks a command its `tool:` labels name (`machine_tools`). */
  | "tool_missing"
  /** The repository is at its fair share of the worker slots (#959); not a host reason. */
  | "repo_share";

/** `HostWait` in crates/core/src/host_wait.rs. */
export interface HostWait {
  readonly os?: string;
  readonly host?: string;
  /** Unix seconds since which the issue waits. */
  readonly since: number;
  /** Why no host takes it (#750); absent in files written before. */
  readonly reason?: HostWaitReasonKind;
  /** With `host_limit`: the machine and the maximum the user set for it (#967). */
  readonly limit?: HostWaitLimit;
  /** With `login_expired`: the machine whose agent login no longer works. */
  readonly login?: HostWaitLogin;
  /**
   * With `unknown_host`, `login_expired` and `tool_missing`: the configured machines (names for
   * people) the issue could run on instead; for an expired login only those that can work now,
   * for a missing command those that would take it but for the command, closest first.
   */
  readonly machines?: readonly string[];
  /** With `tool_missing`: the commands the issue needs that no machine taking it has. */
  readonly tools?: readonly string[];
  /**
   * Of `tools`: those that are installed but did not work for a worker that was told where they
   * are; a problem of their setup, not a missing install.
   */
  readonly unusable?: readonly string[];
  /**
   * With `offline`, `machine_paused`, `disk_low` and `build_budget`: the matching machines
   * (names for people) whose own state is the reason (#1643, #1804).
   */
  readonly held_by?: readonly string[];
  /** With `offline` and one such machine: why it is not reached (#2538). */
  readonly cause?: UnreachCause;
  /**
   * With `repo_share`: the release due soon whose repository takes the slots beyond the equal
   * share (#1850).
   */
  readonly release?: HostWaitRelease;
  /**
   * With `repo_share` and no `release`: the repository (`owner/repo`) of a higher weight that
   * takes the slot (#2363); never one of low weight.
   */
  readonly favored?: string;
  /**
   * The wait held past its reason's time under the dispatcher's watch, or its labels came back
   * after Gitoodo removed them (#2532): a lasting blockade "Asked of me" lists; absent while not.
   */
  readonly escalated?: boolean;
}

/** `WaitRelease` in crates/core/src/host_wait.rs (#1850). */
interface HostWaitRelease {
  /** `owner/repo` of the release. */
  readonly repo: string;
  /** The release's version title. */
  readonly title: string;
  /** Its due date, `YYYY-MM-DD`. */
  readonly due: string;
}

/** `WaitLogin` in crates/core/src/orchestration/dispatch/host.rs. */
interface HostWaitLogin {
  readonly host: string;
  /** It is this machine, so the app can start the sign-in itself. */
  readonly local: boolean;
  readonly agent: AgentKind;
}

/** `Wait` in crates/core/src/orchestration/dispatch/overlap.rs (#1576). */
export interface OverlapWait {
  /** Unix seconds it began waiting; it starts anyway 30 minutes later. */
  readonly since: number;
  /** The running issue whose branch changes the same files. */
  readonly other: number;
  readonly files: readonly string[];
}

/** `EmergencyStop` in crates/core/src/emergency_stop.rs: a process of the run the watchdog ended. */
export interface EmergencyStop {
  readonly program: string;
  /** `deleted_open` or `growing`. */
  readonly reason: string;
  /** Bytes the stop gave back; 0 when unknown. */
  readonly freed: number;
  /** Unix seconds. */
  readonly at: number;
}

/** `ResourceWait` in crates/core/src/resource_wait.rs: what a held issue waits for. */
export interface ResourceWait {
  /** The busy shared resource its worker waits for, as the worker named it. */
  readonly resource: string;
  /** Unix seconds the hold ends; then a worker goes on from the branch. */
  readonly until: number;
}

/** `DesktopWait` in crates/core/src/desktop_wait.rs (#986). */
export interface DesktopWait {
  /** The machine whose desktop the worker waits for (#995); `local` in older waits. */
  readonly target: string;
  /**
   * `busy`: another session holds the desktop or waited longer; `person`: someone works there;
   * `permission`: macOS does not allow desktop control there yet (#1451).
   */
  readonly reason: "busy" | "person" | "permission";
  /** Place in the line, 1 = next. */
  readonly position?: number;
  /** Who holds the desktop now. */
  readonly holder?: string;
  /** Unix seconds since the wait began. */
  readonly since: number;
  readonly updated: number;
  /** The dispatcher looked and no other machine can take the desktop tests now. */
  readonly no_other?: boolean;
}

/** `WaitLimit` in crates/core/src/orchestration/dispatch/host.rs. */
interface HostWaitLimit {
  /** The machine's name (this machine by its own name). */
  readonly host: string;
  readonly max: number;
}

/** `RepoModel` in crates/core/src/orchestration/read_model.rs. */
export interface RepoModel {
  readonly account_id: string;
  readonly full_name: string;
  readonly state: OrchestratorRepoState;
  readonly issues: readonly IssueModel[];
  /** Repository states that break Gitoodo's assumptions, with repair options (#477). */
  readonly findings?: readonly Finding[];
  /** Release planning of the repo (spec 10); absent from older read models. */
  readonly release?: RepoRelease["release"];
  /** English cause of the repo's last failed poll; absent or `null` when it succeeded. */
  readonly poll_error?: string | null;
  /** What the failed poll means for the user; absent after a clean poll and from older services. */
  readonly poll_problem?: PollProblem | null;
  /**
   * RFC 3339: when the classifier read this repo in its current run (#1422); absent in the model
   * kept from an earlier run and from older services.
   */
  readonly polled_at?: string | null;
}

/** `PollProblem` in crates/core/src/orchestration/read_model.rs. */
export type PollProblem =
  /** The separate worker account cannot see or write to the repository. */
  | { readonly kind: "worker_access"; readonly account_id: string; readonly login: string }
  /** The own account cannot find or read it (renamed, moved, deleted, access taken away). */
  | { readonly kind: "repo_access" }
  | { readonly kind: "forge_server" }
  | { readonly kind: "network" }
  | { readonly kind: "other" };

/** `Kind` in crates/core/src/orchestration/findings.rs. */
export type FindingKind = "multiple_open_milestones" | "published_release";

/** `Subject` in findings.rs: a thing the finding is about (a milestone). */
export interface FindingSubject {
  readonly id: number;
  readonly title: string;
  readonly due?: string | null;
}

/** `RepairOption` in findings.rs; the id is `keep:<milestone id>`, `move:<milestone id>`, `move:none` or `leave`. */
export interface RepairOption {
  readonly id: string;
  readonly action: "keep_open" | "move_open" | "leave";
  /** The milestone the option keeps open or moves the issues to, as Rust sends it (none for `leave` and `move:none`). */
  readonly subject?: FindingSubject | null;
  readonly recommended: boolean;
}

/** `Finding` in findings.rs; the first option is the recommended one. */
export interface Finding {
  readonly kind: FindingKind;
  /** Identifies the state; a dismissal holds until it changes. */
  readonly fingerprint: string;
  readonly subjects: readonly FindingSubject[];
  readonly options: readonly RepairOption[];
  /** The open issues of a `published_release` finding. */
  readonly issues?: readonly number[];
}

/** `PassProgress` in crates/core/src/service_rpc.rs: how far the classifier's running poll is. */
export interface PassProgress {
  readonly running?: boolean;
  /** Accounts whose repositories are not listed yet: the total is open while any is left. */
  readonly unlisted?: number;
  /** Repositories the poll reads, of the accounts listed so far. */
  readonly planned?: number;
  /** Of those: read. */
  readonly read?: number;
  /** Every repository is read; the poll stores what it found. */
  readonly finishing?: boolean;
}

/** `ReadModel` in crates/core/src/orchestration/read_model.rs: the classifier's picture. */
export interface ReadModel {
  /** RFC 3339; `null` while the first poll runs. */
  readonly polled_at?: string | null;
  readonly repos: readonly RepoModel[];
}

/** `State` in crates/core/src/orchestration/release.rs. */
export type ReleaseItemState = "open" | "in-progress" | "merged" | "closed";

/** `Reason` in crates/core/src/orchestration/release.rs: why an issue is in the release. */
export type ReleaseReason = "milestone" | "label" | "priority" | "dependency";

/** `Item` in crates/core/src/orchestration/release.rs. */
export interface ReleaseItem {
  readonly number: number;
  readonly title: string;
  readonly html_url: string;
  readonly state: ReleaseItemState;
  readonly reason: ReleaseReason;
  /** Open issues of the same repo this one waits for; absent when none. */
  readonly blockers?: readonly number[];
  readonly late_blockers?: Readonly<Record<number, string | null>>;
  /**
   * The item of the same release it is a dependency of, so the view lists it below that one
   * (#1824); for a `reason` "dependency" item the member that needs it (#1530). Absent for the
   * items at the top and from older cores.
   */
  readonly via?: number;
  /**
   * A dependency in another repo (`owner/name`, #1824): listed under its member, never a member,
   * and its release waits for it while it is open.
   */
  readonly repo?: string;
  /**
   * The issue's labels (#1707): the release view shows, searches and filters by priority and type
   * and edits them in batches. Absent from older cores.
   */
  readonly labels?: readonly string[];
  /**
   * Its place in the dispatcher's order of the repo's open issues, 0 first (#1716): the release
   * view sorts by it. Absent for closed issues and from older cores.
   */
  readonly queue?: number;
}

/** `PlannedRelease` in crates/core/src/orchestration/release.rs: one open release milestone. */
export interface PlannedRelease {
  readonly id: number;
  /** A version, e.g. `v1.4.0`. */
  readonly title: string;
  /** `YYYY-MM-DD`, when set. */
  readonly due?: string;
  /** The next release; its items are the release scope. */
  readonly next?: boolean;
  readonly items: readonly ReleaseItem[];
  /** When it is likely done (#2671); absent while nothing of it is open and from older cores. */
  readonly forecast?: ReleaseForecast;
}

/**
 * `Forecast` in crates/core/src/orchestration/release_forecast.rs (#2671): when a release is
 * likely done, from the repository's closes of the last weeks. Dates are `YYYY-MM-DD`.
 */
export type ReleaseForecast =
  | { readonly kind: "too_little_history"; readonly days: number; readonly closed: number }
  | { readonly kind: "no_throughput"; readonly days: number }
  | {
      readonly kind: "growing";
      readonly added: number;
      readonly closed: number;
      readonly remaining: number;
    }
  | {
      readonly kind: "not_in_sight";
      readonly remaining: number;
      readonly closed: number;
      readonly days: number;
    }
  | {
      readonly kind: "range";
      readonly earliest: string;
      readonly likely: string;
      readonly latest: string;
      readonly remaining: number;
      readonly closed: number;
      readonly days: number;
    };

/** `ReleaseFocus` in crates/core/src/orchestration/config.rs (#1442): what the autopilot works on. */
export type ReleaseFocusChoice =
  | { readonly kind: "next" }
  | { readonly kind: "release"; readonly id: number; readonly title: string }
  | { readonly kind: "all" };

/** `Focus` in crates/core/src/orchestration/release.rs (#1442): the choice and what it means now. */
export interface ReleaseFocus {
  readonly choice: ReleaseFocusChoice;
  /** New workers start only on the focused issues; `false` for "all" and without any release. */
  readonly active: boolean;
  /** The release milestone worked on; absent for "all" and a next release without a version. */
  readonly release_id?: number;
  readonly title?: string;
  /** The chosen release is no open release any more; the next one is worked on instead. */
  readonly fallback?: boolean;
  /** The milestones could not be read: nothing new starts until they are. */
  readonly unknown?: boolean;
  /**
   * Nothing in focus can start while ready issues wait outside it: nothing outside starts either
   * (every focus holds fully, the next release too), so the autopilot starts nothing new in this
   * repository until the release has a ready issue.
   */
  readonly held?: boolean;
  /**
   * The person allows the autopilot to take ready issues in no release while the focus holds
   * (`RepoConfig::release_focus_overflow`); off by default.
   */
  readonly overflow_allowed?: boolean;
  /**
   * Held, allowed, and ready issues in no release wait: the autopilot takes those until the
   * release has a ready issue again; never one of another release. `held` stays set.
   */
  readonly overflow?: boolean;
  /** While held: the ready `priority:p0`/`p1` issues without a milestone that wait. */
  readonly urgent?: readonly number[];
  /** While held: an issue the person let start without a release is ready. */
  readonly admitted_ready?: boolean;
}

/** `ClosedRelease` in crates/core/src/orchestration/release.rs (#1419): a closed release. */
export interface ClosedRelease {
  readonly id: number;
  readonly title: string;
  /** `YYYY-MM-DD`, when set. */
  readonly due?: string;
}

/** `ReleaseModel` in crates/core/src/orchestration/release.rs. */
interface ReleaseModel {
  readonly enabled: boolean;
  /** The next release's items. */
  readonly items: readonly ReleaseItem[];
  /** The open releases, next first; absent while none is open (`release:next` alone). */
  readonly releases?: readonly PlannedRelease[];
  /** The autopilot's release focus (#1442); absent from cores before it. */
  readonly focus?: ReleaseFocus;
  /** The closed releases, highest version first (#1419); absent while there is none. */
  readonly closed?: readonly ClosedRelease[];
}

/**
 * `RepoRelease` in crates/core/src/orchestration/release.rs; only repos with planning on, with or
 * without autopilot (docs/orchestrator/release.md, "Which repositories").
 */
export interface RepoRelease {
  readonly account_id: string;
  readonly full_name: string;
  readonly release: ReleaseModel;
  /** How far the autopilot goes in the repo; absent from cores before it. */
  readonly state?: OrchestratorRepoState;
  /**
   * The repo's open issues, for a repo without autopilot that the board does not show; absent for
   * the board's repos, whose issues the board has.
   */
  readonly issues?: readonly IssueModel[];
}

/** `ReleaseReport` in crates/core/src/orchestration/release.rs (`release_status`). */
export interface ReleaseReport {
  /** RFC 3339; `null` while the first poll runs. */
  readonly polled_at?: string | null;
  readonly repos: readonly RepoRelease[];
}

/** `PollTimes` in crates/core/src/service_rpc.rs: the classifier's poll clock (RFC 3339 times). */
export interface PollTimes {
  /** Start of the poll that runs now; `null` between two polls. */
  readonly running_since?: string | null;
  /** End of the last finished poll; `null` before the first. */
  readonly polled_at?: string | null;
  /** How long the last finished poll took, in milliseconds. */
  readonly last_took_ms?: number | null;
  /** When the next poll starts by itself; `null` while one runs. */
  readonly next_at?: string | null;
  /** A poll was asked for and starts right after the running one. */
  readonly requested?: boolean;
}

/** `AiLanguage` in crates/core/src/store/settings.rs. */
export type AiLanguage = "app" | "issue" | "custom";

/** `AiConfig` in crates/core/src/store/settings.rs. */
export interface AiConfig {
  readonly language: AiLanguage;
  /** Free language name, used only with `custom`. */
  readonly custom_language: string;
  /** One-time consent to the agent chat on question cards (#338); missing = not given. */
  readonly agent_consent?: boolean;
  /** The AI appends a summary to its answer draft (#338); missing = on. */
  readonly append_summary?: boolean;
  /** Model per AI step (#341); missing = every step runs its recommended model. */
  readonly models?: StepModels;
  /** Global issue rules; absent inherits the legacy small-task setting. */
  readonly worker_model_rules?: WorkerModelTable;
  /** Agent per AI step (#428); missing = Claude Code everywhere. */
  readonly agents?: StepAgents;
  /**
   * Per chat role the agents that take over when its own cannot now (#2206; `RoleFallbacks` in
   * crates/core/src/agent/role.rs); missing = each role runs on its own agent only.
   */
  readonly fallbacks?: RoleFallbacks;
  /** Agent session per repo (#433); missing = built-in primer, local copy preselected. */
  readonly session?: SessionConfig;
  /** Triage of new issues (docs/orchestrator/triage.md); missing = the defaults. */
  readonly triage?: TriageSettings;
  /** The Codex models older builds stored by themselves now follow the recommendation. */
  readonly models_follow?: boolean;
}

/** Editable rows of `agent::issue_model::Rules`. Empty strings use the worker model. */
export interface WorkerModelRules {
  readonly size_s: string;
  readonly size_m: string;
  readonly size_l: string;
  readonly ui: string;
  readonly docs: string;
}

export type WorkerModelTable = Readonly<
  Record<"claude_code" | "codex" | "gemini" | "antigravity", WorkerModelRules>
>;

export interface TriageSettings {
  /** The triage model per agent; missing or unknown = the agent's smallest model. */
  readonly models?: Partial<Record<AgentKind, string>>;
  /** A task triaged small (`size:s`) runs on the worker model one tier below; missing = on. */
  readonly small_task_model?: boolean;
  /**
   * Triage calls per repository and day; missing or 0 = no cap (triage stops at the usage
   * threshold). A former default (25, 200) reads as no cap unless `daily_limit_set`.
   */
  readonly daily_limit?: number;
  /** The user chose `daily_limit` in the settings. */
  readonly daily_limit_set?: boolean;
  /**
   * The user's own triage rules for every repository (`triage::rules` in the core): free text, at
   * most `MAX_RULES_CHARS`, winning over the built-in rules; missing or empty = none.
   */
  readonly rules?: string;
}

/** Where an agent session runs (`Workspace` in crates/core/src/agent_session/mod.rs). */
export type SessionWorkspace = "local_copy" | "worktree";

/**
 * Where an own session runs: a place of the start dialog, or `issue`, the worktree of one stalled
 * issue that "Solve with an agent" opens (`Workspace::Issue`).
 */
export type SessionPlace = SessionWorkspace | "issue";

/** `SessionConfig` in crates/core/src/agent_session/mod.rs. */
interface SessionConfig {
  /** Primer template; empty = the built-in one. */
  readonly primer?: string;
  /** Last choice per `<account>/<owner>/<repo>`. */
  readonly workspaces?: Readonly<Record<string, SessionWorkspace>>;
  /** Last coding agent per `<account>/<owner>/<repo>`. */
  readonly agents?: Readonly<Record<string, AgentKind>>;
}

/**
 * `AgentKind` in crates/core/src/agent/mod.rs: the three agents with usage figures, OpenCode and
 * Pi (#1821), and `acp`, the ACP agent the user configures by its command line.
 */
export type AgentKind =
  "claude_code" | "codex" | "antigravity" | "gemini" | "opencode" | "pi" | "acp";

/** `StepAgents` in crates/core/src/agent/worker.rs. */
export interface StepAgents {
  readonly chat: AgentKind;
  readonly drafting: AgentKind;
  readonly orchestrator: AgentKind;
}

/** `RoleFallbacks` in crates/core/src/agent/role.rs: the fallback order after a role's agent. */
export interface RoleFallbacks {
  readonly chat?: readonly AgentKind[];
  readonly drafting?: readonly AgentKind[];
}

/** `ModelChoice` in crates/core/src/agent/catalog.rs: a model id and the CLI's display name. */
interface ModelChoice {
  readonly id: string;
  readonly label: string | null;
}

/**
 * `AgentModels` in crates/core/src/agent/catalog.rs: an agent's models for the settings, the
 * recommendation per step and where the list comes from: `cli` read from the installed CLI,
 * `stale` its last list (the CLI could not be asked now), `built_in` Gitoodo's own list,
 * `aliases` names the CLI itself resolves to the newest model of each family.
 */
export interface AgentModels {
  readonly kind: AgentKind;
  /** `own`: the models of the providers set up in the agent itself (OpenCode, Pi; #1821). */
  readonly source: "cli" | "stale" | "built_in" | "aliases" | "own";
  /** The CLI version that gave the list (`0.169.0`). */
  readonly cli_version: string | null;
  /** Unix seconds of the read. */
  readonly read_at: number | null;
  readonly models: readonly ModelChoice[];
  readonly recommended: {
    readonly chat: string;
    readonly drafting: string;
    readonly orchestrator: string;
    readonly triage: string;
  };
}

/**
 * `StepModels` in crates/core/src/agent/model.rs: a model of the step's agent (`stepModels`), or
 * empty for the step's current recommendation.
 */
export interface StepModels {
  readonly chat: string;
  readonly drafting: string;
  readonly orchestrator: string;
  /**
   * The workers' model per agent (#963): a worker may run on any agent, so each keeps its own
   * choice. Missing or empty = the step's choice when it is one of that agent's models, else
   * the agent's recommended model.
   */
  readonly workers?: Partial<Record<AgentKind, string>>;
}

/** `ModelFallback` in crates/core/src/agent/model.rs: the chosen model was not available. */
export interface ModelFallback {
  readonly requested: string;
  /** The model that runs instead: the step's recommended one. */
  readonly model: string;
}

/** `Onboarding` in crates/core/src/store/settings.rs; `step` indexes the onboarding steps. */
export interface OnboardingState {
  readonly done: boolean;
  readonly step: number;
  /** Mode picked on the mode step of this run (#1116); absent until then. */
  readonly mode?: AppMode | null;
  /** The orchestrator step of this run set every part and repo up (#1116). */
  readonly set_up?: boolean;
  /** Usage switch on the last step before "Finish" stored it (#1116). */
  readonly share?: boolean | null;
}

export type TourState = "pending" | "seen";

export type ReminderLead = "two_hours" | "day";

interface ReminderConfig {
  readonly enabled: boolean;
  readonly lead: ReminderLead;
}

export type ChatKind = "slack" | "teams" | "matrix";

/** `ChatConfig` in crates/core/src/chat/mod.rs. */
interface ChatConfig {
  readonly enabled: boolean;
  readonly kind: ChatKind;
  readonly include_text: boolean;
  /** One digest a day instead of single messages (#706); absent in older files (= off). */
  readonly digest?: boolean;
  /** Forge login to chat handle (#706); absent in older files (= none). */
  readonly handles?: Readonly<Record<string, string>>;
}

/** `WatchedRepo` in crates/core/src/store/views.rs. */
export interface RepoRef {
  readonly account_id: string;
  readonly full_name: string;
}

/** Result of `check_token`; never contains the token. */
export interface TokenCheck {
  readonly login: string;
  readonly display_name: string | null;
  readonly avatar_url: string | null;
  /** Scopes the app can use but the token lacks (empty when the forge cannot tell). */
  readonly missing_scopes: readonly string[];
  /** The same scopes classified, so the wizard tells which ones the chosen mode needs (#978). */
  readonly missing: readonly MissingScope[];
}

/** Required: the account cannot sync without it; optional: one feature is unavailable. */
type ScopeNeed = "required" | "optional";

/**
 * Feature a missing scope switches off: syncing, answering, working on the code (push, merge,
 * labels) or creating and deleting repositories (#978).
 */
export type ScopeFeature = "sync" | "answer" | "work" | "manage_repos";

interface MissingScope {
  readonly scope: string;
  readonly need: ScopeNeed;
  readonly feature: ScopeFeature;
}

/** Scopes the stored token of one account lacks (`get_permissions`, `permissions-changed`). */
export interface AccountPermissions {
  readonly account: string;
  readonly missing: readonly MissingScope[];
  readonly blocks_sync: boolean;
}

/** What the app does with a repo: `direct` acts for the user, `orchestrator` also merges and tunes settings. */
export type RightsMode = "direct" | "orchestrator";

export type RightName =
  "push" | "merge" | "repo_settings" | "labels" | "issues" | "statuses" | "manage_repos";

/** One right of `token_rights_required`: `key` is its short English explanation key. */
export interface RightNeed {
  readonly right: RightName;
  readonly key: string;
  /** Token scopes or permissions of the forge that grant it (any one suffices). */
  readonly scopes: readonly string[];
  /** GitHub fine-grained permissions that grant it (all needed); empty on other forges. */
  readonly permissions: readonly string[];
  /** Lowest repository role that holds it. */
  readonly role: "write" | "admin";
  /**
   * Only creating or deleting repositories needs it (#978): listed so the token covers
   * everything, never counted as missing for a repository's work.
   */
  readonly optional: boolean;
}

/** Result of `repo_rights_check`; never contains the token. */
export interface RightsCheck {
  readonly mode: RightsMode;
  readonly missing: readonly RightNeed[];
}

/** Result of `add_account`. */
export interface AddedAccount {
  readonly account: AccountConfig;
  readonly check: TokenCheck;
}

/**
 * Result of `replace_token`; never contains a token. Only `saved` stored the new token;
 * every other state left the old one in place.
 */
export type Replacement =
  | { readonly state: "saved"; readonly account: AccountConfig; readonly check: TokenCheck }
  /** The token belongs to `login`, the account to `expected`. */
  | { readonly state: "other_user"; readonly login: string; readonly expected: string }
  /** Without the missing scopes the account cannot sync at all. */
  | { readonly state: "refused"; readonly check: TokenCheck }
  /** The token works but lacks scopes for answering or working; "save anyway" stores it. */
  | { readonly state: "missing_scopes"; readonly check: TokenCheck };

/**
 * Build identity from `build_identity` (#177); `commit` is short, may end in `-dirty` or be
 * `unknown`. The fields after `variant` came with the About page; older builds lack them, so
 * they are optional and read through `src/core/buildIdentity.ts`.
 */
export interface BuildIdentity {
  readonly version: string;
  readonly commit: string;
  readonly variant: "direct" | "store";
  /** Full commit hash without the dirty mark, or `unknown`. */
  readonly commit_full?: string;
  readonly dirty?: boolean;
  /** Build time in UTC ISO-8601 (`SOURCE_DATE_EPOCH` when set); `null` when unknown. */
  readonly built_at?: string | null;
  /** Test build with the `test-access` feature. */
  readonly test_access?: boolean;
  readonly os?: "macos" | "windows" | "other";
  /** CPU architecture as Rust names it, e.g. `aarch64`, `x86_64`. */
  readonly arch?: string;
}

/** One entry of the native macOS Help menu (#212); `id` is the help entry it runs. */
interface NativeHelpItem {
  readonly id: string;
  readonly label: string;
}

/** What the native macOS Help menu shows: the "Hilfe & Feedback" groups, separators in between. */
export interface NativeHelpMenu {
  readonly title: string;
  readonly groups: readonly (readonly NativeHelpItem[])[];
}

/** `WorkerInfo` in crates/core/src/dispatcher_rpc.rs: one running worker of the dispatcher. */
export interface DispatcherWorker {
  readonly model_choice?: WorkerModelChoice;
  /** `account/owner/name#n`. */
  readonly issue: string;
  readonly worker: string;
  readonly host: string;
  readonly restarts: number;
  /** The worker's coding agent; absent from older dispatchers. */
  readonly agent?: AgentKind;
  /** Unix seconds of the worker's latest start; absent from older dispatchers (#723). */
  readonly started_at?: number;
  /** Paused softly (#884); absent while it runs and from older dispatchers. */
  readonly held?: boolean;
  /** Paused because the disk is almost full (#970); it goes on once space is back. */
  readonly disk_paused?: boolean;
  /** Stopped by its login's usage limit; it goes on by itself at the reset. */
  readonly limited?: boolean;
  /** Unix seconds of that reset, when known. */
  readonly limited_until?: number;
  /** Its turn ended without a result while a person talks to it; it waits for them. */
  readonly idle?: boolean;
  /** What the agent does right now, from its hooks or its terminal (#1427); absent before its first signal. */
  readonly live?: WorkerLive;
  /** The session's screen shows a failed connection to the local network (#2682); macOS only. */
  readonly network_lost?: boolean;
}

/** Selection metadata carried by local and SSH worker sessions. */
export interface WorkerModelChoice {
  readonly model: string | null;
  readonly rule:
    | { readonly kind: "default" }
    | { readonly kind: "label"; readonly label: string }
    | {
        readonly kind: "table";
        readonly properties: readonly ("size_s" | "size_m" | "size_l" | "ui" | "docs")[];
      };
  readonly fallback?: { readonly requested: string; readonly reason: string };
}

/** `Live` in crates/core/src/agent/live.rs; times in unix seconds on the worker's machine. */
export interface WorkerLive {
  readonly state: "working" | "needs_you" | "dialog" | "done";
  /** `terminal` while the state comes from the terminal's title or status sequence. */
  readonly source?: "terminal";
  readonly signal_at: number;
  readonly hook_at?: number;
  /** Since when a tool runs. */
  readonly tool_since?: number;
}

/** `Workers` in src-tauri/src/dispatcher.rs; `offline` when no dispatcher runs. */
export interface DispatcherWorkers {
  readonly state: "running" | "offline" | "unsupported";
  readonly workers: readonly DispatcherWorker[];
}

/** `Window` in crates/core/src/orchestration/dispatch/usage.rs; times in unix seconds. */
export interface UsageWindow {
  readonly percent: number;
  readonly resets_at: number | null;
}

/** `UsageStatus` in crates/core/src/orchestration/dispatch/usage.rs. */
interface UsageStatus {
  readonly five_hour: UsageWindow | null;
  readonly seven_day: UsageWindow | null;
  readonly models: Readonly<Record<string, UsageWindow>>;
  readonly updated_at: number | null;
  readonly stale: boolean;
  readonly source:
    | "status_line"
    | "oauth"
    | "stop_failure"
    | "codex_app_server"
    | "gemini_quota"
    | "antigravity_usage"
    | null;
  /** Why the agent has no fresh value (#759); absent while the last query succeeded. */
  readonly problem?: UsageProblem;
  /** The values were kept from the previous run; this run has no own report yet (#988). */
  readonly seeded?: boolean;
  /** Weekly windows with their peak, oldest first (#484); absent from older dispatchers. */
  readonly weeks?: readonly WeekUsage[];
  /** Daily worker runs recorded for this agent (oldest first, last 9 weeks). */
  readonly daily_runs?: readonly DayRuns[];
}

export interface DayRuns {
  readonly day: number;
  readonly runs: number;
}

/** `WeekUsage` in crates/core/src/orchestration/dispatch/usage.rs; times in unix seconds. */
export interface WeekUsage {
  readonly resets_at: number;
  readonly peak: number;
  /** When the last report of the window came (#1846); absent where coverage is unknown. */
  readonly last_seen?: number;
}

/** `Problem` in crates/core/src/orchestration/dispatch/usage.rs; times in unix seconds. */
type UsageProblem =
  | { readonly kind: "not_signed_in" }
  | { readonly kind: "rate_limited"; readonly until: number }
  | { readonly kind: "failed"; readonly retry_at: number | null }
  | { readonly kind: "not_installed" }
  | { readonly kind: "unsupported" };

/** `DispatcherStatus` in crates/core/src/dispatcher_rpc.rs. */
export interface ProviderUsage {
  readonly agent: AgentKind;
  readonly ready: boolean;
  readonly usage: UsageStatus;
  readonly blocked: boolean;
  readonly locked_until: number | null;
  /** Why this agent takes no new worker now (#988); absent while it does and from older dispatchers. */
  readonly wait?: UsageWait;
  /** Its share of new workers in percent, 0 where it takes none (#963); absent from older dispatchers. */
  readonly share?: number;
  /**
   * Gemini CLI is signed in with a Google account, which Google no longer serves: a subscription
   * runs on Antigravity. Absent otherwise.
   */
  readonly subscription_ended?: boolean;
}

/** `MachineUsage` in crates/core/src/dispatcher_rpc.rs: a worker machine's windows of one agent. */
export interface MachineUsage {
  readonly name: string;
  readonly agent: AgentKind;
  readonly five_hour?: UsageWindow;
  readonly seven_day?: UsageWindow;
  /** Paused at its limit there until then (unix seconds). */
  readonly locked_until?: number;
  readonly updated_at?: number;
}

/** `UsageWait` in crates/core/src/orchestration/dispatch/pool.rs; times in unix seconds. */
export type UsageWait =
  | { readonly kind: "not_ready" }
  | {
      readonly kind: "limit";
      readonly window: "five_hour" | "week" | null;
      readonly until: number | null;
    }
  | { readonly kind: "checking" }
  /** At its monthly API-key budget with the stop on (#2373), until the next month. */
  | { readonly kind: "budget"; readonly until: number };

/** What keeps a machine from starting workers (#982). */
export type MachineFaultKind =
  | "agent_missing"
  | "agent_login"
  | "start_failed"
  /** The machine has no copy of the repository and could not make one (#965). */
  | "no_checkout"
  /** A worker machine did not answer; it is retried by itself (#965). */
  | "unreachable"
  /** A worker machine runs an outdated Gitoodo build: no new worker until it is updated. */
  | "outdated";

/** A machine paused for new workers after a failed start (#982); it retries by itself. */
export interface MachineFault {
  readonly host: string;
  /** This computer, not a worker machine. */
  readonly local: boolean;
  readonly kind: MachineFaultKind;
  /** The last error, readable and token-free. */
  readonly reason: string;
  /** The agent and repository of the failed start, when known (#965). */
  readonly agent?: AgentKind;
  readonly repo?: string;
  /** What the reason says beyond the kind (`fault::cause_of`), e.g. `start_confirmation`. */
  readonly cause?: string;
  /** The worker log's first error line, when every start there dies at once with it (#3013). */
  readonly log_line?: string;
  /** Epoch seconds. */
  readonly since: number;
  readonly failures: number;
  /** Epoch seconds of the next retry. */
  readonly retry_at: number;
}

/** `Phase` in crates/core/src/satellite_update.rs: where a machine's automatic update stands. */
export type MachineUpdatePhase =
  | "updating"
  | "waiting"
  | "retrying"
  /** Failed again and again: noticed once, "Update" retries at once. */
  | "failed"
  /** No Gitoodo build exists for the machine's system. */
  | "no_build"
  /** The machine runs a newer version than this app: left alone. */
  | "newer";

/** `MachineUpdate` in crates/core/src/satellite_update.rs (#1181). */
export interface MachineUpdate {
  readonly host: string;
  readonly phase: MachineUpdatePhase;
  /** What failed (`HostErrorKind`, or `still_outdated`). */
  readonly reason?: string;
  /** The last error, readable and token-free. */
  readonly message?: string;
  readonly failures?: number;
  /** Epoch seconds of the next automatic attempt. */
  readonly retry_at?: number;
  /** The build is being made on the machine from this computer's source (#1435). */
  readonly building?: boolean;
  /** Crates that build compiled so far, once it compiled one (#1466). */
  readonly build_step?: number;
}

/**
 * A problem with a repository's branch settings (`Notice` in crates/core/src/repo_branches.rs): a
 * `repoSettings` message key and its values, translated by the app.
 */
export interface BranchNotice {
  readonly key: string;
  readonly values?: Readonly<Record<string, string>>;
}

/** The branch notices of one repository (`RepoNotices` in crates/core/src/repo_branches.rs). */
interface RepoBranchNotices {
  readonly accountId: string;
  readonly fullName: string;
  readonly notices: readonly BranchNotice[];
}

export interface HostSleep {
  readonly sleeping: boolean;
  readonly waking: boolean;
  readonly wakeable?: boolean;
  readonly wake_failed?: boolean;
}

export interface DispatcherStatus {
  readonly host_sleep?: Readonly<Record<string, HostSleep>>;
  readonly usage_agent?: AgentKind | null;
  readonly providers?: readonly ProviderUsage[];
  readonly usage: UsageStatus;
  readonly threshold_percent: number;
  readonly throttled: boolean;
  readonly locked_until: number | null;
  readonly workers: number;
  readonly max_workers: number;
  readonly queued: number;
  /** Ready issues no host can take under their `os:`/`host:` labels (#735); absent before. */
  readonly host_waits?: number;
  /** The worktree folder's disk is below the disk guard: no new local worker (#771). */
  readonly disk_low?: boolean;
  /** Machines that take no new worker after a failed start (#982); absent while none is paused. */
  readonly machine_faults?: readonly MachineFault[];
  /** Worker machines Gitoodo updates by itself, or could not (#1181); absent while none. */
  readonly machine_updates?: readonly MachineUpdate[];
  /** The same waits by reason (#750); absent from older dispatchers. */
  readonly host_wait_reasons?: Partial<Record<HostWaitReasonKind, number>>;
  /** `host:` names no machine here answers to, with the ready issues each pins (#750). */
  readonly unknown_hosts?: Readonly<Record<string, number>>;
  /**
   * Systems (`macos`, `linux`, `windows`) no worker machine runs, with the ready issues needing
   * one (`no_platform` waits, e.g. `host:win` without a Windows machine); they wait calmly.
   */
  readonly missing_platforms?: Readonly<Record<string, number>>;
  /**
   * By reason (`offline`, `machine_paused`, `disk_low`): the machines whose own state holds ready
   * issues back, with the issues each holds (#1643); absent while none does.
   */
  readonly host_wait_machines?: Partial<
    Record<HostWaitReasonKind, Readonly<Record<string, number>>>
  >;
  /** Of the offline machines: why each was not reached (#2569). */
  readonly host_wait_offline_causes?: Readonly<Record<string, UnreachCause>>;
  /**
   * Of `host_wait_reasons`, by reason: the waits that became a lasting blockade (#2532), listed
   * per issue on "Asked of me"; absent while none did and from older dispatchers.
   */
  readonly host_wait_escalated?: Partial<Record<HostWaitReasonKind, number>>;
  /** `orchestration.json` cannot be used: file and position, never its content (M9). */
  readonly config_problem?: string;
  /**
   * Repositories whose target or release branch setting does not fit the forge (#2711), as message
   * keys with values; absent while every repository is fine and from older dispatchers.
   */
  readonly branch_notices?: readonly RepoBranchNotices[];
  /** When the main loop last finished a round (unix seconds, #871); absent from older dispatchers. */
  readonly last_round?: number;
  /** This machine's disk (#970); absent before the first reading and from older dispatchers. */
  readonly disk?: DiskReport;
  /** Satellites whose disk is low or critical, by name (#970); absent while none is. */
  readonly disk_hosts?: Readonly<Record<string, DiskReport>>;
  /**
   * Agents installed but signed out, per machine (`local` or the worker machine's name), on the
   * agent's own word: no worker of that agent starts there until someone signs in there. Absent
   * while every login works and from older dispatchers.
   */
  readonly signed_out?: Readonly<Record<string, readonly AgentKind[]>>;
  /**
   * What this computer can hand to worker machines whose own sign-in does not work (#1259), per
   * agent (Claude Code, Codex). Absent without worker machines and from older dispatchers.
   */
  readonly login_offer?: readonly LoginOfferState[];
  /** Worker machines whose workers use this computer's sign-in now, by agent (#1259). */
  readonly transferred?: Readonly<Record<string, readonly AgentKind[]>>;
  /**
   * Worker machines that answer but whose every enabled agent is signed out, with no sign-in of
   * this computer to stand in (#1259): nothing starts there until someone acts.
   */
  readonly stranded?: readonly string[];
  /** This computer's account per agent, as a short tag (#1274). */
  readonly accounts?: readonly AccountTag[];
  /**
   * Per worker machine the agents whose workers there use another account than this computer's,
   * with that account's short tag (#1274).
   */
  readonly other_account?: Readonly<Record<string, readonly AccountTag[]>>;
  /** Per worker machine what it does with this computer's carried setup; names only. */
  readonly carry?: Readonly<Record<string, CarryHostStatus>>;
  /**
   * Machines removed from the list that have not yet confirmed the drop of this computer's setup
   * and sign-ins (#1416); absent while there are none and from older dispatchers.
   */
  readonly carry_leaving?: readonly string[];
  /**
   * Per worker machine what it holds of the files chosen for the worker machines: paths,
   * states and reasons only; absent while nothing is chosen and from older dispatchers.
   */
  readonly files?: Readonly<Record<string, FilesHostStatus>>;
  /** The resolver's line on the status page (a step); absent before the first round. */
  readonly resolver?: StepStatus | null;
  /** The worker machines and whether each answered its last poll (#1421); absent without any. */
  readonly machines?: readonly MachineReach[];
  /**
   * Every machine workers run on, this computer first, with its running workers and places as
   * of the last push round (the status bar's worker count); absent before it and from older
   * dispatchers.
   */
  readonly places?: readonly MachinePlaces[];
  /**
   * Machines whose workers run another model than the chosen one (their agent lacks or refused
   * it), with what they run; absent while every machine runs it and from older dispatchers.
   */
  readonly machine_models?: readonly MachineModel[];
  /**
   * Each worker machine's usage windows per agent with limits, for its own sign-in; absent
   * without worker machines and from older dispatchers.
   */
  readonly machine_usage?: readonly MachineUsage[];
  /** Why the autopilot starts nothing at all; absent while it may start workers. */
  readonly stopped?: "halted" | "no_autopilot";
}

/** `MachineModel` in crates/core/src/agent/machine_model.rs: names and model ids only. */
export interface MachineModel {
  /** For people; this computer by its own name. */
  readonly host: string;
  /** This computer; absent on the others. */
  readonly local?: boolean;
  readonly agent: AgentKind;
  /** The model chosen in the settings. */
  readonly chosen: string;
  /** What its workers run instead; absent: the agent's own default. */
  readonly uses?: string;
  readonly why: "not_offered" | "older_version" | "unknown" | "refused";
  /** The agent's version there, where known. */
  readonly version?: string;
}

/** `MachinePlaces` in crates/core/src/dispatcher_rpc.rs: names and counts only. */
export interface MachinePlaces {
  /** For people; this computer by its own name. */
  readonly name: string;
  /** This computer; absent on the others. */
  readonly local?: boolean;
  readonly online: boolean;
  /** Answers but takes no new worker (paused after a failed start, disk low); absent while not. */
  readonly paused?: boolean;
  /** Workers running there, starts under way included. */
  readonly running: number;
  /** Workers it may run at once. */
  readonly places: number;
}

/** `MachineReach` in crates/core/src/dispatcher_rpc.rs: names only. */
export interface MachineReach {
  readonly name: string;
  readonly online: boolean;
}

/** `LaunchState` in src-tauri/src/launch_state.rs: the app start's service step, epoch ms. */
export interface LaunchState {
  readonly started_at: number;
  readonly done_at: number | null;
  /** When it (re)started services; their activity from before is the old run's. */
  readonly restarted_at: number | null;
}

/** `login_transfer::AccountTag`: an agent's account, only as the short tag of its fingerprint. */
interface AccountTag {
  readonly agent: AgentKind;
  readonly tag: string;
}

/** Why this computer has no sign-in to hand on for an agent (`login_transfer::Unavailable`). */
export type LoginUnavailable =
  "no_login" | "api_key" | "expires_soon" | "keyring" | "unsupported" | "keychain";

/** `login_transfer::OfferState`: whether this computer can hand on one agent's sign-in. */
interface LoginOfferState {
  readonly agent: AgentKind;
  /** Why it cannot now; absent when it can. */
  readonly unavailable?: LoginUnavailable;
}

/**
 * `Level` in crates/core/src/hygiene/disk.rs (#970): `low` holds new workers back, `critical`
 * pauses the running ones as well.
 */
export type DiskLevel = "ok" | "low" | "critical";

/** `Volume` in crates/core/src/hygiene/disk.rs: one watched volume. */
export interface DiskVolume {
  /** What it holds: Gitoodo's worktrees, its own data (and the agents' next to it). */
  readonly roles: readonly ("worktrees" | "app_data")[];
  /** The folder measured. */
  readonly path: string;
  /** `null`: no reading (a missing drive, an error); such a volume holds nothing back. */
  readonly free_bytes: number | null;
  readonly total_bytes: number | null;
  readonly low_bytes: number;
  readonly critical_bytes: number;
  readonly level: DiskLevel;
  /** Bytes to free so the level ends; 0 at `ok`. */
  readonly free_up_bytes: number;
}

/** `Report` in crates/core/src/hygiene/disk.rs: the disk state of one machine. */
export interface DiskReport {
  /** The worst level of the volumes. */
  readonly level: DiskLevel;
  readonly volumes: readonly DiskVolume[];
  /** Workers paused for lack of space. */
  readonly paused: number;
  /** The automatic clean-up for a low disk on this machine; absent from worker machines. */
  readonly cleanup?: DiskCleanup;
  /** A worker machine's suggestions (#1680): what goes after a confirmation here. */
  readonly suggestions?: readonly HostOffer[];
  /** A worker machine's confirmed removals, running or ended a short while ago (#1680). */
  readonly removals?: readonly HostRemoval[];
  /**
   * How much the disk needs the person (`Attention` in disk.rs): `info` while the automatic
   * clean-up copes (no warning), `warn` once it did all it may or failed, `critical` while work
   * is stopped. Absent from older dispatchers.
   */
  readonly attention?: DiskAttention;
}

/** `Attention` in crates/core/src/hygiene/disk.rs. */
export type DiskAttention = "none" | "info" | "warn" | "critical";

/** `Offer` in crates/core/src/autoclean/suggest.rs: a worker machine's suggestion (#1680). */
export interface HostOffer {
  readonly id: string;
  /** `build_elsewhere` or `device_support`. */
  readonly kind: string;
  /** As the machine writes it. */
  readonly path: string;
  readonly bytes: number;
  readonly complete: boolean;
  /** Unix seconds of its newest write; absent: unknown. */
  readonly changed?: number;
}

/** `Removal` in crates/core/src/autoclean/suggest.rs: a confirmed removal on a worker machine. */
export interface HostRemoval {
  readonly id: string;
  readonly path: string;
  readonly state: "running" | "done" | "failed";
  /** Bytes freed (`done`). */
  readonly bytes: number;
  /** Unix seconds of its start or end. */
  readonly at: number;
  /** Why it did not go (`failed`): `in-use`, `changed-recently`, `gone`, ... */
  readonly reason?: string | null;
}

/**
 * `Cleanup` in crates/core/src/hygiene/disk.rs: once the disk runs low, Gitoodo first removes
 * the build output it may remove itself and reminds the running workers; the user is told only
 * after that pass, with what it freed.
 */
export interface DiskCleanup {
  readonly running: boolean;
  /** The highest level whose pass is done; `ok` while none is. */
  readonly done_for: DiskLevel;
  /** Unix seconds the last pass ended; 0: none yet. */
  readonly at: number;
  readonly freed_bytes: number;
  /** The last pass failed and freed nothing; absent from older dispatchers. */
  readonly failed?: boolean;
  /**
   * Ready issues wait because their build does not fit here (#1804): the pass runs for them
   * with the missing space as its goal before they are announced. Absent from older dispatchers.
   */
  readonly build_held?: boolean;
  /** The pass for the builds that wait is done; they may be announced. */
  readonly build_done?: boolean;
}

/** `Status` in src-tauri/src/dispatcher.rs; `status` only while the dispatcher runs. */
export interface DispatcherStatusReply {
  readonly state: DispatcherWorkers["state"];
  readonly status: DispatcherStatus | null;
}

/** `Steered` in src-tauri/src/steering.rs: what a steering command did and to what. */
export interface Steered {
  readonly action:
    | "park"
    | "stop"
    | "restart"
    | "hold"
    | "unhold"
    | "cancel"
    | "boost"
    | "unboost"
    | "pause"
    | "resume";
  /** Worker key, `<account>/<repo>#<n>` or `<account>/<repo>`. */
  readonly target: string;
}

/**
 * `reason` of a `CmdError` with `kind: "steering"` (src-tauri/src/error.rs): `direct_mode`,
 * `dispatcher_offline`, `refused` (the message names the cause), `invalid_state`, and for an
 * instruction (#883) `half_typed` (a human left unsent text in the input line) or
 * `invalid_instruction` (empty or too long).
 */
export type SteeringReason =
  | "direct_mode"
  | "dispatcher_offline"
  | "refused"
  | "invalid_state"
  | "half_typed"
  | "invalid_instruction";

/** `TerminalEvent` in src-tauri/src/dispatcher.rs; output bytes are base64. */
export type TerminalEvent =
  | { readonly kind: "output"; readonly data: string }
  /** The worker terminal's size in cells; read-only views draw at it. */
  | { readonly kind: "size"; readonly cols: number; readonly rows: number }
  | { readonly kind: "exit"; readonly code?: number | null }
  | { readonly kind: "refused" }
  | { readonly kind: "closed" };

/** `Usage` in crates/core/src/orchestrator_chat/events.rs: token counts of one finished turn. */
export interface ChatUsage {
  readonly input_tokens: number;
  readonly output_tokens: number;
  readonly cache_read_tokens: number;
  readonly cache_creation_tokens: number;
}

/**
 * `ChatScope` in crates/core/src/orchestrator_chat/scope.rs (#339): what the orchestrator chat
 * looks at. `repo` is the full name (`owner/name`) on the account `account`.
 */
export type ChatScope =
  | { readonly kind: "all" }
  | { readonly kind: "repo"; readonly account: string; readonly repo: string }
  | {
      readonly kind: "item";
      readonly account: string;
      readonly repo: string;
      readonly number: number;
    };

/** `Change` in crates/core/src/orchestrator_chat/proposal.rs (#340), tagged by `kind`. */
type ProposalChange =
  | { readonly kind: "comment"; readonly body: string }
  | { readonly kind: "labels"; readonly add: readonly string[]; readonly remove: readonly string[] }
  | { readonly kind: "status"; readonly status: IssueState }
  /** A non-empty `reason` is posted as a comment before closing. */
  | { readonly kind: "close"; readonly reason: string | null }
  | { readonly kind: "reopen" }
  | {
      readonly kind: "create_issue";
      readonly title: string;
      readonly body: string;
      readonly labels: readonly string[];
    }
  /** The answer to one question card; the preview carries the exact comment. */
  | {
      readonly kind: "answer";
      readonly block_id: string;
      readonly answers: readonly unknown[];
      readonly free_text: string | null;
    }
  /** Gitoodo's own state, not a forge write: the repo's dispatching, the item's worker. */
  | { readonly kind: "pause_repo" }
  | { readonly kind: "resume_repo" }
  | { readonly kind: "stop_worker" }
  /** A new repository (#1654) through the app's "New project" path, then turned on in Gitoodo. */
  | {
      readonly kind: "create_repo";
      readonly private: boolean;
      readonly folder: string | null;
      readonly autopilot: boolean;
    };

/** `Proposal` in crates/core/src/orchestrator_chat/proposal.rs: a change the chat proposed. */
export interface Proposal {
  readonly account: string;
  /** `owner/name`. */
  readonly repo: string;
  /** The item changed; `null` for a new issue. */
  readonly number: number | null;
  readonly item_kind: IssueKind;
  readonly change: ProposalChange;
}

/** `ProposalState`, tagged by `phase`: nothing is written before the human's OK. */
export type ProposalState =
  | { readonly phase: "pending" }
  | { readonly phase: "applying" }
  | { readonly phase: "applied"; readonly link: string }
  | { readonly phase: "failed"; readonly error: string }
  | { readonly phase: "discarded" };

/** State and labels of an item on one side of a change. */
export interface ProposalSide {
  readonly open: boolean;
  readonly labels: readonly string[];
}

interface ProposalPreview {
  readonly title: string | null;
  /** The exact comment an answer posts; `null` for every other change. */
  readonly body: string | null;
  /** `null` for a new issue. */
  readonly before: ProposalSide | null;
  /** `null` for a comment, which changes neither state nor labels. */
  readonly after: ProposalSide | null;
}

/** `ProposalView` in src-tauri/src/orchestrator_chat.rs: one proposal as its card shows it. */
export interface ProposalView {
  /** The tool call id of the proposal. */
  readonly id: string;
  readonly proposal: Proposal;
  readonly state: ProposalState;
  /** Read only while the proposal waits for the OK. */
  readonly preview: ProposalPreview | null;
  /** Why the preview could not be read; safe to show. */
  readonly preview_error: string | null;
  /** A new repository's plan and folder check (#1654), while it waits for the OK. */
  readonly setup?: ProjectPreview | null;
}

/** `ProjectPreview` in src-tauri/src/orchestrator_chat.rs. */
export interface ProjectPreview {
  readonly plan: SetupPlan;
  readonly folder: FolderCheck | null;
}

/** `ChatEvent` in crates/core/src/orchestrator_chat/events.rs, tagged by `type` (#309). */
export type ChatEvent =
  | {
      readonly type: "started";
      readonly session_id: string;
      readonly model: string | null;
      readonly tools: readonly string[];
    }
  | { readonly type: "text"; readonly text: string }
  | {
      readonly type: "tool_use";
      readonly id: string;
      readonly name: string;
      readonly input: unknown;
    }
  | {
      readonly type: "tool_result";
      readonly id: string;
      readonly text: string;
      readonly is_error: boolean;
    }
  | {
      readonly type: "turn_done";
      readonly session_id: string | null;
      readonly is_error: boolean;
      readonly result: string;
      readonly usage: ChatUsage;
      readonly cost_usd: number | null;
    }
  | { readonly type: "other"; readonly kind: string }
  | { readonly type: "malformed"; readonly line: string }
  | { readonly type: "ended"; readonly code: number | null };

/** `Thresholds` in crates/core/src/usage_warnings.rs: warning thresholds in percent per window. */
export interface LimitThresholds {
  readonly five_hour: readonly number[];
  readonly seven_day: readonly number[];
}

/** `WarningConfig` in crates/core/src/usage_warnings.rs (#759). */
export interface LimitWarnings {
  readonly enabled: boolean;
  readonly thresholds: LimitThresholds;
  /** Own thresholds per agent id (`claude_code`, `codex`); absent = the global ones. */
  readonly per_agent: Readonly<Record<string, LimitThresholds>>;
  readonly in_app: boolean;
  readonly system: boolean;
}

/** `Warning` in crates/core/src/usage_warnings.rs: one crossed threshold (event `limit-warning`). */
export interface LimitWarning {
  readonly agent: AgentKind;
  readonly window: "five_hour" | "seven_day";
  readonly percent: number;
  readonly threshold: number;
  readonly resets_at: number | null;
  readonly paused: boolean;
  readonly age_secs: number | null;
}
