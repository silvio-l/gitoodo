// Pure helpers of the settings view: account health, value labels of the general rows,
// translated wizard errors. Kept free of React so they can be tested directly.

import { isKeychainCause, syncCause, type KeychainCause, type SyncCause } from "../../core/errors";
import type { CmdError, RepoRef, Settings, SnapshotEvent } from "../../core/types";
import type { MessageKey, PluralKey } from "../../i18n";

/** Health of one account row, from the last snapshot of that account. */
export type AccountHealth =
  | { readonly state: "connected" }
  | { readonly state: "pending" }
  /** Token rejected or lacking a scope: ink "!" bar and "Token ersetzen …". */
  | { readonly state: "invalid"; readonly cause: SyncCause }
  /** Any other sync failure (server down, TLS, rate limit): the token itself may be fine. */
  | { readonly state: "failing"; readonly cause: SyncCause };

export function accountHealth(snapshot: SnapshotEvent | undefined): AccountHealth {
  if (snapshot === undefined) return { state: "pending" };
  if (snapshot.error === null)
    return snapshot.synced ? { state: "connected" } : { state: "pending" };
  const cause = syncCause(snapshot.cause);
  if (cause.code === "token_rejected" || cause.code === "missing_scope") {
    return { state: "invalid", cause };
  }
  return { state: "failing", cause };
}

/** Bounds of the poll interval in seconds (same as `MIN_POLL_SECS`/`MAX_POLL_SECS` in the core). */
const MIN_INTERVAL = 30;
const MAX_INTERVAL = 900;

/** Interval choices of the "Abgleich" page, from 30 s to 15 min. */
const INTERVAL_CHOICES = [30, 60, 120, 300, 600, 900] as const;

/** Whole seconds within 30..900; anything unreadable falls back to the default 60 s. */
export function clampInterval(seconds: number): number {
  if (!Number.isFinite(seconds)) return 60;
  return Math.min(MAX_INTERVAL, Math.max(MIN_INTERVAL, Math.round(seconds)));
}

/** Choices shown on the "Abgleich" page: the fixed steps plus a stored value between them. */
export function intervalChoices(current: number): number[] {
  const values: number[] = [...INTERVAL_CHOICES];
  const clamped = clampInterval(current);
  if (!values.includes(clamped)) values.push(clamped);
  return values.sort((a, b) => a - b);
}

/** Seconds below two minutes ("every 60 s"), whole minutes from there on ("every 5 min"). */
export function intervalText(seconds: number): { key: PluralKey; count: number } {
  if (seconds < 120 || seconds % 60 !== 0) {
    return { key: "settings.everySeconds", count: seconds };
  }
  return { key: "settings.everyMinutes", count: seconds / 60 };
}

/** Generic sentence on where the token lives; never names a concrete keychain item. */
export function keychainKey(userAgent: string): MessageKey {
  return /windows/i.test(userAgent) ? "settings.keychainWindows" : "settings.keychainMac";
}

const ERROR_KEYS: Readonly<Record<string, MessageKey>> = {
  empty_token: "settings.errEmptyToken",
  token_rejected: "settings.errTokenRejected",
  token_forbidden: "settings.errTokenForbidden",
  forge_unreachable: "settings.errUnreachable",
  tls: "settings.errTls",
  rate_limited: "settings.errRateLimited",
  not_found: "settings.errNotFound",
  server_error: "settings.errServer",
  unexpected_response: "settings.errUnexpected",
  unsupported_url: "settings.errUnsupportedUrl",
  forge_redirected: "settings.errRedirected",
  invalid_host: "settings.errInvalidHost",
  duplicate_account: "settings.errDuplicate",
  keychain: "settings.errKeychain",
};

/** Translated text for an error kind; raw core messages are never shown. */
export function wizardErrorKey(kind: string): MessageKey {
  return ERROR_KEYS[kind] ?? "settings.errFailed";
}

/**
 * Text of a failed wizard step. A rate limit with a wait the forge named says when the next try
 * can work instead of "try again shortly" (#337); every other error keeps its fixed text.
 */
export function wizardErrorText(
  kind: string,
  waitSecs: number | null,
): { readonly key: MessageKey } | { readonly plural: PluralKey; readonly count: number } {
  if (kind === "rate_limited" && waitSecs !== null && waitSecs > 0) {
    return waitSecs < 120
      ? { plural: "settings.errRateLimitedSeconds", count: waitSecs }
      : { plural: "settings.errRateLimitedMinutes", count: Math.ceil(waitSecs / 60) };
  }
  return { key: wizardErrorKey(kind) };
}

/** Rejections of `invoke` carry the serialized CmdError; anything else becomes `failed`. */
export function toCmdError(err: unknown): CmdError {
  if (typeof err === "object" && err !== null && "kind" in err && typeof err.kind === "string") {
    const missing =
      "missing_scope" in err && typeof err.missing_scope === "string"
        ? err.missing_scope
        : undefined;
    const wait =
      "retry_after_secs" in err && typeof err.retry_after_secs === "number"
        ? err.retry_after_secs
        : undefined;
    return {
      kind: err.kind,
      message: "",
      ...(missing === undefined ? {} : { missing_scope: missing }),
      ...(wait === undefined ? {} : { retry_after_secs: wait }),
    };
  }
  return { kind: "failed", message: "" };
}

const CAUSE_KEYS = {
  token_rejected: "shell.causeTokenRejected",
  missing_scope: "shell.causeMissingScope",
  unreachable: "shell.causeUnreachable",
  tls: "shell.causeTls",
  rate_limited: "shell.causeRateLimited",
  keychain_access: "shell.causeKeychainAccess",
  keychain_denied: "shell.causeKeychainDenied",
  failed: "shell.causeFailed",
} as const satisfies Readonly<Record<SyncCause["code"], MessageKey>>;

/** Translated sync cause of an account row (same wording as the error bar under the tabs). */
export function causeMessage(cause: SyncCause): {
  key: MessageKey;
  vars: Record<string, string>;
} {
  return {
    key: CAUSE_KEYS[cause.code],
    vars: cause.code === "missing_scope" ? { scope: cause.scope } : {},
  };
}

/**
 * What a failed repo list read means for the user: a token the keychain still has to release
 * (the system prompt never appears on its own), or a named cause. Never the raw core text.
 */
export function repoLoadProblem(
  error: unknown,
):
  | { readonly kind: "keychain"; readonly cause: KeychainCause }
  | { readonly kind: "cause"; readonly key: MessageKey; readonly vars: Record<string, string> } {
  const cause = commandCause(error);
  if (isKeychainCause(cause)) return { kind: "keychain", cause: cause.code };
  return { kind: "cause", ...causeMessage(cause) };
}

/** `CmdError` kinds (src-tauri/src/error.rs) that already name a sync cause. */
const KIND_CAUSE: Readonly<Record<string, SyncCause>> = {
  token_rejected: { code: "token_rejected" },
  forge_unreachable: { code: "unreachable" },
  tls: { code: "tls" },
  rate_limited: { code: "rate_limited" },
};

/**
 * Cause of a failed command, from the kind of its serialized `CmdError` (and the keychain's
 * reason); the English message is never read (#1088).
 */
function commandCause(error: unknown): SyncCause {
  if (typeof error !== "object" || error === null) return { code: "failed" };
  const { kind, reason, missing_scope } = error as Partial<CmdError>;
  if (kind === "token_forbidden" && typeof missing_scope === "string") {
    return { code: "missing_scope", scope: missing_scope };
  }
  if (kind === "keychain" && reason === "access_needed") return { code: "keychain_access" };
  if (kind === "keychain" && reason === "denied") return { code: "keychain_denied" };
  return (kind === undefined ? undefined : KIND_CAUSE[kind]) ?? { code: "failed" };
}

/** Stable, language-independent test id part for a scope such as `read:user`. */
export function scopeId(scope: string): string {
  return scope.toLowerCase().replace(/[^a-z0-9]+/g, "-");
}

/** Whether the repo of the account is polled (repos are on unless switched off). */
export function repoEnabled(disabled: readonly RepoRef[], account: string, repo: string): boolean {
  return !disabled.some((r) => r.account_id === account && r.full_name === repo);
}

/** New `disabled_repos` after switching one repo on or off; other entries keep their order. */
export function setRepoEnabled(
  disabled: readonly RepoRef[],
  account: string,
  repo: string,
  enabled: boolean,
): RepoRef[] {
  const rest = disabled.filter((r) => !(r.account_id === account && r.full_name === repo));
  return enabled ? rest : [...rest, { account_id: account, full_name: repo }];
}

/** Number of switched-on repos of an account, given the repos it can see. */
export function enabledRepoCount(
  disabled: readonly RepoRef[],
  account: string,
  repos: readonly string[],
): number {
  return repos.filter((repo) => repoEnabled(disabled, account, repo)).length;
}

export type NotificationKind = Settings["notifications"][number];

/**
 * Value of the "Mitteilungen" row: both switches of the page, new questions and the deadline
 * reminder, so a reminder that still posts never reads as "off" (#1649).
 */
export function notificationsSummary(
  kinds: readonly NotificationKind[],
  reminder: boolean,
): MessageKey {
  if (kinds.includes("question")) {
    return reminder ? "settings.notifyQuestionsReminder" : "settings.notifyQuestions";
  }
  return reminder ? "settings.notifyReminderOnly" : "settings.off";
}

/** Notification kinds after switching one on or off; `question` is the only kind. */
export function setNotification(kind: NotificationKind, enabled: boolean): NotificationKind[] {
  return enabled ? [kind] : [];
}

/** The switchable part of a "waiting for me" view; `views` arrive untyped from the core. */
export interface WaitingView {
  readonly id: string;
  readonly name: string;
  readonly counts_in_tray: boolean;
  readonly hide_if_my_comment_last: boolean;
  /** Only items assigned to my login (#143). */
  readonly assigned_to_me: boolean;
  /** Item must carry all of these labels (#143). */
  readonly labels_include: readonly string[];
  /** Item must carry none of these labels (#143). */
  readonly labels_exclude: readonly string[];
  /** Only issues or only pull requests; `null` = both (#146). */
  readonly kind: ViewKind | null;
  /** Account ids the view covers; empty = all accounts (#146). */
  readonly accounts: readonly string[];
  /** Repos the view covers (#146). */
  readonly repos: ViewRepos;
}

/** `IssueKind` of the core. */
export type ViewKind = "issue" | "pull";

/** `RepoScope` of the core: all repos, or the listed repos of each account. */
export type ViewRepos =
  { readonly mode: "all" } | { readonly mode: "selection"; readonly repos: readonly RepoRef[] };

export type ViewFlag = "counts_in_tray" | "hide_if_my_comment_last" | "assigned_to_me";

export type ViewLabels = "labels_include" | "labels_exclude";

function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function stringList(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
}

/** "Waiting for me" views in display order; other view types have no switches here. */
export function waitingViews(views: readonly unknown[]): WaitingView[] {
  return views.flatMap((view) => {
    if (!isRecord(view) || view["type"] !== "waiting_for_me") return [];
    const id = view["id"];
    const name = view["name"];
    if (typeof id !== "string" || typeof name !== "string") return [];
    return [
      {
        id,
        name,
        // Core defaults when a field is missing (`IssueFilterConfig::default`).
        counts_in_tray: view["counts_in_tray"] === true,
        hide_if_my_comment_last: view["hide_if_my_comment_last"] !== false,
        assigned_to_me: view["assigned_to_me"] === true,
        labels_include: stringList(view["labels_include"]),
        labels_exclude: stringList(view["labels_exclude"]),
        // Views stored before #146 carry none of these: no restriction.
        kind: view["kind"] === "issue" || view["kind"] === "pull" ? view["kind"] : null,
        accounts: stringList(view["accounts"]),
        repos: repoScope(view["repos"]),
      },
    ];
  });
}

function repoScope(value: unknown): ViewRepos {
  if (!isRecord(value) || value["mode"] !== "selection") return { mode: "all" };
  const repos = Array.isArray(value["repos"]) ? value["repos"] : [];
  return {
    mode: "selection",
    repos: repos.flatMap((repo) =>
      isRecord(repo) &&
      typeof repo["account_id"] === "string" &&
      typeof repo["full_name"] === "string"
        ? [{ account_id: repo["account_id"], full_name: repo["full_name"] }]
        : [],
    ),
  };
}

/** Views with one field of one waiting view replaced; every other field passes through. */
function setViewField(
  views: readonly unknown[],
  id: string,
  field: string,
  value: unknown,
): unknown[] {
  return views.map((view) => (isWaiting(view, id) ? { ...view, [field]: value } : view));
}

/** Views with the kind of one view set; `null` shows issues and pull requests (#146). */
export function setViewKind(
  views: readonly unknown[],
  id: string,
  kind: ViewKind | null,
): unknown[] {
  return setViewField(views, id, "kind", kind);
}

/** Whether a view covers the account; an empty account list covers every account. */
export function viewCoversAccount(view: WaitingView, accountId: string): boolean {
  return view.accounts.length === 0 || view.accounts.includes(accountId);
}

/**
 * Whether the account of a view can be switched off: at least one known account stays covered,
 * so the switch of the last covered account is locked.
 */
export function canDropAccount(
  view: WaitingView,
  accountId: string,
  known: readonly string[],
): boolean {
  return known.some((other) => other !== accountId && viewCoversAccount(view, other));
}

/**
 * Views with one account of one view switched on or off (#146). The list is stored against the
 * `known` accounts in their order: covering all of them stores `[]` (all, also accounts added
 * later); ids of removed accounts are dropped; the last covered account is never switched off.
 */
export function setViewAccount(
  views: readonly unknown[],
  id: string,
  accountId: string,
  on: boolean,
  known: readonly string[],
): readonly unknown[] {
  const view = waitingViews(views).find((v) => v.id === id);
  if (view === undefined) return views;
  if (!on && !canDropAccount(view, accountId, known)) return views;
  const next = known.filter((other) => (other === accountId ? on : viewCoversAccount(view, other)));
  return setViewField(views, id, "accounts", next.length === known.length ? [] : next);
}

/**
 * Views with the repo scope of one view switched between all repos and a selection (#146). A
 * selection starts empty and keeps what was picked while the view stays in selection mode.
 */
export function setViewRepoMode(
  views: readonly unknown[],
  id: string,
  mode: ViewRepos["mode"],
): readonly unknown[] {
  const view = waitingViews(views).find((v) => v.id === id);
  if (view === undefined || view.repos.mode === mode) return views;
  return setViewField(views, id, "repos", mode === "all" ? { mode } : { mode, repos: [] });
}

/** Whether the repo of the account is picked in the view's selection; "all" covers every repo. */
export function viewHasRepo(view: WaitingView, repo: RepoRef): boolean {
  return (
    view.repos.mode === "all" ||
    view.repos.repos.some((r) => r.account_id === repo.account_id && r.full_name === repo.full_name)
  );
}

/** Views with one repo added to or removed from the selection of one view (#146). */
export function setViewRepo(
  views: readonly unknown[],
  id: string,
  repo: RepoRef,
  on: boolean,
): readonly unknown[] {
  const view = waitingViews(views).find((v) => v.id === id);
  if (view?.repos.mode !== "selection" || viewHasRepo(view, repo) === on) return views;
  const repos = on
    ? [...view.repos.repos, { account_id: repo.account_id, full_name: repo.full_name }]
    : view.repos.repos.filter(
        (r) => r.account_id !== repo.account_id || r.full_name !== repo.full_name,
      );
  return setViewField(views, id, "repos", { mode: "selection", repos });
}

/** Views with one flag of one view changed; every other field passes through untouched. */
export function setViewFlag(
  views: readonly unknown[],
  id: string,
  flag: ViewFlag,
  value: boolean,
): unknown[] {
  return views.map((view) =>
    isRecord(view) && view["type"] === "waiting_for_me" && view["id"] === id
      ? { ...view, [flag]: value }
      : view,
  );
}

/**
 * Labels typed as a comma-separated list: trimmed, empty entries dropped, duplicates removed
 * without regard to case (the first spelling wins).
 */
export function parseLabels(text: string): string[] {
  const seen = new Set<string>();
  return text
    .split(",")
    .map((label) => label.trim())
    .filter((label) => {
      const key = label.toLowerCase();
      if (label === "" || seen.has(key)) return false;
      seen.add(key);
      return true;
    });
}

/** Views with one label list of one view replaced; every other field passes through untouched. */
export function setViewLabels(
  views: readonly unknown[],
  id: string,
  field: ViewLabels,
  labels: readonly string[],
): unknown[] {
  return views.map((view) =>
    isRecord(view) && view["type"] === "waiting_for_me" && view["id"] === id
      ? { ...view, [field]: [...labels] }
      : view,
  );
}

/** Id of the default view; its stored English name is shown translated. */
const DEFAULT_VIEW_ID = "waiting-for-me";

/** Stored name of the default view until the human renames it (`ViewConfig::waiting_for_me`). */
const DEFAULT_VIEW_NAME = "Waiting for me";

function isWaiting(view: unknown, id?: string): view is Readonly<Record<string, unknown>> {
  return (
    isRecord(view) && view["type"] === "waiting_for_me" && (id === undefined || view["id"] === id)
  );
}

/** First free id of the form `view-<n>` among all views. */
export function newViewId(views: readonly unknown[]): string {
  const taken = new Set(views.flatMap((v) => (isRecord(v) ? [v["id"]] : [])));
  let n = 1;
  while (taken.has(`view-${String(n)}`)) n += 1;
  return `view-${String(n)}`;
}

/**
 * Views with a new "waiting for me" view appended. It starts with the core defaults, no
 * criteria and the tray counter on, so it shows up right away (#145).
 */
export function addWaitingView(views: readonly unknown[], name: string): unknown[] {
  const trimmed = name.trim();
  return [
    ...views,
    {
      type: "waiting_for_me",
      id: newViewId(views),
      name: trimmed === "" ? DEFAULT_VIEW_NAME : trimmed,
      accounts: [],
      repos: { mode: "all" },
      kind: null,
      labels_include: [],
      labels_exclude: [],
      assigned_to_me: false,
      hide_if_my_comment_last: true,
      counts_in_tray: true,
    },
  ];
}

/** Views with one view renamed; a blank name leaves the list unchanged. */
export function renameWaitingView(
  views: readonly unknown[],
  id: string,
  name: string,
): readonly unknown[] {
  const trimmed = name.trim();
  if (trimmed === "") return views;
  return views.map((view) => (isWaiting(view, id) ? { ...view, name: trimmed } : view));
}

/**
 * Views with one "waiting for me" view swapped with its previous (`-1`) or next (`1`) one of
 * the same type; views of other types keep their slots. At the edge the list is unchanged.
 */
export function moveWaitingView(
  views: readonly unknown[],
  id: string,
  step: -1 | 1,
): readonly unknown[] {
  const slots = views.flatMap((view, index) => (isWaiting(view) ? [index] : []));
  const at = slots.findIndex((index) => isWaiting(views[index], id));
  const from = slots[at];
  const to = slots[at + step];
  if (at < 0 || from === undefined || to === undefined) return views;
  const next = [...views];
  [next[from], next[to]] = [views[to], views[from]];
  return next;
}

/** Whether a view can be deleted: at least one "waiting for me" view always remains. */
export function canRemoveWaitingView(views: readonly unknown[]): boolean {
  return views.filter((view) => isWaiting(view)).length > 1;
}

/** Views without the given one; the last "waiting for me" view is never removed. */
export function removeWaitingView(views: readonly unknown[], id: string): readonly unknown[] {
  if (!canRemoveWaitingView(views)) return views;
  return views.filter((view) => !isWaiting(view, id));
}

/** Whether a view shows the translated default name: the default view, not yet renamed. */
export function hasDefaultName(view: { readonly id: string; readonly name: string }): boolean {
  return view.id === DEFAULT_VIEW_ID && view.name === DEFAULT_VIEW_NAME;
}
