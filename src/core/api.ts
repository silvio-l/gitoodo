// Thin typed wrappers around Tauri commands and events. Network access stays in Rust.

import { invoke, invokeStream, listen, type CommandArgs } from "../platform/platform";
import type {
  AnswerEvent,
  OrphanMark,
  NativeHelpMenu,
  PollTimes,
  AgentKind,
  AccountConfig,
  AskTo,
  AccountPermissions,
  AddedAccount,
  BuildIdentity,
  ChatEvent,
  ChatKind,
  FindingKind,
  ChatScope,
  CmdError,
  ControlState,
  ForgeWrite,
  HygieneAction,
  HygieneStatus,
  StepStatus,
  MergeGate,
  ChecklistItem,
  Comment,
  IssuePage,
  DoneList,
  IssueThread,
  CoreAnswer,
  Counts,
  DispatcherStatusReply,
  LaunchState,
  LimitWarning,
  DispatcherWorkers,
  ForgeKind,
  ForgeLanguage,
  ForgeLocale,
  ImportPreview,
  ImportResult,
  IssueKind,
  IssueState,
  ModelFallback,
  ProposalState,
  ProposalView,
  PassProgress,
  ReadModel,
  ReleaseFocusChoice,
  ReleaseReport,
  Replacement,
  RepoSteeredEvent,
  Settings,
  WorkerModelTable,
  SnapshotEvent,
  StorageOverview,
  Steered,
  SyncState,
  SyncStateEvent,
  RepoProgressEvent,
  RepoListEvent,
  RepoRenamedEvent,
  TerminalEvent,
  TokenCheck,
  TokenState,
  Unseen,
  RightNeed,
  RightsCheck,
  RightsMode,
} from "./types";
import {
  listPrefsFromSettings,
  withListPrefs,
  type AllListPrefs,
  type ListPrefs,
  type ListViewId,
} from "./listFilter";
import { CHANGE_COMMANDS, noteChange } from "./changes";
import { reportInvokeError } from "./log";

interface EventPayloads {
  snapshot: SnapshotEvent;
  /** An answer from any client (window, tray, paired phone) changed state (#1873). */
  answered: AnswerEvent;
  /** A paired phone switched a repository's autopilot (#1895). */
  "repo-steered": RepoSteeredEvent;
  /** A paired phone decided a "Remember?" card entry (#2236). */
  "memory-decided": null;
  counts: Counts;
  unseen: Unseen;
  "sync-started": SyncStateEvent;
  "sync-finished": SyncStateEvent;
  /** A poll listed an account's repos or got one repo through (#940). */
  "repo-progress": RepoProgressEvent;
  /** An account's repo list changed: repos found or gone on the forge. */
  "repo-list": RepoListEvent;
  /** A repository was renamed or moved on the forge; the app's records follow (#2524). */
  "repo-renamed": RepoRenamedEvent;
  "sync-requested": null;
  "open-settings": null;
  /** The app menu's "About Gitoodo" (macOS). */
  "open-about": null;
  "window-opened": null;
  "startup-error": CmdError;
  "permissions-changed": AccountPermissions[];
  "window-mode": WindowMode;
  /** Entry id clicked in the native macOS Help menu (#212). */
  "help-menu": string;
  /** One event of the orchestrator chat session (#309). */
  "orchestrator-chat-event": ChatEvent;
  /** The human-control switches changed (#568), also from the tray. */
  "control-changed": ControlState;
  /** A queued feedback message changed state, raw `{id, status}` (#206; see feedback/model.ts). */
  "feedback-outbox": unknown;
  /** "Quit" while background services run (#737): the window shows the choice. */
  "quit-requested": QuitRequest;
  /**
   * The app is about to quit (#1346): save what is typed, then answer with `quitSaved`. With
   * unsaved drafts (#1386) first `quitHold`, then `quitSaved` or `quitStay`.
   */
  "save-before-quit": null;
  /** A coding agent crossed a usage warning threshold (#759): the banner in the window. */
  "limit-warning": LimitWarning;
  /** A click on a notification left a target (#939): take it with `takeNotificationTarget`. */
  "notification-open": null;
  /** Files dropped on the window (the webview's own event): paths and the window position. */
  "tauri://drag-drop": FileDrop;
  /** Files dragged into the window (the webview's own event; feedback screenshots, #207). */
  "tauri://drag-enter": FileDrop;
  /** Files dragged over the window: where (the new-task dialog's drop target, #1838). */
  "tauri://drag-over": { readonly position: { readonly x: number; readonly y: number } };
  /** The drag left the window without a drop. */
  "tauri://drag-leave": unknown;
  /** One live step of an idea interview round (#2062), tagged with the sheet's round. */
  "interview-progress": { readonly round: number | null; readonly step: InterviewStep };
  /** One live step of a reply draft, tagged with the dialog's draft number. */
  "reply-progress": { readonly draft: number | null; readonly step: InterviewStep };
  /** How setting up the Claude Code token for worker machines goes (#1259). */
}

/** Files dropped on the window: their paths and where (physical pixels of the window). */
interface FileDrop {
  readonly paths: readonly string[];
  readonly position: { readonly x: number; readonly y: number };
}

type EventName = keyof EventPayloads;

/**
 * Invokes a command and reports a failure to the log (command name and error only, never the
 * arguments, which may carry a token), then rethrows it for the caller.
 */
async function call<T = void>(command: string, args?: CommandArgs): Promise<T> {
  // A change counts from when it was sent: the poll the core asks for starts before the answer.
  const sent = Date.now();
  try {
    const result = await (args === undefined ? invoke<T>(command) : invoke<T>(command, args));
    if (CHANGE_COMMANDS.has(command)) noteChange(sent);
    return result;
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/**
 * What a clicked notification is about (#939): one question's card, an issue or pull request on
 * its repository's page, "Fragen an mich", the worker machines in the settings, or the status page.
 */
export type NotifyTarget =
  | {
      readonly kind: "question" | "item";
      readonly account: string;
      readonly repo: string;
      readonly number: number;
    }
  | { readonly kind: "questions" | "hosts" | "status" | "storage" | "permissions" };

/** The target of the last clicked notification, once; `null` when there is none. */
export function takeNotificationTarget(): Promise<NotifyTarget | null> {
  return call<NotifyTarget | null>("take_notification_target");
}

/** Opens the current log file in the system viewer. */
export function openLog(): Promise<void> {
  return call("open_log");
}

/** Shows the log file in the file manager. */
export function revealLog(): Promise<void> {
  return call("reveal_log");
}

/** Back to the default window width; an open popover refits at the tray icon. */
export function resetWindowSize(): Promise<void> {
  return call("reset_window_size");
}

/** Whether the system reports an active screen reader or comparable assistive technology (#1385). */
export function assistiveTechActive(): Promise<boolean> {
  return call("assistive_tech_active");
}

/** Rating request of the store builds (#76): `available` only in the macOS and Windows store build. */
export interface RatingStatus {
  readonly available: boolean;
  /** "Don't ask again" was chosen; permanent, there is no way back. */
  readonly declined: boolean;
  /**
   * Store whose review page the About section may open (#712): only store builds with a
   * build-time store ID; `null` otherwise, and then there is no button.
   */
  readonly review_store?: ReviewStore | null;
}

type ReviewStore = "apple" | "microsoft";

/** Opens the app's review page in its store. Not an ask: nothing is counted. */
export function openStoreReview(): Promise<void> {
  return call("open_store_review");
}

/** Whether the UI is calm for a rating request (no onboarding or setup, no error bar). */
export function setUiCalm(calm: boolean): Promise<void> {
  return call("set_ui_calm", { calm });
}

export function ratingStatus(): Promise<RatingStatus> {
  return call<RatingStatus>("rating_status");
}

/** "Don't ask again": permanent, independent of the `rating_prompt` switch. */
export function ratingDecline(): Promise<void> {
  return call("rating_decline");
}

/** Tray popover (sized to its content, hides on blur) or detached app window. */
export type WindowMode = "popover" | "detached";

/** Current mode of the main window. */
export function getWindowMode(): Promise<WindowMode> {
  return call<WindowMode>("get_window_mode");
}

/** Turns the popover into a normal, resizable window at its remembered frame. */
export function detachWindow(): Promise<void> {
  return call("detach_window");
}

/** Closes the detached window and returns to the tray popover; the app keeps running. */
export function attachWindow(): Promise<void> {
  return call("attach_window");
}

/** The onboarding's own centred window (#617); its frame is not stored as the window frame. */
export function onboardingWindow(): Promise<void> {
  return call("onboarding_window");
}

/** Back to the tray after the onboarding, with the panel opened once below the icon (#617). */
export function finishOnboardingWindow(): Promise<void> {
  return call("finish_onboarding_window");
}

/** Texts of tray, system notifications and chat messages in the UI language (see i18n/native). */
export interface UiTexts {
  readonly menuOpen: string;
  readonly menuSync: string;
  readonly menuSettings: string;
  readonly menuQuit: string;
  readonly menuAppSettings: string;
  readonly tooltipWaiting: string;
  readonly tooltipUnseen: string;
  readonly toastQuestion: string;
  readonly toastSummary: string;
  readonly chatRepo: string;
  readonly chatDue: string;
  readonly chatOpen: string;
  readonly chatMore: string;
  readonly chatTestTitle: string;
  readonly chatDigest: string;
  readonly chatForwarded: string;
  readonly reminderTitle: string;
  /** Digits 0-9 of the language. */
  readonly digits: string;
  /** Standard macOS menu bar; `{app}` stands for the app name (#337). */
  readonly menuBar: MenuBarTexts;
  /** Tray items and notifications of the human control (#568, #735); English without it. */
  readonly control?: ControlTexts;
  /** Tray lines while background services run (#737). */
  readonly services: {
    readonly menuRunning: string;
    readonly menuRunningPaused: string;
    readonly menuStop: string;
  };
  /** System notification of a usage-limit warning (#759), `LimitTexts` in texts.rs. */
  readonly limits: {
    readonly title: string;
    readonly fiveHour: string;
    readonly week: string;
    readonly percent: string;
    readonly body: string;
    readonly paused: string;
    readonly age: string;
    readonly dateTime: string;
  };
}

/** `ControlTexts` in src-tauri/src/texts.rs; host-wait bodies use `{repo}`, `{number}`, `{host}`. */
interface ControlTexts {
  readonly menuPause: string;
  readonly menuResume: string;
  /** Word the tray tooltip adds while all automation is halted (#1333). */
  readonly tooltipPaused: string;
  readonly alertQuestion: string;
  readonly alertStalled: string;
  readonly alertMergeFailed: string;
  readonly alertHostWait: string;
  readonly alertWaitEscalated: string;
  readonly alertHostWaitMissing: string;
  readonly alertHostWaitOffline: string;
  /** Body when the offline machine's cause is known (#2538), with `{cause}` one of the sentences below. */
  readonly alertHostWaitCause: string;
  readonly causeNameUnresolved: string;
  readonly causeNoAnswer: string;
  readonly causeSshClosed: string;
  readonly causeLoginRefused: string;
  readonly causeHostKeyChanged: string;
  readonly causeSatelliteFailed: string;
  /** Body when the matching machine answers but its disk is nearly full (#1643). */
  readonly alertHostWaitDisk: string;
  /** Body when the matching machine's build budget has no room for the issue's build (#1804). */
  readonly alertHostWaitBuild: string;
  /** Body when no machine has the command a `tool:` label asks for; points to checkout files. */
  readonly alertHostWaitTool: string;
  readonly alertHostWaitOs: string;
  readonly alertHostWaitAgent: string;
  /** Body of a merge the forge refused the access for, the one merge cause that notifies. */
  readonly alertMergeAuth: string;
  /** Bodies of a merge a repository setting refuses (#942); `{login}`, `{branch}`, `{checks}`,
   * `{approvals}`, `{required}` besides `{repo}`, `{number}`. */
  readonly alertBlockAllowlist: string;
  readonly alertBlockCheckMissing: string;
  readonly alertBlockCheckNotRun: string;
  readonly alertBlockApprovals: string;
  /** Merge held for the repository's promises (#2349); `{checks}` names them. */
  readonly alertBlockPromise: string;
  readonly alertBlockUnknown: string;
  /** Unusable orchestration.json; `{path}`, and `{line}`, `{column}` in the positioned body. */
  readonly alertConfigInvalid: string;
  readonly alertConfigInvalidBody: string;
  readonly alertConfigInvalidAt: string;
  /** A configured checkout file's source is missing on this computer; `{repo}`, `{files}`. */
  readonly alertCheckoutMissing: string;
  readonly alertCheckoutMissingBody: string;
  /** Question body (#939): `{repo}`, `{number}`, `{question}`; without the text yet `…Waiting`. */
  readonly alertQuestionBody: string;
  readonly alertQuestionWaiting: string;
  /** Body of an issue stuck after every retry; `{repo}`, `{number}`. */
  readonly alertStalledBody: string;
  /** Body with nothing more specific to say; `{repo}`, `{number}`. */
  readonly alertItem: string;
  /** Added when one notification stands for several alike ones; `{count}`. */
  readonly alertMore: string;
  /** Machine fault (#982): titles on this computer by kind and on another machine (`{host}`), and the bodies. */
  readonly alertMachineAgent: string;
  readonly alertMachineLogin: string;
  readonly alertMachineStart: string;
  readonly alertMachineRemote: string;
  readonly alertMachineAgentBody: string;
  readonly alertMachineLoginBody: string;
  readonly alertMachineStartBody: string;
  readonly alertMachineRemoteBody: string;
  /** A worker machine without its copy of a repository (#965): `{host}`, `{repo}`. */
  readonly alertMachineCheckoutBody: string;
  /** The same, when git on this computer could not reach the forge (#2068): `{host}`, `{repo}`. */
  readonly alertMachineLocalGitBody: string;
  /** A worker machine Gitoodo could not update by itself (#1181): `{host}`, `{reason}`. */
  readonly alertMachineOutdatedBody: string;
  /** A worker machine no Gitoodo build exists for (#1181): `{host}`. */
  readonly alertMachineNoBuildBody: string;
  /** What failed in an automatic update, by reason (#1181). */
  readonly alertUpdateReasons: Readonly<Record<string, string>>;
}

/** Titles of the standard macOS menus and their built-in items. */
interface MenuBarTexts {
  readonly file: string;
  readonly edit: string;
  readonly view: string;
  readonly window: string;
  readonly about: string;
  readonly services: string;
  readonly hide: string;
  readonly hideOthers: string;
  readonly quit: string;
  readonly undo: string;
  readonly redo: string;
  readonly cut: string;
  readonly copy: string;
  readonly paste: string;
  readonly selectAll: string;
  readonly fullscreen: string;
  readonly minimize: string;
  readonly zoom: string;
  readonly closeWindow: string;
}

/** Hands the native texts to Rust, which relabels the tray right away. */
export function setUiTexts(texts: UiTexts): Promise<void> {
  return call("set_ui_texts", { texts });
}

/** Counts as the tray shows them; call when the window opens, then follow `counts`. */
export function getCounts(): Promise<Counts> {
  return call<Counts>("get_counts");
}

/** Tells the app the "needs you" number the window shows (header pill, sidebar badge), so the
 * tray title and the Dock badge show the same one (docs/counters.md). */
export function setNeedsYou(count: number): Promise<void> {
  return call<undefined>("set_needs_you", { count: Math.max(0, Math.round(count)) });
}

/** Unseen items as the tray counts them; call when the window opens, then follow `unseen`. */
export function getUnseen(): Promise<Unseen> {
  return call<Unseen>("get_unseen");
}

/** Records items as seen; the core looks up their activity time itself. */
export function markSeen(account: string, keys: readonly string[]): Promise<void> {
  return call("mark_seen", { account, keys });
}

/**
 * Hides a question from the list and the counters until `untilUnixSeconds`; it returns by itself
 * then. New activity on the issue does not wake it early. Persisted locally, never sent anywhere.
 */
export function snoozeQuestion(
  account: string,
  key: string,
  untilUnixSeconds: number,
): Promise<void> {
  return call("snooze_question", { account, key, until: untilUnixSeconds });
}

/** Brings a snoozed question back at once. */
export function unsnoozeQuestion(account: string, key: string): Promise<void> {
  return call("unsnooze_question", { account, key });
}

export function getSnapshots(): Promise<SnapshotEvent[]> {
  return call<SnapshotEvent[]>("get_snapshots");
}

/** The window's last view from the state folder (#940), unchecked (`parseStartView`); `null` without one. */
export function loadStartView(): Promise<unknown> {
  return call<unknown>("load_start_view");
}

/** Stores the window's view for the next start (#940); the core drops anything secret-looking. */
export function saveStartView(view: object): Promise<void> {
  return call("save_start_view", { view });
}

/** The window's start stages in ms since the page began loading (#940), as one log event. */
export interface StartTimings {
  readonly firstContentMs: number | null;
  readonly sidebarMs: number | null;
  readonly allLoadedMs: number | null;
  readonly accounts: number;
  readonly repos: number;
  readonly fromEarlier: boolean;
}

export function logStartTimings(timings: StartTimings): Promise<void> {
  return call("log_start_timings", { timings });
}

/** The classifier's read model (#305); starts the classifier once when it is not reachable. */
export function orchestratorReadModel(): Promise<ReadModel> {
  return call<ReadModel>("orchestrator_read_model");
}

/** How far the classifier's running poll is; `null` without a classifier that tells it. */
export function classifierPassProgress(): Promise<PassProgress | null> {
  return call<PassProgress | null>("classifier_pass");
}

/** The start-up errors so far, for a window that loaded after their events (#1218). */
export function getStartupErrors(): Promise<CmdError[]> {
  return call<CmdError[]>("get_startup_errors");
}

/** The steps of the running polls so far, for a window that opened after their events. */
export function getRepoProgress(): Promise<RepoProgressEvent[]> {
  return call<RepoProgressEvent[]>("get_repo_progress");
}

/** The human-control switches (#568): global pause, held and vetoed pull requests. */
export function controlGet(): Promise<ControlState> {
  return call<ControlState>("control_get");
}

/** Pauses (`true`) or resumes all automation; answers with the new switches. */
export function controlSetPaused(paused: boolean): Promise<ControlState> {
  return call<ControlState>("control_set_paused", { paused });
}

/** Holds, vetoes or releases (`open`) the merge of one pull request. */
export function controlSetMergeGate(
  accountId: string,
  repo: string,
  number: number,
  gate: MergeGate,
): Promise<ControlState> {
  return call<ControlState>("control_set_merge_gate", { accountId, repo, number, gate });
}

/** Triage's line on the status page: on or off, last issue, what waits, a fault that holds. */
export function triageStatus(): Promise<StepStatus> {
  return call<StepStatus>("triage_status");
}

/** The dispatcher's last cleanup round (#771): leftovers and the disk guard's reading. */
export function hygieneStatus(): Promise<HygieneStatus> {
  return call<HygieneStatus>("hygiene_status");
}

/**
 * Queues a decision about a leftover (`discard`, `backup`), or `reconcile`: clean up now (`id`
 * and `host` empty). The dispatcher works it off within seconds.
 */
export function hygieneRequest(action: HygieneAction, id = "", host = ""): Promise<void> {
  return call("hygiene_request", { id, host, action });
}

/** Settings → Storage (#971): what Gitoodo's runs hold per agent and what was cleaned last. */
export function storageOverview(): Promise<StorageOverview> {
  return call<StorageOverview>("storage_overview");
}

/**
 * Settings › Storage: the user confirmed a suggestion; the dispatcher carries it out. `days`:
 * for agent history, the age bands picked (lower bounds in days).
 */
export function autocleanAct(id: string, days: readonly number[] = []): Promise<void> {
  return call("autoclean_act", { id, days });
}

/** Settings › Storage: whether finished worktrees go by themselves. */
export function autocleanSafeWorktrees(): Promise<boolean> {
  return call<boolean>("autoclean_safe_worktrees");
}

/** Settings › Storage: switches the removal of finished worktrees on or off. */
export function autocleanSetSafeWorktrees(on: boolean): Promise<void> {
  return call("autoclean_set_safe_worktrees", { on });
}

/**
 * Settings › Storage: whether the build output of the user's repositories goes by itself when
 * space is short (off by default, #1804).
 */
export function autocleanRepoBuildWhenShort(): Promise<boolean> {
  return call<boolean>("autoclean_repo_build_when_short");
}

/** Settings › Storage: switches the removal of the repositories' build output when space is short. */
export function autocleanSetRepoBuildWhenShort(on: boolean): Promise<void> {
  return call("autoclean_set_repo_build_when_short", { on });
}

/** Settings › Storage: shows a suggested folder in the file manager. */
export function autocleanReveal(id: string): Promise<void> {
  return call("autoclean_reveal", { id });
}

/** The newest forge writes of the orchestrator, newest first (at most 500). */
export function activityForgeWrites(max?: number): Promise<ForgeWrite[]> {
  return call<ForgeWrite[]>("activity_forge_writes", max === undefined ? {} : { max });
}

/** Tracked files of a repository's working copy (#432); empty without one, no network. */
export function repoFiles(
  repo: string,
): Promise<{ readonly root: string; readonly files: readonly string[] }> {
  return call("repo_files", { repo });
}

/** Release planning view (#310): per repo with planning on, the items of the next release. */
export function releaseStatus(repo?: string): Promise<ReleaseReport> {
  return call<ReleaseReport>("release_status", repo === undefined ? {} : { repo });
}

/**
 * Sets which release the autopilot of `repo` starts new workers on (#1442); resolves with the
 * stored choice. Triage, the resolver and running work are not affected.
 */
export function setReleaseFocus(
  account: string,
  repo: string,
  focus: ReleaseFocusChoice,
): Promise<ReleaseFocusChoice> {
  return call<ReleaseFocusChoice>("set_release_focus", { account, repo, focus });
}

/** Lets exactly `numbers` start without a release while the release focus holds. */
export function releaseFocusAdmit(
  account: string,
  repo: string,
  numbers: readonly number[],
): Promise<void> {
  return call<undefined>("release_focus_admit", { account, repo, numbers });
}

/**
 * Sets whether the autopilot of `repo` may take ready issues in no release while nothing in its
 * release focus can start (off by default); resolves with the stored value.
 */
export function setReleaseFocusOverflow(
  account: string,
  repo: string,
  allowed: boolean,
): Promise<boolean> {
  return call<boolean>("set_release_focus_overflow", { account, repo, allowed });
}

/**
 * Starts the orchestrator chat (#309), replacing a running one; `resume` continues a session and
 * `scope` narrows what it looks at (#339).
 */
export function orchestratorChatStart(
  resume: string | null,
  scope: ChatScope,
): Promise<ModelFallback | null> {
  return call<ModelFallback | null>(
    "orchestrator_chat_start",
    resume === null ? { scope } : { resume, scope },
  );
}

/** One user message to the running orchestrator chat; the answer arrives as chat events. */
export function orchestratorChatSend(text: string): Promise<void> {
  return call("orchestrator_chat_send", { text });
}

/** Stops the orchestrator chat; a no-op when none runs. */
export function orchestratorChatStop(): Promise<void> {
  return call("orchestrator_chat_stop");
}

/** The forge change the chat proposed in tool call `id` (#340), with a read-only preview. */
export function orchestratorChatProposal(id: string): Promise<ProposalView> {
  return call("orchestrator_chat_proposal", { id });
}

/** The human's OK: applies proposal `id` at most once and returns its final state. */
export function orchestratorChatProposalApply(id: string): Promise<ProposalState> {
  return call("orchestrator_chat_proposal_apply", { id });
}

/** Discards proposal `id`; nothing is written. */
export function orchestratorChatProposalDiscard(id: string): Promise<void> {
  return call("orchestrator_chat_proposal_discard", { id });
}

/** Running dispatcher workers (#306); never fails, `offline` while no dispatcher runs. */
export function dispatcherWorkers(): Promise<DispatcherWorkers> {
  return call<DispatcherWorkers>("dispatcher_workers");
}

/** Parks the worker of `issue` (worker key): ends without restart, keeps its lease. Rejects with a `steering` error (#352). */
export function parkWorker(issue: string): Promise<Steered> {
  return call<Steered>("park_worker", { issue });
}

/** Stops the worker for good: no restart, lease released, issue flagged for a human (#352). */
export function stopWorker(issue: string): Promise<Steered> {
  return call<Steered>("stop_worker", { issue });
}

/** One issue picked on the orphan list (#337). */
export interface OrphanRef {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
}

/**
 * What happened to one picked orphan: `reset` (back in the queue), `unchanged` (already moved on
 * or closed), `running` (a worker runs for it after all, left alone) or `failed`.
 */
export interface OrphanResult extends OrphanRef {
  readonly outcome: "reset" | "unchanged" | "running" | "failed";
}

/**
 * Puts orphaned issues back into the queue (#337): each is read fresh in the core, an issue the
 * dispatcher runs a worker for is left alone, otherwise "in progress" goes and "ready" comes.
 * One failing issue never stops the others.
 */
export function resetOrphans(items: readonly OrphanRef[]): Promise<readonly OrphanResult[]> {
  return call<readonly OrphanResult[]>("reset_orphans", { items });
}

/**
 * Sends an instruction into the worker's terminal (#883): one line, then Enter, without taking the
 * session over and without touching the forge. Rejects with a `steering` error: `half_typed` while
 * a human left unsent text in the worker's input line, `invalid_instruction` for an empty or too
 * long text.
 */
export function instructWorker(issue: string, text: string): Promise<Steered> {
  return call<Steered>("instruct_worker", { issue, text });
}

/** Pauses the worker softly (#884): the agent finishes its step, then waits. */
export function holdWorker(issue: string): Promise<Steered> {
  return call<Steered>("hold_worker", { issue });
}

/** Ends a soft pause (#884): the agent carries on where it paused. */
export function unholdWorker(issue: string): Promise<Steered> {
  return call<Steered>("unhold_worker", { issue });
}

/** Cancels the worker (#884): the session ends, the issue goes back into the queue. */
export function cancelWorker(issue: string): Promise<Steered> {
  return call<Steered>("cancel_worker", { issue });
}

/** Restarts the worker in its worktree (#352). */
export function restartWorker(issue: string): Promise<Steered> {
  return call<Steered>("restart_worker", { issue });
}

/** Moves an issue up the queue by adding the boost label (#352). */
export function boostIssue(
  account: string,
  repo: string,
  number: number,
  kind: IssueKind = "issue",
): Promise<Steered> {
  return call<Steered>("boost_issue", { account, repo, number, kind });
}

/**
 * Approves an issue that waits for an approval no question asks for yet (#1677): sets the repo's
 * `ready` label, the same yes as setting it by hand on the forge.
 */
export function approveIssue(account: string, repo: string, number: number): Promise<Steered> {
  return call<Steered>("approve_issue", { account, repo, number });
}

/** Takes the boost label off an issue again (#352). */
export function unboostIssue(
  account: string,
  repo: string,
  number: number,
  kind: IssueKind = "issue",
): Promise<Steered> {
  return call<Steered>("unboost_issue", { account, repo, number, kind });
}

/** Pauses an active repo: nothing new is dispatched (#352). */
export function pauseRepo(account: string, repo: string): Promise<Steered> {
  return call<Steered>("pause_repo", { account, repo });
}

/** Resumes a paused repo (#352). */
export function resumeRepo(account: string, repo: string): Promise<Steered> {
  return call<Steered>("resume_repo", { account, repo });
}

/** One repo of the removal dialog: account id and `owner/repo`. */
export interface RepoTarget {
  readonly account: string;
  readonly repo: string;
}

/** What removing one repo from Gitoodo would affect. */
export interface RemovePreview extends RepoTarget {
  /** Orchestration rule; `null` for a repo that is only observed. */
  readonly rule: RepoState | null;
  /** Leases on its issues: work that is running or parked. */
  readonly running: number;
  /** Gitoodo's own worktrees of it on this machine. */
  readonly worktrees: number;
  /** Its working copy on this machine (`~/…`); `own` for the user's checkout, not Gitoodo's clone. */
  readonly copy: { readonly path: string; readonly own: boolean } | null;
  readonly worker_account: boolean;
}

type LeaseRelease =
  | { readonly by: "released"; readonly count: number }
  | { readonly by: "dispatcher" }
  | { readonly by: "failed" };

interface WorktreeCleanup {
  readonly removed: number;
  readonly kept_unsaved: number;
  readonly kept_busy: number;
  readonly errors: readonly string[];
}

export interface RemoveOutcome {
  readonly removed: readonly (RepoTarget & {
    readonly leases: LeaseRelease;
    readonly worktrees: WorktreeCleanup | null;
  })[];
  /** Hands the removal to {@link undoRepoRemoval}; `null` when nothing can be undone. */
  readonly undo: string | null;
  /** Hands the working copies to {@link removeLocalFiles}; `null` when the files stay. */
  readonly local: string | null;
}

/** How the local files of one removed repo went (`path` as shown, `~/…`). */
type LocalFiles =
  | { readonly by: "trashed"; readonly path: string }
  | { readonly by: "nothing" }
  | { readonly by: "kept_worktrees"; readonly path: string }
  | { readonly by: "kept_unsafe"; readonly path: string }
  | { readonly by: "failed"; readonly path: string };

export interface LocalResult extends RepoTarget {
  readonly files: LocalFiles;
}

export type MissingRight =
  | { readonly kind: "scope"; readonly scope: string }
  | { readonly kind: "role"; readonly role: string };

export type Restore = "never" | "github_ninety_days" | "gitlab_delayed";

interface DeleteCheck {
  readonly full_name: string;
  readonly login: string;
  readonly missing: readonly MissingRight[];
  readonly scope_unknown: boolean;
  readonly scope: string;
  readonly restore: Restore;
  readonly not_found: boolean;
}

export interface DeleteCheckResult extends RepoTarget {
  readonly forge: ForgeKind | null;
  readonly check: DeleteCheck | null;
  /** Error kind when the forge could not be asked. */
  readonly error: string | null;
  readonly worker_account: boolean;
}

export type DeleteOutcome =
  | { readonly result: "deleted"; readonly pending: boolean }
  | { readonly result: "not_confirmed" }
  | { readonly result: "missing_scope"; readonly scope: string }
  | { readonly result: "missing_role"; readonly role: string }
  | { readonly result: "not_found" }
  | { readonly result: "token_rejected" }
  | { readonly result: "worker_account" }
  | { readonly result: "failed"; readonly category: string };

export interface DeleteResult extends RepoTarget {
  readonly outcome: DeleteOutcome;
}

/** What removing `targets` from Gitoodo would affect. Read only. */
export function repoRemovePreview(targets: readonly RepoTarget[]): Promise<RemovePreview[]> {
  return call<RemovePreview[]>("repo_remove_preview", { targets });
}

/** Removes `targets` from Gitoodo (lists, orchestration, notifications); the forge is untouched. */
export function removeRepos(
  targets: readonly RepoTarget[],
  cleanWorktrees: boolean,
): Promise<RemoveOutcome> {
  return call<RemoveOutcome>("remove_repos", { targets, cleanWorktrees });
}

/** Undoes a removal; `false` when that is no longer possible. */
export function undoRepoRemoval(id: string): Promise<boolean> {
  return call<boolean>("undo_repo_removal", { id });
}

/** Whether the connected accounts may delete `targets` on their forges. Read only. */
export function checkRepoDelete(targets: readonly RepoTarget[]): Promise<DeleteCheckResult[]> {
  return call<DeleteCheckResult[]>("check_repo_delete", { targets });
}

/** Deletes `targets` on their forges for good; `typed` is checked again in the core. */
export function deleteReposOnForge(
  targets: readonly RepoTarget[],
  typed: string,
): Promise<DeleteResult[]> {
  return call<DeleteResult[]>("delete_repos_on_forge", { targets, typed });
}

/**
 * Puts the working copies of removal `id` in the trash (with Gitoodo's caches of them), except
 * those of `keep`: repos whose delete on the forge failed keep their files.
 */
export function removeLocalFiles(id: string, keep: readonly RepoTarget[]): Promise<LocalResult[]> {
  return call<LocalResult[]>("remove_local_files", { id, keep });
}

/** Agent usage and worker counts for the status bar (#307); never fails, `offline` without a dispatcher. */
export function dispatcherStatus(): Promise<DispatcherStatusReply> {
  return call<DispatcherStatusReply>("dispatcher_status");
}

/**
 * "Resume now" for an agent paused at its usage limit: the dispatcher checks the agent's usage
 * again at once and answers with its status after that check; never fails, like `dispatcherStatus`.
 */
export function dispatcherRecheck(agent: AgentKind): Promise<DispatcherStatusReply> {
  return call<DispatcherStatusReply>("dispatcher_recheck", { agent });
}

/**
 * "Check the machines again" for an issue that waits for a command: the dispatcher forgets the
 * workers' hand-backs of missing commands and probes the machines anew. Fails without a running
 * dispatcher.
 */
export function dispatcherRecheckTools(): Promise<void> {
  return call<undefined>("dispatcher_recheck_tools");
}

/**
 * Whether the window should open the usage popover now (#759): once, when it gains focus soon
 * after a usage-limit notification, i.e. the user clicked that notification.
 */
export function limitOpenPending(): Promise<boolean> {
  return call<boolean>("limit_open_pending");
}

/** How a view attaches: read-only unless `interactive`; `preview` batches the output for tiles. */
export interface AttachOptions {
  readonly interactive?: boolean;
  readonly preview?: boolean;
  /** A full view the worker's terminal follows in size while it only watches (#869). */
  readonly sizing?: boolean;
}

/**
 * Attaches to the worker of `issue` (`account/owner/name#n`): the backlog, then live output,
 * arrives at `onEvent`, redacted. Resolves to the session id for input, resize, mode and detach.
 */
export function dispatcherAttach(
  issue: string,
  onEvent: (event: TerminalEvent) => void,
  options: AttachOptions = {},
): Promise<number> {
  return invokeStream<number, TerminalEvent>(
    "dispatcher_attach",
    {
      issue,
      interactive: options.interactive ?? false,
      preview: options.preview ?? false,
      sizing: options.sizing ?? false,
    },
    "onEvent",
    onEvent,
  ).catch((err: unknown) => {
    reportInvokeError("dispatcher_attach", err);
    throw err;
  });
}

/** Keystrokes for the attached worker. */
export function dispatcherInput(session: number, data: string): Promise<void> {
  return call("dispatcher_input", { session, data });
}

/**
 * A file pasted into the terminal (an image, base64): the worker's machine keeps it and pastes its
 * path into the agent's prompt. `false` when it was not sent.
 */
export function dispatcherPasteFile(session: number, name: string, data: string): Promise<boolean> {
  return call("dispatcher_paste_file", { session, name, data });
}

/** Files dropped on the terminal, as paths on this computer: the agent gets the paths. */
export function dispatcherPastePaths(session: number, paths: readonly string[]): Promise<boolean> {
  return call("dispatcher_paste_paths", { session, paths });
}

/** The terminal view's size in cells; the worker's terminal follows it. */
export function dispatcherResize(session: number, cols: number, rows: number): Promise<void> {
  return call("dispatcher_resize", { session, cols, rows });
}

/** Switches a session between watching and typing; `false` once the session is gone. */
export function dispatcherInteractive(session: number, interactive: boolean): Promise<boolean> {
  return call<boolean>("dispatcher_interactive", { session, interactive });
}

/** Leaves the terminal; the worker keeps running. */
export function dispatcherDetach(session: number): Promise<void> {
  return call("dispatcher_detach", { session });
}

/** Sync state per account and overall; call when the window opens, then follow the events. */
export function getSyncState(): Promise<SyncState> {
  return call<SyncState>("get_sync_state");
}

export function listAccounts(): Promise<AccountConfig[]> {
  return call<AccountConfig[]>("list_accounts");
}

/** Who the agents' questions of each account go to (#1511). */
export function askToList(): Promise<AskTo[]> {
  return call<AskTo[]>("ask_to_list");
}

/** Sends the agents' questions of `accountId` to `login`; `null` returns to the account's own. */
export function setAskTo(accountId: string, login: string | null): Promise<AskTo[]> {
  return call<AskTo[]>("set_ask_to", { accountId, login });
}

export function syncNow(): Promise<void> {
  return call("sync_now");
}

/** The classifier's poll clock for the next sync; `null` without an answering classifier. */
export function classifierPollTimes(): Promise<PollTimes | null> {
  return call<PollTimes | null>("classifier_poll_times");
}

/** Asks the running classifier to read every repo again now (a failed repo's retry). */
export function classifierPollNow(): Promise<void> {
  return call("classifier_poll_now");
}

export function openUrl(url: string): Promise<void> {
  return call("open_url", { url });
}

/** One screenshot as the core's `feedback::Attachment` holds it: app-made name, type, Base64. */
export interface RelayAttachment {
  readonly name: string;
  readonly type: string;
  readonly data: string;
}

/** One feedback message as the core's `feedback::Message` reads it (snake_case on the wire). */
export interface RelayMessage {
  readonly id: string;
  readonly category: string | null;
  readonly message: string;
  readonly email: string | null;
  readonly anonymous: boolean;
  readonly app_version: string;
  readonly attachments: readonly RelayAttachment[];
}

/** Sends feedback through the relay or queues it in the outbox (#206); the core owns the network. */
export function feedbackSubmit(
  relayUrl: string,
  sender: string,
  message: RelayMessage,
): Promise<unknown> {
  return call<unknown>("feedback_submit", { relayUrl, sender, message });
}

/** Where a message stands now (`null` when the app does not know the id any more). */
export function feedbackStatus(id: string): Promise<unknown> {
  return call<unknown>("feedback_status", { id });
}

/** Cleans a picked or pasted image (Base64) of metadata (#207); raw `{kind, …}`, see feedback/model.ts. */
export function feedbackAttachImage(data: string): Promise<unknown> {
  return call<unknown>("feedback_attach_image", { data });
}

/** Whether this system offers "Take screenshot" (#1857). */
export function screenshotSupported(): Promise<boolean> {
  return call<boolean>("screenshot_supported");
}

/** Lets the person pick an area or window (#1857); raw `{kind, data?}`, see ui/annotate/capture.ts. */
export function screenshotCapture(): Promise<unknown> {
  return call<unknown>("screenshot_capture");
}

/** Reads and cleans an image file dropped on the window (#207); raw `{kind, …}`. */
export function feedbackAttachFile(path: string): Promise<unknown> {
  return call<unknown>("feedback_attach_file", { path });
}

/** A dropped path as the core describes it (`task_drop::DroppedFile`, #1838). */
export interface DroppedFile {
  readonly name: string;
  readonly size: number;
  /** False for a folder, a vanished file or a path that was not dropped. */
  readonly file: boolean;
}

/** What dropped `paths` are (#1838): name, size, whether a file; only the last drop's count. */
export function droppedFiles(paths: readonly string[]): Promise<readonly DroppedFile[]> {
  return call<readonly DroppedFile[]>("dropped_files", { paths });
}

/** The content of a dropped file in base64, `null` when the core does not take it (#1838). */
export function droppedFileRead(path: string): Promise<string | null> {
  return call<string | null>("dropped_file_read", { path });
}

/** The screenshots of a message still waiting in the outbox (#207); raw list. */
export function feedbackPendingAttachments(id: string): Promise<unknown> {
  return call<unknown>("feedback_pending_attachments", { id });
}

/** Shows the visible "Hilfe & Feedback" entries in the native macOS Help menu (#212). */
export function setHelpMenu(menu: NativeHelpMenu): Promise<void> {
  return call("set_help_menu", { menu });
}

/** Restarts the app cleanly (help menu, #203). */
export function restartApp(): Promise<void> {
  return call("restart_app");
}

export function getWorkerModelRules(): Promise<WorkerModelTable> {
  return call("get_worker_model_rules");
}

export function getSettings(): Promise<Settings> {
  return call<Settings>("get_settings");
}

/** Factory settings; "Restore defaults" takes the fields of one page from them (#337). */
export function defaultSettings(): Promise<Settings> {
  return call<Settings>("default_settings");
}

/** Saves everything except accounts (the core ignores them); returns the normalized settings. */
export function saveSettings(settings: Settings): Promise<Settings> {
  return call<Settings>("save_settings", { settings }).then((saved) => {
    for (const listener of savedListeners) listener(saved);
    return saved;
  });
}

type SettingsSaved = (saved: Settings) => void;

const savedListeners = new Set<SettingsSaved>();

/**
 * Calls `listener` with the normalized settings after every successful save, wherever it was
 * made, so views that show a setting (the app mode in the header and tabs, #1371) follow it
 * at once. Returns the unsubscribe.
 */
export function onSettingsSaved(listener: SettingsSaved): () => void {
  savedListeners.add(listener);
  return () => {
    savedListeners.delete(listener);
  };
}

/** Saved filter/sort choice of all list views (defaults for views never saved). */
export async function loadListPrefs(): Promise<AllListPrefs> {
  return listPrefsFromSettings(await getSettings());
}

/** Saves the choice of one view; reads the current settings first so nothing else changes. */
export async function saveListPrefs(view: ListViewId, prefs: ListPrefs): Promise<AllListPrefs> {
  const saved = await saveSettings(withListPrefs(await getSettings(), view, prefs));
  return listPrefsFromSettings(saved);
}

export function setAutostart(enabled: boolean): Promise<void> {
  return call("set_autostart", { enabled });
}

/** `null` or blank turns the global shortcut off. */
export function setShortcut(accelerator: string | null): Promise<void> {
  return call("set_shortcut", { accelerator });
}

/** Releases the global shortcut while the settings record a new one. */
export function suspendShortcut(): Promise<void> {
  return call("suspend_shortcut");
}

/** Registers the suspended global shortcut again; `shortcut_conflict` when it was taken meanwhile. */
export function resumeShortcut(): Promise<void> {
  return call("resume_shortcut");
}

export function suggestedShortcut(): Promise<string> {
  return call<string>("suggested_shortcut");
}

/**
 * Resolves a host typed without scheme: https first, http when https is unreachable. An explicit
 * `http://`/`https://` stays unchanged. Rejects with `forge_unreachable` when nothing answers.
 */
export function resolveBaseUrl(baseUrl: string): Promise<string> {
  return call<string>("resolve_base_url", { baseUrl });
}

/**
 * Checks a token against the forge without storing it. The caller passes the token once and
 * must not keep it; it is never returned.
 */
export function checkToken(kind: ForgeKind, baseUrl: string, token: string): Promise<TokenCheck> {
  return call<TokenCheck>("check_token", { kind, baseUrl, token });
}

/** Checks the token, stores it in the OS keychain and the account (without token) in settings. */
export function addAccount(
  kind: ForgeKind,
  label: string | null,
  baseUrl: string,
  token: string,
): Promise<AddedAccount> {
  return call<AddedAccount>("add_account", { kind, label, baseUrl, token });
}

/** Deletes the keychain entry, then the account. */
export function removeAccount(id: string): Promise<void> {
  return call("remove_account", { id });
}

/**
 * Replaces the stored token of an account after checking it; the account stays as it is.
 * The core stores only a token of the account's own user that the sync can run with; one that
 * lacks scopes for answering or working waits for `acceptMissing`. Every state but `saved`, and
 * every failure, leaves the old token in place.
 */
export function replaceToken(
  id: string,
  token: string,
  acceptMissing: boolean,
): Promise<Replacement> {
  return call<Replacement>("replace_token", { id, token, acceptMissing });
}

/** Full names of the repos the account can see, sorted. */
export function listRepos(id: string): Promise<string[]> {
  return call<string[]>("list_repos", { id });
}

/**
 * Lists the repos of every account again; changes arrive as `repo-list` events too.
 * Without `force` (window focus) only accounts listed more than a minute ago ask the forge.
 */
export function refreshRepoLists(force: boolean): Promise<RepoListEvent[]> {
  return call<RepoListEvent[]>("refresh_repo_lists", { force });
}

/** Native save dialog for a settings export; `null` when cancelled. Texts come translated. */
export function chooseSettingsExportFile(
  title: string,
  filter: string,
  fileName: string,
): Promise<string | null> {
  return call<string | null>("choose_settings_export_file", { title, filter, fileName });
}

/** Native open dialog for a settings file; `null` when cancelled. */
export function chooseSettingsImportFile(title: string, filter: string): Promise<string | null> {
  return call<string | null>("choose_settings_import_file", { title, filter });
}

/** Writes the settings (without tokens) to `path`. */
export function exportSettings(path: string): Promise<void> {
  return call("export_settings", { path });
}

/** Checks a settings file and tells what loading it would change; nothing is written. */
export function previewSettingsImport(path: string): Promise<ImportPreview> {
  return call<ImportPreview>("preview_settings_import", { path });
}

/** Replaces the settings with the file; the previous ones are backed up first. */
export function importSettings(path: string): Promise<ImportResult> {
  return call<ImportResult>("import_settings", { path });
}

/** When the automatic backup was written (Unix ms), `null` when there is none. */
export function settingsBackupTime(): Promise<number | null> {
  return call<number | null>("settings_backup_time");
}

/** Puts the automatically backed up settings back. */
export function restoreSettingsBackup(): Promise<ImportResult> {
  return call<ImportResult>("restore_settings_backup");
}

/** Accounts whose token lacks permissions, as last checked by the core. */
export function getPermissions(): Promise<AccountPermissions[]> {
  return call<AccountPermissions[]>("get_permissions");
}

/** Checks every account's token again in the background; the result comes as `permissions-changed`. */
export function recheckPermissions(): Promise<void> {
  return call("recheck_permissions");
}

/** Ids of the accounts that have no token in the keychain. */
export function accountsNeedingToken(): Promise<string[]> {
  return call<string[]>("accounts_needing_token");
}

/** Reads the token once with the system prompt allowed; the core then syncs the account again. */
export function unlockKeychain(id: string): Promise<TokenState> {
  return call<TokenState>("unlock_keychain", { id });
}

/** `ForgeReach` in src-tauri/src/accounts.rs: one account in the system check; never a token. */
export interface ForgeReach {
  readonly account: string;
  readonly label: string;
  readonly kind: ForgeKind;
  /** What the app's silent token read found. */
  readonly token: TokenState;
  /** `ok` or the forge error category (`unreachable`, `unauthorized`, `timeout`, …); `null` without a token. */
  readonly reach: string | null;
}

/** System check (`/doctor`): per account, the silent token read and one request to the forge. */
export function doctorForges(): Promise<readonly ForgeReach[]> {
  return call<readonly ForgeReach[]>("doctor_forges");
}

/** Result of the folder panel: the resolved skills folder, a wrong pick, or a cancel. */
export type FolderChoice =
  | { readonly status: "chosen"; readonly path: string }
  | { readonly status: "wrong" }
  | { readonly status: "cancelled" };

/** The question-format section for an `AGENTS.md` (Codex and other agents); the UI copies it. */
export function agentsMdSection(): Promise<string> {
  return call<string>("agents_md_section");
}

/** System settings pages a hint can lead to. */
export type SettingsPane =
  "notifications" | "login_items" | "local_network" | "full_disk_access" | "accessibility";

/** Access of an individual macOS process, from the read-only Full Disk Access probe. */
export type FullDiskAccess = "granted" | "missing" | "unknown";

export interface FullDiskStatus {
  readonly supported: boolean;
  readonly app: FullDiskAccess | null;
  readonly classifier: FullDiskAccess | null;
  readonly dispatcher: FullDiskAccess | null;
  readonly needed: boolean;
}

/** Reads the app and service status without triggering a system permission prompt. */
export function fullDiskAccessStatus(): Promise<FullDiskStatus> {
  return call<FullDiskStatus>("full_disk_access_status");
}

/** Build type and platform; `store` is the sandboxed store build. */
export interface BuildInfo {
  readonly store: boolean;
  readonly os: "macos" | "windows" | "other";
}

export function buildVariant(): Promise<BuildInfo> {
  return call<BuildInfo>("build_variant");
}

/** Result of the update check of direct builds (the network call lives in Rust). */
export type UpdateOutcome =
  | { readonly kind: "upToDate" }
  | { readonly kind: "available"; readonly version: string; readonly url: string }
  | { readonly kind: "offline" }
  | { readonly kind: "failed" };

/** Compares the running version with the latest release; only exists in direct builds. */
export function checkForUpdates(): Promise<UpdateOutcome> {
  return call<UpdateOutcome>("check_for_updates");
}

/** Why an in-app update did not happen (#1569); nothing changed then. */
export type UpdateRefusal =
  | "location"
  | "noPackage"
  | "offline"
  | "download"
  | "checksum"
  | "archive"
  | "signature"
  | "gatekeeper"
  | "version"
  | "install";

/** Where the in-app update of the direct macOS build stands. */
export type UpdatePhase =
  | { readonly kind: "idle" }
  | { readonly kind: "preparing"; readonly version: string }
  | { readonly kind: "ready"; readonly version: string }
  | { readonly kind: "installing"; readonly version: string }
  | { readonly kind: "failed"; readonly reason: UpdateRefusal };

export interface SelfUpdateState {
  /** This copy can replace itself (direct macOS build in a writable app folder). */
  readonly supported: boolean;
  readonly phase: UpdatePhase;
}

/** Whether this copy updates itself and where that stands; only exists in direct builds. */
export function selfUpdateState(): Promise<SelfUpdateState> {
  return call<SelfUpdateState>("self_update_state");
}

/**
 * "Update now": downloads and checks the newest release (or takes the prepared one), replaces the
 * app and restarts it. Resolves only when it did not restart, with the phase that says why.
 */
export function installUpdate(): Promise<UpdatePhase> {
  return call<UpdatePhase>("install_update");
}

/** Counters of the voluntary support ask (`support.json`); read robustly by the caller. */
export function getSupportState(): Promise<unknown> {
  return call<unknown>("get_support_state");
}

/**
 * The support card wants to show: the shared cap with the rating request (#712) answers whether
 * it may (one ask per session, 14 days apart) and, if so, counts it. Answers never go there.
 */
export function claimSupportAsk(): Promise<boolean> {
  return call<boolean>("claim_support_ask");
}

/**
 * The weekly review (#707) wants to show; `carryAsk`: the support card's rules allow an ask.
 * `null` when this session already prompted, else whether the review carries the support ask
 * (then the shared cap counts it as one). Rust keeps the session flag and the 14-day spacing.
 */
export function claimReview(carryAsk: boolean): Promise<boolean | null> {
  return call<boolean | null>("claim_review", { carryAsk });
}

/** Stores the counters; returns what the core actually wrote. */
export function saveSupportState(state: object): Promise<unknown> {
  return call<unknown>("save_support_state", { state });
}

/** Whether a forge address that cannot be reached needs the local-network hint on this system. */
export function localNetworkHint(baseUrl: string): Promise<boolean> {
  return call<boolean>("local_network_hint", { baseUrl });
}

/**
 * What the system allows for Gitoodo's notifications: `undecided` while not asked yet (macOS; only
 * a click asks, #1215), `unknown` where it cannot be read.
 */
export type NotificationPermission = "granted" | "denied" | "undecided" | "unknown";

/** A system notification for something only the user can fix (#885). */
export function notifyAttention(title: string, body: string, target?: NotifyTarget): Promise<void> {
  return call("notify_attention", { title, body, target: target ?? null });
}

/** Reads the notification permission without a system prompt; undecided reads as `unknown`. */
export function notificationStatus(): Promise<NotificationPermission> {
  return call<NotificationPermission>("notification_status");
}

/**
 * Asks for the notification permission (macOS shows the system prompt while undecided): only
 * from a click of the user, in context (#91, #1215).
 */
export function notificationPermission(): Promise<NotificationPermission> {
  return call<NotificationPermission>("notification_permission");
}

/** Opens the system settings page; rejects where the platform has none. */
export function openSystemSettings(pane: SettingsPane): Promise<void> {
  return call("open_system_settings", { pane });
}

/** Identifies the issue a comment goes to. */
export interface IssueTarget {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly kind: IssueKind;
}

/**
 * Posts the answer comment of one question card; the core validates it against the card. `files`
 * (#2196) go to the forge with it and are linked after the note.
 */
export function answerQuestion(
  target: IssueTarget,
  blockId: string,
  answers: readonly CoreAnswer[],
  freeText: string | null,
  files: readonly TaskFileInput[] = [],
): Promise<Comment> {
  return call<Comment>("answer_question", {
    ...target,
    blockId,
    answers,
    freeText,
    files: files.length > 0 ? files : null,
  });
}

/** The answer marks the core holds now (#1873), for a window that opens after they were set. */
export function getAnswerMarks(): Promise<readonly AnswerEvent[]> {
  return call<readonly AnswerEvent[]>("get_answer_marks");
}

/** `ForwardCandidates` in src-tauri/src/forward.rs: trusted people and the per-person cap. */
export interface ForwardCandidates {
  readonly candidates: readonly string[];
  readonly cap: number;
  /** The user's own and the worker logins of the forge host, left out of every list (#943). */
  readonly excluded: readonly string[];
}

/** `Forwarded` in crates/core/src/forward.rs: what a forward did. */
export interface Forwarded {
  readonly comment: Comment;
  readonly to: string;
  readonly cards: number;
  /** False when the forge refused the assignment; the question is forwarded anyway. */
  readonly assigned: boolean;
}

/** `Catalog` in crates/core/src/forge/candidates.rs: what a picker lists (#728). */
export type CandidateCatalog = "people" | "owners" | "labels" | "milestones" | "branches" | "teams";

/** `Source` in crates/core/src/forge/candidates.rs: where a candidate came from. */
export type CandidateSource =
  "account" | "collaborators" | "members" | "recent" | "search" | "forge";

/** `Candidate` in crates/core/src/forge/candidates.rs. */
interface Candidate {
  /** The stored value: login, label name, milestone title, branch or team. */
  readonly value: string;
  /** Display name where it differs from `value`; a milestone's due date. */
  readonly name: string | null;
  readonly avatar_url: string | null;
  /** Label colour as `rrggbb`. */
  readonly color: string | null;
  readonly source: CandidateSource;
}

/** `Candidates` in crates/core/src/forge/candidates.rs. */
export interface Candidates {
  readonly items: readonly Candidate[];
  /** Sources the token may not read; the list falls back to the others. */
  readonly limited: readonly CandidateSource[];
  readonly missing_scope: string | null;
}

/**
 * Picker candidates of `catalog` for `account` and `repo` (`null`: account-wide) (#728). A
 * `query` of two or more characters searches the forge's users (people only). The core caches
 * each list for two minutes.
 */
export function forgeCandidates(
  account: string,
  repo: string | null,
  catalog: CandidateCatalog,
  query = "",
): Promise<Candidates> {
  return call<Candidates>("forge_candidates", { account, repo, catalog, query });
}

/** Trusted people the item's questions to me can be forwarded to (#704). */
export function forwardCandidates(target: IssueTarget): Promise<ForwardCandidates> {
  return call<ForwardCandidates>("forward_candidates", { ...target });
}

/**
 * Forwards the item's questions to me to `to` (#704); `note` is the visible line, `{from}`
 * becomes my login. Refusals are `CmdError` of kind `forward` with reason `nothing`,
 * `invalid_login`, `same_person`, `not_trusted`, `cap` or `format`.
 */
export function forwardQuestion(target: IssueTarget, to: string, note: string): Promise<Forwarded> {
  return call<Forwarded>("forward_question", { ...target, to, note });
}

/** Posts a free comment (used when the issue has no parsable question card). */
export function postComment(target: IssueTarget, body: string): Promise<Comment> {
  return call<Comment>("post_comment", { ...target, body });
}

/** The issue or pull with its whole comment thread, read fresh from the forge (#492). */
export function issueThread(target: IssueTarget): Promise<IssueThread> {
  return call<IssueThread>("issue_thread", { ...target });
}

/** Page `page` (from 1) of the closed issues and pulls of `repo` (#492). */
export function closedItems(account: string, repo: string, page: number): Promise<IssuePage> {
  return call<IssuePage>("closed_items", { account, repo, page });
}

/**
 * The done issues of `repo` (#1458): at least `pages` forge pages, and with `since` (RFC 3339)
 * every page back to it. Read by the Rust core only on request and kept there per repository for
 * a few minutes; an unreachable forge answers the older copy with `stale`.
 */
export function doneIssues(
  account: string,
  repo: string,
  pages: number,
  since: string | null,
): Promise<DoneList> {
  return call<DoneList>("done_issues", { account, repo, pages, since });
}

/**
 * Closes the whole issue (or pull). A non-empty `reason` is posted first as a comment; if that
 * fails the issue stays open. Returns the posted reason comment, if any.
 */
export function closeIssue(target: IssueTarget, reason: string | null): Promise<Comment | null> {
  return call<Comment | null>("close_issue", { ...target, reason });
}

/**
 * Ticks (or unticks) item `index` of a task's checklist on the forge. `text` is the item as shown,
 * so a changed body is caught. Returns the new checklist.
 */
export function setTaskItem(
  target: IssueTarget,
  index: number,
  text: string,
  checked: boolean,
): Promise<readonly ChecklistItem[]> {
  return call<readonly ChecklistItem[]>("set_task_item", { ...target, index, text, checked });
}

/** How a task for the human ends, as `Finish` in crates/core/src/human_task.rs. */
export type TaskFinish = { readonly done: { readonly close: boolean } } | "hand_back";

/** The comment that finishes a task, as `TaskComment` in crates/core/src/human_task.rs. */
export interface TaskComment {
  /** The fixed line in the app language ("Erledigt."). */
  readonly lead: string;
  /** The person's optional note; on a hand-back their instruction to the worker. */
  readonly note: string | null;
  /** Bold label in front of the note, e.g. "Anweisung von @silvio". */
  readonly label: string;
}

/**
 * Finishes a task: posts the person's comment (the lead and the optional note), removes
 * `needs-human` and closes the issue (`done` with `close`) or sets it `ready` again (`hand_back`).
 */
export function finishTask(
  target: IssueTarget,
  comment: TaskComment,
  finish: TaskFinish,
): Promise<Comment> {
  return call<Comment>("finish_task", {
    ...target,
    note: comment.lead,
    finish,
    remark: comment.note,
    remarkLabel: comment.note === null ? null : comment.label,
  });
}

/** One label of the repo; `status` is the status it stands for (mapping or standard label). */
export interface LabelInfo {
  readonly name: string;
  readonly color: string;
  readonly status: IssueState | null;
}

/** Current labels of an issue and every label of its repo (#201). */
export interface IssueLabels {
  readonly current: readonly string[];
  readonly available: readonly LabelInfo[];
}

/** Labels to add and remove by name. */
export interface LabelChange {
  readonly add: readonly string[];
  readonly remove: readonly string[];
}

export function getIssueLabels(target: IssueTarget): Promise<IssueLabels> {
  return call<IssueLabels>("issue_labels", { ...target });
}

/** Sets the status label (mapping first) and removes every other status label. */
export function setIssueStatus(target: IssueTarget, status: IssueState): Promise<LabelChange> {
  return call<LabelChange>("set_issue_status", { ...target, status });
}

export function changeIssueLabels(target: IssueTarget, change: LabelChange): Promise<LabelChange> {
  return call<LabelChange>("change_issue_labels", { ...target, change });
}

/** `PriorityStep` in crates/core/src/labels.rs. */
export type PriorityStep = "up" | "down";

/** `BatchOutcome` in src-tauri/src/labels.rs: what a batch edit did to one issue (#1707). */
export interface BatchOutcome {
  readonly number: number;
  /** The labels added and removed; absent when the issue failed. */
  readonly change?: LabelChange;
  readonly error?: CmdError;
}

/** `PriorityMoved` in src-tauri/src/labels.rs: what a priority step did. */
export interface PriorityMoved {
  /** Priority before (0 = `priority:p0`); the default when the issue had no label. */
  readonly from: number;
  /** Priority now; equal to `from` when nothing changed. */
  readonly to: number;
  /** The priority label the issue carries now. */
  readonly label: string;
  readonly change: LabelChange;
  /** The repo's score weights of p0 to p3. */
  readonly weights: readonly number[];
}

/** The label names of `priority:p0` to `priority:p3` in the label profile. */
export function priorityLabels(): Promise<readonly string[]> {
  return call<readonly string[]>("priority_labels");
}

/** Swaps the priority label for the next higher or lower one; the dispatcher follows. */
export function setIssuePriority(target: IssueTarget, step: PriorityStep): Promise<PriorityMoved> {
  return call<PriorityMoved>("set_issue_priority", { ...target, step });
}

/** Sets several issues of one repo to `priority:p<level>` (#1707); one outcome per issue. */
export function setIssuesPriority(
  account: string,
  repo: string,
  numbers: readonly number[],
  level: number,
): Promise<BatchOutcome[]> {
  return call<BatchOutcome[]>("set_issues_priority", { account, repo, numbers, level });
}

/** The same label change on several issues of one repo (#1707); one outcome per issue. */
export function changeIssuesLabels(
  account: string,
  repo: string,
  numbers: readonly number[],
  change: LabelChange,
): Promise<BatchOutcome[]> {
  return call<BatchOutcome[]>("change_issues_labels", { account, repo, numbers, change });
}

/** `Action` in crates/core/src/orchestration/needs.rs: one way out on "Asked of me". */
export type NeedAction =
  | { readonly kind: "retry" }
  | { readonly kind: "put_back" }
  | { readonly kind: "any_host" }
  | { readonly kind: "use_host"; readonly name: string }
  | { readonly kind: "any_machine" }
  | { readonly kind: "any_tool" }
  /** `host:<name>` replaces the `host:` labels and the `tool:` labels go. */
  | { readonly kind: "run_on"; readonly name: string }
  /** One `host:`, `os:` or `tool:` label the issue carries goes. */
  | { readonly kind: "remove_label"; readonly label: string };

/**
 * Applies a way out to a stalled or waiting issue (read fresh first) and asks the classifier to
 * poll; `null` when there was nothing left to change.
 */
export function resolveNeed(
  account: string,
  repo: string,
  number: number,
  action: NeedAction,
): Promise<LabelChange | null> {
  return call<LabelChange | null>("resolve_need", { account, repo, number, action });
}

/** An issue just opened from the app (#569). */
export interface CreatedIssue {
  readonly number: number;
  readonly html_url: string;
}

/** Opens an issue in `repo`; with `ready` it carries the (mapped) ready label. */
export function createIssue(
  account: string,
  repo: string,
  title: string,
  body: string,
  ready: boolean,
): Promise<CreatedIssue> {
  return call<CreatedIssue>("create_issue", { account, repo, title, body, ready });
}

/** A task created from its description alone (#923), with the title the core gave it. */
export interface CreatedTask extends CreatedIssue {
  readonly title: string;
}

/**
 * A file of a new task (#1459) or an answer (#2196): its `attachment:<id>` links name `id`;
 * `data` is base64.
 */
export interface TaskFileInput {
  readonly id: string;
  readonly name: string;
  readonly data: string;
}

/** What a new task may carry besides its description (#1459, #1461). */
export interface TaskExtras {
  /** Own title; without it the core writes one. */
  readonly title?: string;
  readonly files?: readonly TaskFileInput[];
  /** The issue a failed upload left not ready: continued instead of opening a second one. */
  readonly resume?: number;
  /** Type label to set (#1635); the repo's own label for it where it has one. */
  readonly kind?: TaskKind;
  /** Priority label `priority:p<n>` to set (0 to 3); without it a bug counts as p1, else p2. */
  readonly priority?: number;
  /** A bug report (#1852): the core writes the body from it and sets the bug type. */
  readonly bug?: BugReport;
}

/** How often a bug shows (`bug_report::Frequency`). */
export type BugFrequency = "always" | "sometimes" | "once";
/** How bad a bug is (`bug_report::Severity`). */
export type BugSeverity = "crash" | "broken" | "annoying" | "cosmetic";

/** The fields of the bug form (`bug_report::BugReport` in crates/core). */
export interface BugReport {
  /** Markdown, may link attached files; also the create call's description. */
  readonly happened: string;
  readonly frequency: BugFrequency | null;
  readonly severity: BugSeverity | null;
  /** `null`: found by the user. */
  readonly external: { readonly url: string; readonly reporter: string } | null;
  readonly logs: string;
  /** The pasted text the AI sorted, kept as it was. */
  readonly original: string;
}

/** The fields the AI found in a pasted text (`bug_report::Sorted`); empty: not in the text. */
export interface SortedBugReport {
  readonly happened: string;
  readonly frequency: BugFrequency | null;
  readonly severity: BugSeverity | null;
  readonly reporter: string;
  readonly url: string;
  readonly logs: string;
}

/**
 * Lets the configured AI sort a pasted bug report into the form's fields (#1852); `null` when no
 * AI is available or it gave nothing usable. Nothing the text does not say comes back.
 */
export function sortBugReport(text: string): Promise<SortedBugReport | null> {
  return call<SortedBugReport | null>("sort_bug_report", { text });
}

/** What the interview works out (`idea_interview::Scope`): a new product or a feature. */
export type InterviewScope = "product" | "feature";

/**
 * An answered question of the interview; an empty answer is a skip. An empty question is what
 * the person added in their own words ("Add something").
 */
export interface InterviewTurn {
  readonly question: string;
  readonly answer: string;
}

/** A question the AI asks (`idea_interview::Question`). */
export interface InterviewQuestion {
  readonly text: string;
  /** The gap or contradiction it settles; may be empty. */
  readonly why: string;
  /** Suggested answers; the person may always write their own. */
  readonly options: readonly string[];
  /** Index in `options` the AI recommends. */
  readonly recommended: number | null;
}

/** One round (`idea_interview::Round`): the next questions, or the finished description. */
export interface InterviewRound {
  readonly questions: readonly InterviewQuestion[];
  readonly done: boolean;
  /** Markdown; set when `done`. */
  readonly description: string;
  /** Images were attached, but the agent takes none: it saw only their names. */
  readonly imagesUnseen: boolean;
}

/** A file attached to the interview (`idea_interview::Attachment`): bytes in base64. */
export interface InterviewFile {
  readonly name: string;
  readonly data: string;
}

/**
 * One round of the interview of a new task (#2062): the configured AI asks about `idea` given the
 * answers so far, the attached `files` and, when the person goes deeper after a description, that
 * `draft`, or writes the description (always when `finish`). `null` when no AI is available or it
 * gave nothing usable.
 */
export function ideaInterviewRound(args: {
  readonly scope: InterviewScope;
  readonly repo: string;
  readonly idea: string;
  readonly turns: readonly InterviewTurn[];
  readonly draft: string | null;
  readonly files: readonly InterviewFile[];
  readonly finish: boolean;
  /** The sheet's round number; the round's live steps come tagged with it. */
  readonly round: number;
  readonly requestedAgent?: AgentKind;
}): Promise<InterviewRound | null> {
  return call<InterviewRound | null>("idea_interview_round", args);
}

export function ideaInterviewCancel(round: number): Promise<void> {
  return call("idea_interview_cancel", { round });
}

/** What an interview round is doing now (`idea_interview::StepKind`, #2062). */
type InterviewStepKind =
  | "model_wait"
  | "model_active"
  | "profile"
  | "start"
  | "think"
  | "read"
  | "search"
  | "web"
  | "fetch"
  | "tool"
  | "write"
  // A reply draft's own steps (#2066): the issue, the fixing pull requests, their change.
  | "issue"
  | "fixes"
  | "changes"
  // A reply to any inquiry (#2368): related issues and pull requests, the history, the plan.
  | "related"
  | "history"
  | "plan";

/** One live step of an interview round (`idea_interview::Step`). */
export interface InterviewStep {
  readonly kind: InterviewStepKind;
  /** A file, a search or an address, one short line. */
  readonly detail?: string;
}

/** The types a new task can be given (`triage::output::Kind`). */
export type TaskKind = "bug" | "feature" | "chore";

/**
 * Opens a ready task in `repo` from `description`; the configured AI writes the title, else the
 * description's first line or sentence (`labels::create_task`). Files go to the forge through the
 * core; a failure that left an issue says so in `CmdError.issue`.
 */
export function createTask(
  account: string,
  repo: string,
  description: string,
  extras: TaskExtras = {},
): Promise<CreatedTask> {
  return call<CreatedTask>("create_task", {
    account,
    repo,
    description,
    title: extras.title ?? null,
    files: extras.files ?? null,
    resume: extras.resume ?? null,
    kind: extras.kind ?? null,
    priority: extras.priority ?? null,
    bug: extras.bug ?? null,
  });
}

/** The milestone release planning works on in a repo (#569); `answer::PlannedMilestone`. */
export interface PlannedMilestone {
  /** Null when no milestone is open or the best ones tie. */
  readonly title: string | null;
  /** `YYYY-MM-DD`, when set. */
  readonly due: string | null;
  readonly open: number;
  readonly ambiguous: boolean;
}

/** Reads the repo's milestones and returns the one release planning picks. */
export function plannedMilestone(account: string, repo: string): Promise<PlannedMilestone> {
  return call<PlannedMilestone>("planned_milestone", { account, repo });
}

/** How many issues one `release_membership` call takes (`release::MAX_MEMBERSHIP` in Rust). */
export const RELEASE_MEMBERSHIP_BATCH = 100;

/**
 * Puts issues of a repo into the next release (`include`) or takes them out (spec 10). Writes
 * `release:next`; returns the issues that changed. A larger selection goes in batches of
 * [`RELEASE_MEMBERSHIP_BATCH`], one after the other (#1685).
 */
export async function setReleaseMembership(
  account: string,
  repo: string,
  numbers: readonly number[],
  include: boolean,
): Promise<number[]> {
  const changed: number[] = [];
  for (let at = 0; at < numbers.length || at === 0; at += RELEASE_MEMBERSHIP_BATCH) {
    const batch = numbers.slice(at, at + RELEASE_MEMBERSHIP_BATCH);
    changed.push(
      ...(await call<number[]>("release_membership", { account, repo, numbers: batch, include })),
    );
  }
  return changed;
}

/** What closing a release did; `release::CutOutcome`. */
export interface ReleaseCutOutcome {
  readonly unlabelled: readonly number[];
  readonly milestone_closed: string | null;
  /** The milestone stayed open: other open issues are still in it. */
  readonly milestone_kept: string | null;
  readonly started: string | null;
}

/**
 * Closes the finished release of a repo: `release:next` leaves its closed issues, the milestone
 * closes when asked, and `next` names the next release. Tagging and publishing stay with the
 * user's pipeline.
 */
export function cutRelease(
  account: string,
  repo: string,
  closeMilestone: boolean,
  next: string | null,
): Promise<ReleaseCutOutcome> {
  return call<ReleaseCutOutcome>("release_cut", { account, repo, closeMilestone, next });
}

/** What creating a release did; `release::Created`. */
export interface CreatedRelease {
  readonly id: number;
  readonly title: string;
  /** It is the next release now. */
  readonly next: boolean;
  /** Issues that moved from `release:next` into it. */
  readonly moved: readonly number[];
}

/**
 * The dialog the person confirmed to create a release (#1476), for the log; `release::Trigger`.
 * `next_dialog`: "Release anlegen …" of the next release, `new_dialog`: "Neues Release".
 */
export type ReleaseTrigger = "next_dialog" | "new_dialog";

/**
 * Creates the release `title` of a repo (an open milestone named with a version). As the next
 * release it takes over the `release:next` issues; other open releases never stand in the way.
 * Only ever called from a dialog the person confirmed with the version in view (#1476).
 */
export function createRelease(
  account: string,
  repo: string,
  title: string,
  trigger: ReleaseTrigger,
): Promise<CreatedRelease> {
  return call<CreatedRelease>("release_create", { account, repo, title, trigger });
}

/** Where issues go; `release::Destination`. */
export type ReleaseDestination =
  | { readonly kind: "next" }
  | { readonly kind: "release"; readonly id: number }
  | { readonly kind: "none" };

/**
 * Puts issues of a repo into a release, moves them between releases or takes them out of every
 * release (rule 6). Returns the issues that changed. A larger selection goes in batches of
 * [`RELEASE_MEMBERSHIP_BATCH`], one after the other (#1683).
 */
export async function assignRelease(
  account: string,
  repo: string,
  numbers: readonly number[],
  to: ReleaseDestination,
): Promise<number[]> {
  const changed: number[] = [];
  for (let at = 0; at < numbers.length || at === 0; at += RELEASE_MEMBERSHIP_BATCH) {
    const batch = numbers.slice(at, at + RELEASE_MEMBERSHIP_BATCH);
    changed.push(
      ...(await call<number[]>("release_assign", { account, repo, numbers: batch, to })),
    );
  }
  return changed;
}

/** Why a release cannot be removed (or not this way); `release_remove::Refusal`. */
export type ReleaseRemoveRefusal =
  | { readonly reason: "not_found" }
  | { readonly reason: "group_milestone" }
  | { readonly reason: "run_active"; readonly version: string }
  | { readonly reason: "published"; readonly tag: string };

/** What removing a release would do; `release_remove::Preview`. */
export interface ReleaseRemovePreview {
  readonly id: number;
  readonly title: string;
  /** It is the next release now. */
  readonly next: boolean;
  readonly open: readonly { readonly number: number; readonly title: string }[];
  readonly closed: number;
  /** The other open releases, the next one first. */
  readonly others: readonly { readonly id: number; readonly title: string }[];
  /** The next release once this one is gone; `null`: the next release has no version then. */
  readonly next_after: string | null;
  /** Refuses every way. */
  readonly refusal: ReleaseRemoveRefusal | null;
  /** Refuses deleting only; closing is fine. */
  readonly delete_refusal: ReleaseRemoveRefusal | null;
  /** A tag Gitoodo made for it that was never published; it can go with it. */
  readonly tag: string | null;
}

/** What the person chose; `release_remove::Request`. */
export interface ReleaseRemoveRequest {
  readonly milestone: number;
  readonly mode: "delete" | "close";
  readonly open_to: ReleaseDestination;
  readonly unlink_closed: boolean;
  readonly delete_tag: boolean;
}

/** What removing did; `release_remove::Removal`. */
export type ReleaseRemoval =
  | {
      readonly outcome: "done";
      readonly title: string;
      readonly mode: "delete" | "close";
      readonly moved: readonly number[];
      /** The release they went to; `null` for no release and an unnamed next release. */
      readonly moved_to?: string | null;
      readonly unlinked: readonly number[];
      readonly tag_deleted: string | null;
      readonly tag_failed: string | null;
    }
  | { readonly outcome: "refused"; readonly refusal: ReleaseRemoveRefusal };

/** What removing the release `milestone` of a repo would do. Read only. */
export function previewReleaseRemoval(
  account: string,
  repo: string,
  milestone: number,
): Promise<ReleaseRemovePreview> {
  return call<ReleaseRemovePreview>("release_remove_preview", { account, repo, milestone });
}

/** How far a removal is (#1512); `release_remove::Progress`. */
export type ReleaseRemoveProgress =
  | { readonly step: "move"; readonly done: number; readonly total: number }
  | { readonly step: "unlink"; readonly done: number; readonly total: number }
  | { readonly step: "milestone" }
  | { readonly step: "tag" };

/**
 * Removes a release of a repo as the person chose in "Release entfernen …": open issues move,
 * the milestone is deleted or closed, an own unpublished tag goes when asked. Each step arrives
 * at `onProgress` (#1512).
 */
export function removeRelease(
  account: string,
  repo: string,
  request: ReleaseRemoveRequest,
  onProgress: (progress: ReleaseRemoveProgress) => void,
): Promise<ReleaseRemoval> {
  return invokeStream<ReleaseRemoval, ReleaseRemoveProgress>(
    "release_remove",
    { account, repo, request },
    "onProgress",
    onProgress,
  ).catch((err: unknown) => {
    reportInvokeError("release_remove", err);
    throw err;
  });
}

/** `release_edit::View` (#1499): a release as "Bearbeiten …" starts from. */
export interface ReleaseEditView {
  readonly id: number;
  readonly title: string;
  /** `YYYY-MM-DD`, when set. */
  readonly due: string | null;
  readonly description: string;
  readonly open: boolean;
  /** A GitLab group milestone: edited in the group, not here. */
  readonly group: boolean;
  /** Forgejo/Gitea cannot take a due date away again. */
  readonly can_clear_due: boolean;
  /** The other milestones' titles, open or closed. */
  readonly taken: readonly string[];
  /** The version of a release run in progress: the version stays meanwhile. */
  readonly run: string | null;
}

export type ReleaseDueChange =
  | { readonly kind: "keep" }
  | { readonly kind: "set"; readonly date: string }
  | { readonly kind: "clear" };

/** Where an edit came from, for the audit log. */
type ReleaseEditTrigger = "edit_dialog" | "move_date" | "reopen" | "reopen_closed";

/** `release_edit::Request`: absent fields stay as they are. */
export interface ReleaseEditRequest {
  readonly milestone: number;
  readonly title?: string;
  readonly due?: ReleaseDueChange;
  readonly description?: string;
  /** `false` closes, `true` reopens. */
  readonly open?: boolean;
  readonly trigger: ReleaseEditTrigger;
  /** The person saw the warnings of an earlier answer and saves anyway. */
  readonly confirmed?: boolean;
}

export type ReleaseEditRefusal =
  | { readonly reason: "not_found" }
  | { readonly reason: "group_milestone" }
  | { readonly reason: "not_version" }
  | { readonly reason: "taken"; readonly title: string }
  | { readonly reason: "bad_date" }
  | { readonly reason: "clear_due" }
  | { readonly reason: "run_active"; readonly version: string };

export type ReleaseEditWarning =
  | {
      readonly warning: "next_changes";
      readonly before: string | null;
      readonly after: string | null;
      readonly tie: boolean;
    }
  | { readonly warning: "off_scheme"; readonly scheme: string }
  | { readonly warning: "tag_exists"; readonly tag: string; readonly commit: string };

/** `release_edit::Edited`. */
export type ReleaseEdited =
  | {
      readonly outcome: "done";
      readonly title: string;
      readonly due: string | null;
      readonly open: boolean;
      readonly next: string | null;
    }
  | { readonly outcome: "refused"; readonly refusal: ReleaseEditRefusal }
  | { readonly outcome: "confirm"; readonly warnings: readonly ReleaseEditWarning[] };

/** Reads a release for "Bearbeiten …"; `null` when it is gone. */
export function releaseEditView(
  account: string,
  repo: string,
  milestone: number,
): Promise<ReleaseEditView | null> {
  return call<ReleaseEditView | null>("release_edit_view", { account, repo, milestone });
}

/** Saves a release's version, due date, description or state (#1499). */
export function editRelease(
  account: string,
  repo: string,
  request: ReleaseEditRequest,
): Promise<ReleaseEdited> {
  return call<ReleaseEdited>("release_edit", { account, repo, request });
}

/** `version::Part`: the part of a version an issue raises. */
export type VersionPart = "patch" | "minor" | "major";

/** `version::Basis`: why the suggested version is what it is; the app writes its text from it. */
export type VersionBasis =
  | { readonly kind: "first" }
  | {
      readonly kind: "raised";
      readonly part: VersionPart;
      readonly applied: VersionPart;
      readonly issues: readonly number[];
      readonly below_one: boolean;
    }
  | { readonly kind: "counted" }
  | { readonly kind: "calendar"; readonly same_period: boolean }
  | { readonly kind: "script" };

/** `version::Suggestion`, reduced to what the app shows. */
export interface VersionSuggestion {
  readonly version: string;
  /** The reason in plain English, e.g. `minor because of #12, #15` (CLI and logs). */
  readonly summary: string;
  /** The reason as data; the dialogs write it in the person's language. */
  readonly basis: VersionBasis;
  /** The last released version the suggestion counts on, if any. */
  readonly last?: {
    readonly version: string;
    readonly origin: "milestone" | "tag" | "both";
  } | null;
  /** What the script wrote to stderr (script scheme only). */
  readonly script_log?: string | null;
}

/** Why there is no suggestion (`version::VersionFailure`); shown, never turned into a version. */
export type VersionFailure =
  | { readonly kind: "config"; readonly problems: readonly { readonly message: string }[] }
  | { readonly kind: "conflict"; readonly message: string }
  | { readonly kind: "script_not_run"; readonly message: string }
  | {
      readonly kind: "script";
      readonly message: string;
      readonly stdout: string;
      readonly stderr: string;
    };

/** `VersionOutcome` in src-tauri/src/version.rs. */
export type VersionOutcome =
  | { readonly outcome: "suggested"; readonly suggestion: VersionSuggestion }
  | { readonly outcome: "failed"; readonly failure: VersionFailure };

/**
 * The suggested version of a repo's next release; with `newRelease` the version of a release
 * created now, after the open ones. Read only.
 */
export function suggestVersion(
  account: string,
  repo: string,
  newRelease: boolean,
): Promise<VersionOutcome> {
  return call<VersionOutcome>("version_suggest", { account, repo, newRelease });
}

/** How far the orchestrator may go in a repo (spec 13); `off` lives in `disabled_repos`. */
export type RepoState = "off" | "observed" | "paused" | "active";

/** What activating the orchestrator in a repo would do to its labels (spec 5.6). */
export interface ActivationPreview {
  readonly mapped: readonly {
    readonly existing: string;
    readonly catalog: string;
    /** A legacy name that migration renames to `catalog` (#464). */
    readonly rename: boolean;
  }[];
  readonly to_create: readonly string[];
  readonly untouched: readonly string[];
}

/** Whether the token may delete leftover labels (#386); unknown rights count as allowed. */
export interface LabelCleanupAccess {
  readonly allowed: boolean;
  readonly denial: "role" | "scope" | null;
  /** Missing token scopes when `denial` is `scope`. */
  readonly scopes: readonly string[];
}

/** Issues and pulls (open and closed) carrying a label; `null` when the count failed. */
export interface LabelUse {
  readonly name: string;
  readonly uses: number | null;
}

/** Outcome of deleting one label: `error` is a stable code (forge category or `catalog`). */
export interface LabelDeletion {
  readonly name: string;
  readonly error: string | null;
}

/** Stored orchestration states of the account's listed repos; unlisted repos are observed. */
export function repoStates(account: string): Promise<Record<string, RepoState>> {
  return call<Record<string, RepoState>>("repo_states", { account });
}

/** Stores `observed`, `paused` or `active` for the repo in `orchestration.json`. */
export function setRepoState(account: string, repo: string, repoState: RepoState): Promise<void> {
  return call("set_repo_state", { account, repo, repoState }).then(() => {
    if (repoState === "active") switchedOn(account, repo);
  });
}

type SwitchedOn = (account: string, repo: string) => void;

const switchedOnListeners = new Set<SwitchedOn>();

/**
 * Calls `listener` after a repo was added or its autopilot switched on, wherever that happened;
 * the setup check listens (#942). Resolves to the unsubscribe.
 */
export function onRepoSwitchedOn(listener: SwitchedOn): () => void {
  switchedOnListeners.add(listener);
  return () => {
    switchedOnListeners.delete(listener);
  };
}

function switchedOn(account: string, repo: string): void {
  for (const listener of switchedOnListeners) listener(account, repo);
}

/** `Backlog` in crates/core/src/orchestration/config.rs: what happens to the issues already open
 * when a repo is turned on (#598). `new` leaves them alone. */
export type Backlog = "new" | "ready" | "ask";

/** `AdoptionPreview` in crates/core/src/orchestration/adoption.rs: what turning a repo on would
 * write, read without writing (#598). */
export interface AdoptionPreview {
  readonly open_issues: number;
  readonly classified: number;
  readonly ready: number;
  readonly approval_questions: number;
  readonly clarification_questions: number;
  readonly labelled: number;
  readonly labels_defined: number;
  readonly milestones_set: number;
  readonly addressee: string;
  readonly per_run: number;
}

/** What turning `repo` on would write to the forge, per backlog choice (#598). */
export function adoptionPreview(account: string, repo: string): Promise<AdoptionPreview> {
  return call<AdoptionPreview>("adoption_preview", { account, repo });
}

/** Turns `repo` to `paused` or `active` with the confirmed backlog handling (#598). */
export function adoptRepo(
  account: string,
  repo: string,
  repoState: "paused" | "active",
  backlog: Backlog,
): Promise<void> {
  return call("adopt_repo", { account, repo, repoState, backlog }).then(() => {
    switchedOn(account, repo);
  });
}

/**
 * `Rule` in crates/core/src/orchestration/config.rs: a built-in rule switchable per repo (#347).
 * `follow_up_approval` is no generic rule any more: the repo's choice is
 * `RepoOptions.follow_up_approval`; the name stays so stored values and the command keep working.
 */
export type RepoRule =
  | "queue_care"
  | "label_hygiene"
  | "answer_detection"
  | "sweep"
  | "merge_gate"
  | "milestones"
  | "foreign_intake"
  | "resolver"
  | "overlap_wait"
  | "follow_up_approval";

/** Switched-off built-in rules per listed repo; repos missing here have every rule on. */
export function repoRules(account: string): Promise<Record<string, readonly RepoRule[]>> {
  return call<Record<string, readonly RepoRule[]>>("repo_rules", { account });
}

/** Switches one built-in rule of the repo on or off; the daemons pick it up on their next loop. */
export function setRepoRule(
  account: string,
  repo: string,
  rule: RepoRule,
  on: boolean,
): Promise<void> {
  return call("set_repo_rule", { account, repo, rule, on });
}

export type RepoWeight = "high" | "normal" | "low";

/** `RepoOptions` in crates/core/src/orchestration/config.rs: config-only options of one repo. */
export interface RepoOptions {
  readonly weight: RepoWeight;
  /** Login whose pending questions get assigned to them; null leaves questions unassigned. */
  readonly human: string | null;
  /** Whether release planning (milestones, release:next) runs for the repo. */
  readonly releases: boolean;
  /** Whether the `needs-human` label description links the question format spec (#705). */
  readonly label_spec_link: boolean;
  /** Routing rules (#704): issues with `label` ask `to` instead of `human`; first match wins. */
  readonly routes: readonly Route[];
  /** How the repo's workers run (docs/security.md); `unattended` is the default. */
  readonly worker_permissions: WorkerPermissions;
  /**
   * Whether new issues are triaged (docs/orchestrator/triage.md); on by default. Absent from
   * older cores.
   */
  readonly triage?: boolean;
  /** Whether the issues open before triage started are worked through too (#1471); on by default. */
  readonly triage_backlog?: boolean;
  /**
   * The repo's own triage rules (docs/orchestrator/triage.md, "Own rules"): they add to those
   * for all repositories and win over them; empty or absent for none.
   */
  readonly triage_rules?: string;
  /** Whether the context optimisation curates the repo's context files (#2241); on by default. */
  readonly context_optimization?: boolean;
  /** Whether workers may propose follow-up issues (spec 8.3); on by default. */
  readonly worker_follow_ups: boolean;
  /**
   * Whether the workers' follow-ups wait for approval before a worker picks them up, as in effect:
   * the repo's own choice, else the default for all repositories (off). Absent from older cores.
   */
  readonly follow_up_approval?: boolean;
  /** Whether workers may use their agent's sub-agents (#952); off by default. */
  readonly worker_sub_agents: boolean;
  /**
   * The MCP servers the repo's workers may load, by name; workers start without any otherwise
   * (docs/orchestrator/dispatcher.md, "What a worker loads"). Absent from older cores.
   */
  readonly worker_mcp_servers?: readonly string[];
  /**
   * Local files and folders of the working copy that go into every new worktree (#1583),
   * relative to the repository (docs/orchestrator/inputs.md). Absent from older cores.
   */
  readonly worktree_files?: readonly string[];
  /**
   * Git-ignored files every worktree gets as a private copy (`.env`, keystores): a source on this
   * computer and a target in the repository. Only the paths, never the contents. Absent from
   * older cores.
   */
  readonly checkout_files?: readonly CheckoutFile[];
  /** The repo's language on the forge (#980); null follows the app setting. */
  readonly forge_language: ForgeLanguage | null;
  /** The repo's own merge style (#926); `null` or absent follows the default for new repositories. */
  readonly merge_method?: MergeMethod | null;
}

/**
 * One checkout file: `source` on this computer (absolute or `~/…`; a file, or a folder whose files
 * are all taken) and `target` relative to the repository root (empty: the root itself).
 */
export interface CheckoutFile {
  readonly source: string;
  readonly target: string;
}

/** A git-ignored file of the working copy that looks like configuration or a secret. */
export interface CheckoutFileProposal extends CheckoutFile {
  /** The working copy holds a link here and `source` is where it leads. */
  readonly link: boolean;
}

/** What the working copy suggests and which configured sources this computer lacks. */
export interface CheckoutFilesSurvey {
  readonly proposals: readonly CheckoutFileProposal[];
  /** Configured sources that do not exist on this computer, as configured. */
  readonly missing: readonly string[];
  /** Whether the working copy exists on this computer. */
  readonly copy: boolean;
}

/** `WorkerPermissions` in crates/core/src/orchestration/config.rs. */
export type WorkerPermissions = "unattended" | "guarded";

/** `Route` in crates/core/src/orchestration/config.rs. */
export interface Route {
  readonly label: string;
  readonly to: string;
}

/** `RouteProblem` in crates/core/src/orchestration/config.rs: which rule and field was refused. */
export interface RouteProblem {
  readonly index: number;
  readonly field: "label" | "to";
  readonly problem: Problem;
}

/** `RepoRoutesSave` in src-tauri/src/labels.rs: stored as returned, or one rule refused. */
export type RepoRoutesSave =
  | { readonly outcome: "saved"; readonly routes: readonly Route[] }
  | { readonly outcome: "invalid"; readonly problem: RouteProblem };

/** Stores the repo's routing rules (#704); blank rows are dropped. */
export function setRepoRoutes(
  account: string,
  repo: string,
  routes: readonly Route[],
): Promise<RepoRoutesSave> {
  return call<RepoRoutesSave>("set_repo_routes", { account, repo, routes });
}

/** `RepoOptionsSave` in src-tauri/src/labels.rs: stored as returned, or the login refused. */
export type RepoOptionsSave =
  | { readonly outcome: "saved"; readonly options: RepoOptions }
  | { readonly outcome: "invalid"; readonly problem: Problem };

/** The repo's config-only options (#569); unlisted repos get the defaults. */
export function repoOptions(account: string, repo: string): Promise<RepoOptions> {
  return call<RepoOptions>("repo_options", { account, repo });
}

/** Stores the repo's options; a blank human clears the rule. */
export function setRepoOptions(
  account: string,
  repo: string,
  human: string | null,
  releases: boolean,
  labelSpecLink: boolean,
): Promise<RepoOptionsSave> {
  return call<RepoOptionsSave>("set_repo_options", {
    account,
    repo,
    human,
    releases,
    labelSpecLink,
  });
}

/** Stores how the repo's workers run; returns the options as stored. */
export function setRepoWorkerPermissions(
  account: string,
  repo: string,
  permissions: WorkerPermissions,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_worker_permissions", { account, repo, permissions });
}

/** Stores whether the repo's older issues are triaged too (#1471); returns the options as stored. */
export function setRepoTriageBacklog(
  account: string,
  repo: string,
  on: boolean,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_triage_backlog", { account, repo, on });
}

/**
 * Stores the repo's own triage rules, cleaned by the core; a text over `MAX_RULES_CHARS` is
 * refused. Returns the options as stored.
 */
export function setRepoTriageRules(
  account: string,
  repo: string,
  rules: string,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_triage_rules", { account, repo, rules });
}

/** Stores whether the context optimisation curates the repo (#2241); returns the options as stored. */
export function setRepoContextOptimization(
  account: string,
  repo: string,
  on: boolean,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_context_optimization", { account, repo, on });
}

/** `RunState` in crates/core/src/repo_context/runs.rs. */
type ContextRunState = "open" | "merged" | "closed" | "empty" | "failed" | "proposed";

/** `Size` in crates/core/src/repo_context/runs.rs: the last measurement of the context files. */
interface ContextSize {
  readonly at: string;
  readonly tokens: number;
  readonly baseline: number | null;
  readonly files: readonly { readonly path: string; readonly tokens: number }[];
}

/**
 * `Run` in crates/core/src/repo_context/runs.rs (its record flattened in), with the fields the
 * settings show.
 */
interface ContextRun {
  readonly id: number;
  readonly at: string;
  readonly state: ContextRunState;
  readonly pull?: number;
  readonly url?: string;
  readonly tokens_before: number;
  readonly tokens_after: number;
  readonly changes: number;
  /** Contradictions left to a person; an `empty` run with some links the issue that asks. */
  readonly conflicts?: number;
}

/** `Change` in crates/core/src/repo_context/plan.rs: one checked change of a context file. */
export interface ContextChange {
  readonly index: number;
  readonly op: "add" | "replace" | "merge" | "remove";
  readonly file: string;
  /** The changed items' text before (add: empty). */
  readonly before: string;
  /** The new text (remove: none). */
  readonly after: string | null;
  readonly reason: string;
  readonly tokens_before: number;
  readonly tokens_after: number;
}

/**
 * `Proposal` in crates/core/src/repo_context/proposals.rs (#2545): a proposed change of a context
 * file the repository keeps only on this computer, waiting for a person to accept or discard it.
 */
export interface ContextProposal {
  readonly id: string;
  readonly account: string;
  readonly repo: string;
  readonly file: string;
  readonly path: string;
  readonly before: string;
  readonly after: string;
  readonly at: string;
  readonly tokens_before: number;
  readonly tokens_after: number;
  readonly changes: readonly ContextChange[];
}

/** `MergeFile` in crates/core/src/repo_context/merges.rs: one file of a merge proposal. */
interface ContextMergeFile {
  readonly name: string;
  readonly content: string;
  /** When it was changed last (RFC 3339), when the system tells. */
  readonly modified: string | null;
  readonly tokens: number;
}

/**
 * `Merge` in crates/core/src/repo_context/merges.rs (#2547): duplicate local context files to
 * become one source (changed last, `source`) and references to it.
 */
export interface ContextMerge {
  readonly id: string;
  readonly account: string;
  readonly repo: string;
  readonly folder: string;
  /** The files, the proposed source first. */
  readonly files: readonly ContextMergeFile[];
  readonly source: string;
  /** How much of the smaller file the other has too, in percent. */
  readonly similarity: number;
  readonly at: string;
}

/** `View` in crates/core/src/repo_context/pass.rs. */
export interface RepoContext {
  readonly enabled: boolean;
  readonly size: ContextSize | null;
  readonly waiting_notes: number;
  readonly last_run: ContextRun | null;
  readonly requested: boolean;
  readonly proposals: readonly ContextProposal[];
  readonly merges: readonly ContextMerge[];
  readonly error?: string;
}

/** `Decided` in src-tauri/src/repo_context.rs: what became of an accepted or discarded proposal. */
export type ProposalDecided =
  | { readonly outcome: "accepted"; readonly backup: string }
  | { readonly outcome: "discarded" }
  | { readonly outcome: "stale" }
  | { readonly outcome: "missing" };

/**
 * Accepts a proposed change of a local context file (#2546): backs the file up in the state
 * folder, then writes it, only while it is unchanged since the proposal.
 */
export function acceptContextProposal(
  account: string,
  repo: string,
  id: string,
): Promise<ProposalDecided> {
  return call<ProposalDecided>("accept_context_proposal", { account, repo, id });
}

/** Discards a proposed change of a local context file (#2546); writes nothing. */
export function discardContextProposal(
  account: string,
  repo: string,
  id: string,
): Promise<ProposalDecided> {
  return call<ProposalDecided>("discard_context_proposal", { account, repo, id });
}

/**
 * Merges duplicate local context files (#2547): backs every file up in the state folder, keeps
 * `source` and turns the others into a reference to it; `backup` names the backups' folder.
 */
export function acceptContextMerge(
  account: string,
  repo: string,
  id: string,
  source: string,
): Promise<ProposalDecided> {
  return call<ProposalDecided>("accept_context_merge", { account, repo, id, source });
}

/** Discards a merge proposal (#2547): writes nothing, the files stay apart. */
export function discardContextMerge(
  account: string,
  repo: string,
  id: string,
): Promise<ProposalDecided> {
  return call<ProposalDecided>("discard_context_merge", { account, repo, id });
}

/** The repo's context files and their last optimisation (#2241); `refresh` measures them first. */
export function repoContext(account: string, repo: string, refresh: boolean): Promise<RepoContext> {
  return call<RepoContext>("repo_context", { account, repo, refresh });
}

/** Asks for a run of the repo's context optimisation, through the usage gate (#2241). */
export function requestRepoContext(account: string, repo: string): Promise<void> {
  return call("request_repo_context", { account, repo });
}

/** Stores whether the repo's new issues are triaged; returns the options as stored. */
export function setRepoTriage(account: string, repo: string, on: boolean): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_triage", { account, repo, on });
}

/** Stores whether the repo's workers may propose follow-up issues; returns the options as stored. */
export function setRepoWorkerFollowUps(
  account: string,
  repo: string,
  allowed: boolean,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_worker_follow_ups", { account, repo, allowed });
}

/**
 * Stores whether the repo's worker follow-ups wait for approval; returns the options as stored.
 * Switched off, the follow-ups still waiting are released into the queue, as if approved.
 */
export function setRepoFollowUpApproval(
  account: string,
  repo: string,
  approve: boolean,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_follow_up_approval", { account, repo, approve });
}

/** Stores whether the repo's workers may use sub-agents (#952); returns the options as stored. */
export function setRepoWorkerSubAgents(
  account: string,
  repo: string,
  allowed: boolean,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_worker_sub_agents", { account, repo, allowed });
}

/** Stores the MCP servers the repo's workers may load; returns the options as stored. */
export function setRepoWorkerMcpServers(
  account: string,
  repo: string,
  servers: readonly string[],
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_worker_mcp_servers", { account, repo, servers });
}

/** Stores the local files for every new worktree of the repo (#1583); returns the options. */
export function setRepoWorktreeFiles(
  account: string,
  repo: string,
  paths: readonly string[],
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_worktree_files", { account, repo, paths });
}

/**
 * Which of the repo's stored files for every worker are not in its working copy on this computer
 * (#1583); `null` while there is no working copy to compare with.
 */
export function repoWorktreeFilesMissing(account: string, repo: string): Promise<string[] | null> {
  return call<string[] | null>("repo_worktree_files_missing", { account, repo });
}

/**
 * Local files workers most likely need and do not get yet (#2542): git-ignored, with a tracked
 * template (`x.env.example`), not listed. `null` without a working copy.
 */
export function repoWorktreeFilesSuggested(
  account: string,
  repo: string,
): Promise<string[] | null> {
  return call<string[] | null>("repo_worktree_files_suggested", { account, repo });
}

/** Stores the repo's checkout files; returns the options as stored. */
export function setRepoCheckoutFiles(
  account: string,
  repo: string,
  files: readonly CheckoutFile[],
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_checkout_files", { account, repo, files });
}

/** Checkout files the working copy suggests and configured sources missing on this computer. */
export function repoCheckoutFilesSurvey(
  account: string,
  repo: string,
): Promise<CheckoutFilesSurvey> {
  return call<CheckoutFilesSurvey>("repo_checkout_files_survey", { account, repo });
}

/** Stores the repo's language on the forge (#980); null follows the app setting. */
export function setRepoForgeLanguage(
  account: string,
  repo: string,
  language: ForgeLanguage | null,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_forge_language", { account, repo, language });
}

/**
 * The language Gitoodo writes in on an issue of `repo` with title and body `text` (#980): the
 * repo's override, else the app setting.
 */
export function forgeLocale(account: string, repo: string, text: string): Promise<ForgeLocale> {
  return call<ForgeLocale>("forge_locale", { account, repo, text });
}

/** Stored non-normal worker-slot weights of `account`'s repositories; absent ones are `normal`. */
export function repoWeights(account: string): Promise<Record<string, RepoWeight>> {
  return call<Record<string, RepoWeight>>("repo_weights", { account });
}

export function setRepoWeight(
  account: string,
  repo: string,
  weight: RepoWeight,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_weight", { account, repo, weight });
}

/**
 * Stores the repo's own merge style (#926); `null` follows the default for new repositories again.
 * Returns the options as stored.
 */
export function setRepoMergeMethod(
  account: string,
  repo: string,
  method: MergeMethod | null,
): Promise<RepoOptions> {
  return call<RepoOptions>("set_repo_merge_method", { account, repo, method });
}

/** `ScoreWeights` in crates/core/src/orchestration/config.rs: the dispatcher's order weights. */
export interface ScoreWeights {
  readonly p0: number;
  readonly p1: number;
  readonly p2: number;
  readonly p3: number;
  readonly age_per_hour: number;
  readonly boost: number;
  readonly release_bonus: number;
  /** Days before the due date at which the release bonus starts to grow (#1850). */
  readonly release_due_days: number;
  /** Percent of the release bonus a release due further away still adds (#1850). */
  readonly release_far_percent: number;
  readonly boost_label: string;
}

/** `RepoPolicy` in crates/core/src/orchestration/config.rs: per-repo score and merge gate. */
export interface RepoPolicy {
  /** The repo's own weights; null follows `global_score`. */
  readonly score: ScoreWeights | null;
  readonly global_score: ScoreWeights;
  /** Check names that must be green on top of the forge's required checks. */
  readonly required_checks: readonly string[];
}

/** The repo's score override and extra required checks (#569). */
export function repoPolicy(account: string, repo: string): Promise<RepoPolicy> {
  return call<RepoPolicy>("repo_policy", { account, repo });
}

/** Stores the repo's score override (null: global) and extra required checks. */
export function setRepoPolicy(
  account: string,
  repo: string,
  score: ScoreWeights | null,
  requiredChecks: readonly string[],
): Promise<RepoPolicy> {
  return call<RepoPolicy>("set_repo_policy", {
    account,
    repo,
    score,
    requiredChecks,
  });
}

/** `BaseUpdate` in crates/core/src/pr_care.rs: when the base branch is brought in (#2137). */
type BaseUpdate = "always" | "on_conflict" | "never";

/** `HumanComments` in crates/core/src/pr_care.rs: who settles comments of people. */
type HumanComments = "handle" | "leave_to_author";

/** `HouseRules` in crates/core/src/pr_care.rs: what Gitoodo reads from the house rules. */
export interface HouseRules {
  readonly counted: readonly string[];
  readonly flaky: readonly string[];
  readonly generated: readonly { readonly path: string; readonly command: string }[];
  readonly comments: HumanComments;
  readonly base_update: BaseUpdate;
  readonly notes: string;
  /** Values Gitoodo could not read; the default stays. */
  readonly problems: readonly string[];
}

/** `View` in crates/core/src/pr_care.rs: the house rules of the default branch and a suggestion. */
export interface HouseRulesView {
  readonly branch: string;
  readonly found: {
    readonly branch: string;
    readonly path: string;
    readonly text: string;
    readonly sha: string | null;
  } | null;
  readonly rules: HouseRules;
  readonly checks: readonly string[];
  readonly suggestion: string;
}

/** `Proposal` in crates/core/src/pr_care.rs: the pull request that proposes house rules. */
export interface HouseRulesProposal {
  readonly number: number;
  readonly url: string;
  readonly branch: string;
}

/** The house rules on the repo's default branch, with a suggestion from its checks (#2137). */
export function houseRules(account: string, repo: string): Promise<HouseRulesView> {
  return call<HouseRulesView>("house_rules", { account, repo });
}

/** What Gitoodo reads from `text`, for the preview; no network. */
export function houseRulesPreview(text: string): Promise<HouseRules> {
  return call<HouseRules>("house_rules_preview", { text });
}

/** Proposes `text` as the repo's house rules: a pull request into its default branch. */
export function proposeHouseRules(
  account: string,
  repo: string,
  text: string,
): Promise<HouseRulesProposal> {
  return call<HouseRulesProposal>("propose_house_rules", { account, repo, text });
}

/** `care_order::MergeBy` in crates/core/src/care_order.rs: who merges a handed-over pull request. */
export type MergeBy = "person" | "gitoodo";

/** `care_order::Refusal`: why Gitoodo does not take a pull request into its care. */
export type CareRefusal =
  "draft" | "fork" | "unknown_author" | "no_write_access" | "author_gone" | "worker_pull";

/** `care_order::CareState` (#2378): where a pull request stands with Gitoodo's care. */
export interface CareState {
  /** Still open; a merged or closed pull request takes no order. */
  readonly open: boolean;
  /** The order its labels carry; `null` while it is not handed over. */
  readonly order: MergeBy | null;
  /** Why Gitoodo does not (or would not) take it; `null` while it does or would. */
  readonly refusal: CareRefusal | null;
  /** The account has write access: the app offers handover, merge choice and withdrawal. */
  readonly may_change: boolean;
  /** Its labels as the forge returned them, after a change as written. */
  readonly labels: readonly string[];
  /** The repository's name of the handover label, for the hint about the forge. */
  readonly care_label: string;
  /** What the dispatcher did with it as an orphaned pull request (#2604); absent otherwise. */
  readonly orphan?: OrphanMark;
}

/** Where pull request `number` stands with Gitoodo's care (#2378). Read only. */
export function pullCare(account: string, repo: string, number: number): Promise<CareState> {
  return call<CareState>("pull_care", { account, repo, number });
}

/**
 * Hands pull request `number` over to Gitoodo (`want` names who merges) or withdraws it
 * (`want` null) by the same labels a person sets on the forge.
 */
export function setPullCare(
  account: string,
  repo: string,
  number: number,
  want: MergeBy | null,
): Promise<CareState> {
  return call<CareState>("set_pull_care", { account, repo, number, want });
}

/** `promises::Standing` in crates/core/src/promises.rs (#2349). */
type PromiseStanding = "current" | "stale" | "unchecked";

/** `promises::PromiseView` in crates/core/src/promises.rs: one promise and how it stands. */
export interface PromiseView {
  readonly text: string;
  readonly check: string;
  readonly paths: readonly string[];
  readonly standing: PromiseStanding;
  readonly green?: { readonly commit: string; readonly at: number; readonly pull: number };
  readonly changed?: readonly string[];
}

/** `promises::View` in crates/core/src/promises.rs: the promises of the default branch (#2349). */
export interface PromisesView {
  readonly branch: string;
  readonly path: string;
  readonly found: boolean;
  readonly merge: "hold" | "allow";
  readonly promises: readonly PromiseView[];
  readonly problems: readonly string[];
}

/** The repo's promises with the commit each was last green on and which are stale (#2349). */
export function repoPromises(account: string, repo: string): Promise<PromisesView> {
  return call<PromisesView>("repo_promises", { account, repo });
}

/** `approvals::policy::Mode` in crates/core/src/approvals/policy.rs (#2135). */
export type ApprovalMode = "observe" | "enforce";

/** `approvals::policy::Action` in crates/core/src/approvals/policy.rs (#2135). */
export type ApprovalAction = "merges" | "waits" | "blocks";

/** `approvals::policy::Outcome` in crates/core/src/approvals/policy.rs (#2135). */
export interface ApprovalOutcome {
  readonly seats: number;
  readonly from: readonly string[];
  readonly exclude_authors: boolean;
  readonly gitoodo: ApprovalAction;
}

/** `approvals::policy::Override` in crates/core/src/approvals/policy.rs (#2135). */
interface ApprovalOverride {
  readonly if: string;
  readonly seats?: number;
  readonly from?: readonly string[];
  readonly exclude_authors?: boolean;
  readonly gitoodo?: ApprovalAction;
  readonly line: number;
}

/** `approvals::policy::Rule` in crates/core/src/approvals/policy.rs (#2135). */
export interface ApprovalRule extends ApprovalOutcome {
  readonly purpose: string;
  readonly paths: readonly string[];
  readonly overrides: readonly ApprovalOverride[];
  readonly line: number;
}

/** `approvals::policy::Policy` in crates/core/src/approvals/policy.rs (#2135). */
export interface ApprovalPolicy {
  readonly mode: ApprovalMode;
  readonly default: ApprovalOutcome | null;
  readonly rules: readonly ApprovalRule[];
  readonly protected: readonly string[];
}

/** `approvals::policy::Problem` in crates/core/src/approvals/policy.rs (#2135). */
interface ApprovalProblem {
  readonly line: number;
  readonly message: string;
}

/** `approvals::policy::Broken` in crates/core/src/approvals/policy.rs (#2135). */
interface ApprovalBroken {
  readonly mode: ApprovalMode | null;
  readonly problems: readonly ApprovalProblem[];
}

/** `approvals::gaps::Block` in crates/core/src/approvals/gaps.rs (#2372). */
export type ApprovalGapBlock =
  | { readonly kind: "no_default" }
  | { readonly kind: "default" }
  | {
      readonly kind: "rule";
      readonly purpose: string;
      readonly line: number;
      readonly override_line?: number;
      readonly when?: string;
    };

/** `approvals::gaps::Reason` in crates/core/src/approvals/gaps.rs (#2372). */
type ApprovalGapReason =
  | { readonly kind: "only_worker"; readonly worker: string }
  | { readonly kind: "too_few"; readonly eligible: number; readonly seats: number };

/** `approvals::gaps::Gap` in crates/core/src/approvals/gaps.rs (#2372). */
export type ApprovalGap =
  | { readonly kind: "unreviewed"; readonly block: ApprovalGapBlock }
  | {
      readonly kind: "unsatisfiable";
      readonly block: ApprovalGapBlock;
      readonly reason: ApprovalGapReason;
    };

/** `approvals::Preview` in crates/core/src/approvals/mod.rs (#2135). */
export type ApprovalPreview =
  | {
      readonly status: "valid";
      readonly policy: ApprovalPolicy;
      readonly gaps: readonly ApprovalGap[];
    }
  | { readonly status: "broken"; readonly broken: ApprovalBroken };

/** `approvals::codeowners::SkipReason` in crates/core/src/approvals/codeowners.rs (#2384). */
export type CodeOwnersSkipReason = "pattern" | "owner" | "limit";

/** `approvals::codeowners::Import` in crates/core/src/approvals/codeowners.rs (#2384). */
export interface CodeOwnersImport {
  readonly path: string;
  readonly rules: number;
  readonly skipped: readonly {
    readonly line: number;
    readonly text: string;
    readonly reason: CodeOwnersSkipReason;
  }[];
}

/** `approvals::View` in crates/core/src/approvals/mod.rs (#2135). */
export interface ApprovalPolicyView {
  readonly branch: string;
  readonly found: {
    readonly branch: string;
    readonly path: string;
    readonly text: string;
    readonly sha: string | null;
  } | null;
  readonly preview: ApprovalPreview;
  readonly suggestion: string;
  /** What the starter took from the code owners file; `null` without one (#2384). */
  readonly codeowners: CodeOwnersImport | null;
}

/** `approvals::Proposal` in crates/core/src/approvals/mod.rs (#2135). */
export interface ApprovalPolicyProposal {
  readonly number: number;
  readonly url: string;
  readonly branch: string;
}

/** The approval policy on the repo's default branch, with a starter example (#2135). */
export function approvalPolicy(account: string, repo: string): Promise<ApprovalPolicyView> {
  return call<ApprovalPolicyView>("approval_policy", { account, repo });
}

/**
 * Live parse and validation of `.gitoodo/approvals.yml` with its gaps (#2372); with `account`
 * and `repo` the gaps know Gitoodo's own login and the teams the text names.
 */
export function approvalPolicyPreview(
  text: string,
  account?: string,
  repo?: string,
): Promise<ApprovalPreview> {
  return call<ApprovalPreview>("approval_policy_preview", { text, account, repo });
}

/**
 * Proposes `text` as `.gitoodo/approvals.yml` in a pull request into the default branch. An
 * enforcing policy with gaps goes only with `gapsConfirmed` (#2372).
 */
export function proposeApprovalPolicy(
  account: string,
  repo: string,
  text: string,
  gapsConfirmed = false,
): Promise<ApprovalPolicyProposal> {
  return call<ApprovalPolicyProposal>("propose_approval_policy", {
    account,
    repo,
    text,
    gapsConfirmed,
  });
}

/** `approvals::observe::Decision` in crates/core/src/approvals/observe.rs (#2388). */
type ObservedDecision = "merge" | "wait" | "manual_merge" | "block";

/** `approvals::observe::Outcome` in crates/core/src/approvals/observe.rs (#2388). */
type ObservedOutcome =
  { readonly kind: "merged"; readonly by_gitoodo: boolean } | { readonly kind: "closed" };

/** `approvals::observe::Deviation` in crates/core/src/approvals/observe.rs (#2388). */
type ObservedDeviation =
  "blocked_but_merged" | "waiting_but_merged" | "manual_but_merged_by_gitoodo" | "merge_but_closed";

/** `approvals::observe::Report` in crates/core/src/approvals/observe.rs (#2388). */
export interface ApprovalObservation {
  readonly observed: number;
  /** Percent; `null` without observed pull requests. */
  readonly agreement: number | null;
  readonly deviations: readonly {
    readonly pull: number;
    /** Empty when the forge could not be reached. */
    readonly url: string;
    readonly kind: ObservedDeviation;
    readonly decision: ObservedDecision;
    readonly outcome: ObservedOutcome;
    readonly missing: number;
    readonly approved: readonly string[];
    readonly at: number;
  }[];
}

/** How the observed approval policy matched what happened over the last 30 days (#2388). */
export function approvalObservation(account: string, repo: string): Promise<ApprovalObservation> {
  return call<ApprovalObservation>("approval_observation", { account, repo });
}

/** `pr_review::Mode` in crates/core/src/pr_review/mod.rs (#2134). */
export type PrReviewMode = "off" | "report" | "require";

/** `pr_review::Level` in crates/core/src/pr_review/mod.rs (#2134). */
export type PrReviewLevel = "quick" | "standard" | "thorough";

/** `RepoBranches` in src-tauri/src/repo_branches.rs (#2715): a repository's own branch settings. */
export interface RepoBranches {
  /** The own target branch; null is automatic. */
  readonly integration: string | null;
  /** The own release branch; null is automatic. */
  readonly release: string | null;
  /** What automatic is for the target branch now (the forge's default branch); null if unknown. */
  readonly detected: string | null;
  /** The set target branch the forge does not have (the detected one is used instead). */
  readonly target_missing: string | null;
  /** The set release branch the forge does not have. */
  readonly release_missing: string | null;
  /** The forge could not confirm the repository's branches. */
  readonly branch_check_failed?: boolean;
}

export type OwnBranches = Pick<RepoBranches, "integration" | "release">;

/** The repository's target and release branch with the detected target branch (#2715). */
export function repoBranches(account: string, repo: string): Promise<RepoBranches> {
  return call<RepoBranches>("repo_branches", { account, repo });
}

/**
 * Stores the repository's target and release branch; null (or blank) is automatic. The stored
 * settings come back; a name git refuses is rejected.
 */
export function setRepoBranches(
  account: string,
  repo: string,
  integration: string | null,
  release: string | null,
): Promise<OwnBranches> {
  return call<OwnBranches>("set_repo_branches", {
    account,
    repo,
    integration,
    release,
  });
}

/** `RepoPrReview` in src-tauri/src/labels.rs: the repo's own review before the merge (#2134). */
export interface RepoPrReview {
  readonly mode: PrReviewMode;
  readonly level: PrReviewLevel;
  /** null follows the worker's agent. */
  readonly agent: AgentKind | null;
  /** null follows the agent's worker model. */
  readonly model: string | null;
}

/** The repo's pull request review settings (#2134). */
export function repoPrReview(account: string, repo: string): Promise<RepoPrReview> {
  return call<RepoPrReview>("repo_pr_review", { account, repo });
}

/** Stores the repo's pull request review settings; the stored ones come back. */
export function setRepoPrReview(
  account: string,
  repo: string,
  review: RepoPrReview,
): Promise<RepoPrReview> {
  return call<RepoPrReview>("set_repo_pr_review", { account, repo, review });
}

/** `pr_review::store::Spent` (#2386): what reviews used, as the agents reported it. */
export interface PrReviewSpent {
  readonly calls: number;
  readonly input: number;
  readonly output: number;
  /** The sum of the reported costs; only whole when `uncosted` is 0. */
  readonly cost_usd?: number | null;
  /** Calls whose agent reported no cost (absent means 0). */
  readonly uncosted?: number;
}

/** `pr_review::store::Usage` (#2386): what one review run used. */
export interface PrReviewUsage {
  /** Unix seconds of its end. */
  readonly at: number;
  readonly secs: number;
  readonly head: string;
  readonly level: PrReviewLevel;
  readonly forced?: boolean;
  readonly failed?: boolean;
  readonly spent: PrReviewSpent;
}

/** `pr_review::ledger::Entry`: one run of the last 30 days. */
interface PrReviewRun extends PrReviewUsage {
  readonly key: string;
  readonly pull: number;
}

/** `pr_review::rerun::State`: where the forced run of a pull request stands. */
type PrReviewRerun = "none" | "wanted" | "pending" | "used";

/** `pr_review::overview::Open`: a pull request the review knows that has not merged. */
export interface PrReviewOpen {
  readonly issue: number;
  readonly pull: number;
  readonly head: string;
  readonly at: number;
  readonly reviewed: boolean;
  readonly findings: number;
  readonly important: number;
  readonly last: PrReviewUsage | null;
  readonly rerun: PrReviewRerun;
}

/** `pr_review::overview::Overview` (#2386): the review's usage and open pull requests. */
export interface PrReviewOverview {
  readonly totals: {
    readonly reviews: number;
    readonly failed: number;
    readonly uncosted_reviews: number;
    readonly spent: PrReviewSpent;
    readonly recent: readonly PrReviewRun[];
  };
  readonly open: readonly PrReviewOpen[];
}

/** What the repo's review used in the last 30 days and its open pull requests (#2386). */
export function repoPrReviewUsage(account: string, repo: string): Promise<PrReviewOverview> {
  return call<PrReviewOverview>("repo_pr_review_usage", { account, repo });
}

/** "Review again" on pull request `pull`: once per state; the overview comes back. */
export function repoPrReviewRerun(
  account: string,
  repo: string,
  pull: number,
): Promise<PrReviewOverview> {
  return call<PrReviewOverview>("repo_pr_review_rerun", { account, repo, pull });
}

/** `MergeMethod` in crates/core/src/model.rs: how the dispatcher merges a reviewed pull. */
export type MergeMethod = "fast-forward" | "squash" | "merge" | "rebase";

/** `RepoMergeMethod` in crates/core/src/orchestration/dispatch_settings.rs: one repo's own style. */
interface RepoMergeMethod {
  readonly account_id: string;
  readonly repo: string;
  /** `null`: the repo follows the global style. */
  readonly merge_method: MergeMethod | null;
}

/** `DispatcherForm` in crates/core/src/orchestration/dispatch_settings.rs; numbers as typed text. */
export interface DispatcherForm {
  readonly max_workers: string;
  readonly clone_root: string;
  readonly worktree_root: string;
  readonly merge_method: MergeMethod;
  readonly repo_merge_methods: readonly RepoMergeMethod[];
  /**
   * The program path of each agent's workers (#963); empty = found automatically. Absent or
   * `null` keeps the stored path (cores before #963 send none).
   */
  readonly claude_code_program?: string | null;
  readonly codex_program?: string | null;
  readonly antigravity_program?: string | null;
  readonly gemini_program?: string | null;
  readonly opencode_program?: string | null;
  readonly pi_program?: string | null;
  /**
   * The ACP agent (#1821): its program (empty: not set up), its arguments as one line split like
   * a shell's, and the whole command line of a guarded worker (empty: none starts guarded).
   */
  readonly acp_program?: string | null;
  readonly acp_args?: string | null;
  readonly acp_guarded?: string | null;
  /** Logins separated by commas, blanks or new lines. */
  readonly trusted_authors: string;
  readonly usage_threshold_percent: string;
  readonly agent_worker_limits?: Partial<Record<AgentKind, number>> | null;
  readonly worker_pool_enabled?: boolean | null;
  readonly codex_percent?: string | null;
  /** Antigravity's share of the worker distribution. */
  readonly antigravity_percent?: string | null;
  /** Gemini CLI's share of the worker distribution (#963); Claude Code takes the rest. */
  readonly gemini_percent?: string | null;
  /** The shares of OpenCode, Pi and the ACP agent (#1821). */
  readonly opencode_percent?: string | null;
  readonly pi_percent?: string | null;
  readonly acp_percent?: string | null;
  readonly redistribute?: boolean | null;
  readonly pause_unknown_usage?: boolean | null;
  /**
   * "Für dich frei halten" in GB (#1809), the one storage setting: blank is automatic (15 GB, 10 %
   * of a small drive), `0` switches the disk guard off. Absent from older cores.
   */
  readonly keep_free_gb?: string | null;
  /** Leftovers with unsaved work are discarded after this many days (0-365); `0` is off. */
  readonly leftover_expiry_days?: string | null;
  /** Remote work branches without pull request are deleted after this many hours; `0` is off. */
  readonly remote_branch_grace_hours?: string | null;
  /** Folders searched for existing working copies (#427); absent or `null` keeps the stored list. */
  readonly projects_folders?: readonly string[] | null;
  /**
   * Whether worker follow-ups wait for approval in every repository without a choice of its own;
   * off by default, absent or `null` keeps the stored value.
   */
  readonly follow_up_approval?: boolean | null;
  /**
   * The resolver for stuck issues in every repository with the Autopilot on (each repository can
   * switch it off); on by default, absent in older cores, `null` keeps the stored value.
   */
  readonly resolver?: boolean | null;
  /**
   * Whether a worker's rebased branch replaces the forge's older one without asking when the base
   * branch moved on again (#2044); on by default, absent in older cores, `null` keeps the stored
   * value.
   */
  readonly replace_rebased?: boolean | null;
}

/**
 * `DispatchField` in crates/core/src/orchestration/config.rs; the last ten are not in the form
 * (the former disk settings and the build cap only in the file since #1809).
 */
export type DispatchField =
  | Exclude<keyof DispatcherForm, "projects_folders">
  | "min_free_disk_mb"
  | "min_free_disk_percent"
  | "build_budget_gb"
  | "branch_prefix"
  | "cores_per_worker"
  | "max_restarts"
  | "hang_timeout_seconds"
  | "lease_grace_seconds"
  | "ci_grace_seconds"
  | "max_follow_ups_per_run";

/** `Problem` in crates/core/src/orchestration/config.rs: why the daemon refuses a value. */
export type Problem =
  | { readonly kind: "empty" }
  | { readonly kind: "control" }
  | { readonly kind: "number" }
  | { readonly kind: "range"; readonly min: number; readonly max: number }
  | { readonly kind: "at_least"; readonly min: number }
  | { readonly kind: "branch_name" }
  | { readonly kind: "slug" }
  | { readonly kind: "login"; readonly login: string }
  /** The worktree folder is, holds or lies inside the clone or a projects folder (#735). */
  | { readonly kind: "overlap" }
  /** A command line with a quote left open (#1821). */
  | { readonly kind: "quote" };

export interface FieldError {
  readonly field: DispatchField;
  readonly problem: Problem;
}

export interface DispatcherSettings {
  readonly form: DispatcherForm;
  /** Merge styles the core can execute, in display order. */
  readonly merge_methods: readonly MergeMethod[];
  /**
   * Trusted without being listed (#337): the accounts the user signed in with (`own`) and their
   * worker accounts (`worker`). Absent from older cores.
   */
  readonly auto_trusted?: readonly AutoTrusted[];
}

/** One automatically trusted login. */
export interface AutoTrusted {
  readonly login: string;
  /** `earlier`: a login Gitoodo wrote with before on that forge host (an earlier worker, #916). */
  readonly role: "own" | "worker" | "earlier";
}

/** Saved as stored, or refused per field (nothing written). */
export type DispatcherSave =
  | { readonly outcome: "saved"; readonly settings: DispatcherSettings }
  | { readonly outcome: "invalid"; readonly errors: readonly FieldError[] };

/** Dispatcher settings from `orchestration.json` (#368). */
export function dispatcherSettings(): Promise<DispatcherSettings> {
  return call<DispatcherSettings>("dispatcher_settings");
}

/**
 * The trusted authors among `logins` that opened no issue or pull request and wrote no comment in
 * any configured repository for 90 days (#943); empty when the core cannot know. Nothing is
 * removed, the settings only offer it.
 */
export function quietTrustedAuthors(logins: readonly string[]): Promise<readonly string[]> {
  return call<readonly string[]>("quiet_trusted_authors", { logins });
}

/**
 * "Trust this author" on an approval card (#916): adds `login` to Settings → Dispatcher → Trusted
 * authors. `false` when it was listed already or is trusted automatically, so the undo
 * ({@link untrustAuthor}) only takes back what this call added. A system account is refused.
 */
export function trustAuthor(login: string): Promise<boolean> {
  return call<boolean>("trust_author", { login });
}

/** The undo of {@link trustAuthor}: takes `login` off the trusted authors again. */
export function untrustAuthor(login: string): Promise<boolean> {
  return call<boolean>("untrust_author", { login });
}

/** Validates with the daemon's rules in the core and stores only a valid form. */
export function saveDispatcherSettings(form: DispatcherForm): Promise<DispatcherSave> {
  return call<DispatcherSave>("save_dispatcher_settings", { form });
}

/** Read only: how the repo's labels map to the catalog. Nothing is created or deleted. */
export function activationPreview(account: string, repo: string): Promise<ActivationPreview> {
  return call<ActivationPreview>("activation_preview", { account, repo });
}

/** Outcome of one rename; `error` is `exists` when the catalog label was already there. */
export interface LabelRename {
  readonly existing: string;
  readonly catalog: string;
  readonly error: string | null;
}

/** Renames the legacy labels to the catalog, only with `confirmed` (#464); issues keep them. */
export function migrateLabels(
  account: string,
  repo: string,
  confirmed: boolean,
): Promise<readonly LabelRename[]> {
  return call<readonly LabelRename[]>("migrate_labels", { account, repo, confirmed });
}

/** Applies a confirmed repair option of a finding (#477); resolves to the milestones closed. */
export function applyFinding(
  account: string,
  repo: string,
  kind: FindingKind,
  fingerprint: string,
  option: string,
): Promise<number> {
  return call<number>("apply_finding", { account, repo, kind, fingerprint, option });
}

/** Issues closed per week and their median lead time, as the core derives them (#482). */
export interface Throughput {
  readonly weeks: readonly { readonly start: string; readonly closed: number }[];
  readonly closed: number;
  readonly medianLeadSecs: number | null;
}

/**
 * Weekly throughput of `repos`: `weeks` are the local week starts (oldest first) and `end` the
 * end of the running week, all as RFC 3339 instants.
 */
export function overviewMetrics(
  repos: readonly { readonly account: string; readonly repo: string }[],
  weeks: readonly string[],
  end: string,
): Promise<Throughput> {
  return call<Throughput>("overview_metrics", { repos, weeks, end });
}

/** One local day of the overview's activity (`DayActivity` in crates/core/src/metrics/loops.rs). */
export interface DayActivity {
  readonly closedIssues: number;
  readonly mergedPulls: number;
  /** The user's questions answered that day. */
  readonly answered: number;
  /** The user's questions waiting longer than a day at the day's end (today: now). */
  readonly leftWaiting: number;
  /**
   * Median lead time of the pull requests merged that day (#1811): from the creation of the issue
   * a pull request closes, else from its own, to its merge. Absent on a day without a merge.
   */
  readonly medianLeadSecs?: number;
  /**
   * Seconds from posting to answer of each of the day's `answered` questions (#1388), for the
   * answer time of any week; absent on a day without an answer and from older kept figures.
   */
  readonly answerSecs?: readonly number[];
}

/** `DailyActivity` in crates/core/src/metrics/loops.rs. */
export interface DailyActivity {
  /** One entry per requested day, oldest first. */
  readonly days: readonly DayActivity[];
  readonly answered: number;
  readonly medianAnswerSecs: number | null;
  /**
   * Median lead time of every pull request merged in the seven full days before today (#1811),
   * pooled; absent from figures kept by an older version.
   */
  readonly medianLeadWeekSecs?: number | null;
}

/** How far the reads behind the activity are (`Progress` in src-tauri/src/thread_cache.rs). */
export interface ActivityProgress {
  /** Repositories in scope. */
  readonly repos: number;
  /** Of those: with data to show, possibly from an earlier read. */
  readonly ready: number;
  /** Of those: still being read. */
  readonly pending: number;
  /** Left out: their read failed and nothing older is there. */
  readonly failed: readonly string[];
}

/** `ActivityReport` in src-tauri/src/metrics.rs: the activity read so far and the progress. */
export interface ActivityReport extends DailyActivity {
  readonly progress: ActivityProgress;
}

/**
 * Daily activity of `repos` for the overview dashboard (#736): `days` are the local midnights
 * (RFC 3339, oldest first) and `end` is now; `answered` and `medianAnswerSecs` cover only the
 * answers from `factsFrom` on (the first day when left out, #485). Computed in the Rust core from
 * the user's own forge. Answers within about two seconds with what is read so far (#337); while
 * `progress.pending` is above zero, ask again.
 */
export function activityMetrics(
  repos: readonly { readonly account: string; readonly repo: string }[],
  days: readonly string[],
  end: string,
  factsFrom?: string,
): Promise<ActivityReport> {
  return call<ActivityReport>("activity_metrics", { repos, days, factsFrom, end });
}

/** One week of the queue waiting time (`QueueWeek` in crates/core/src/metrics/queue_wait.rs). */
export interface QueueWeek {
  /** Local week start as an RFC 3339 instant, echoed. */
  readonly start: string;
  /** The dispatcher ran at some time in this week; without that the week has no data. */
  readonly covered: boolean;
  /** Workers started in this week after a measured queue wait. */
  readonly runs: number;
  readonly medianSecs: number | null;
  readonly longestSecs: number | null;
}

/** `QueueWaitReport` in src-tauri/src/dispatcher.rs: `waits` only from a running dispatcher. */
export interface QueueWaitReport {
  readonly state: "running" | "offline" | "unsupported";
  readonly waits: { readonly weeks: readonly QueueWeek[] } | null;
}

/**
 * Queue waiting time per week (#483): how long ready issues waited before a worker started,
 * from the running dispatcher's own record. `weeks` are local week starts (RFC 3339, oldest
 * first), `end` is now. Never fails: without a dispatcher the state is `offline`.
 */
export function queueWaitMetrics(weeks: readonly string[], end: string): Promise<QueueWaitReport> {
  return call<QueueWaitReport>("queue_wait_metrics", { weeks, end });
}

/** Read only: whether the token may delete the repo's leftover labels, and why not. */
export function labelCleanupAccess(account: string, repo: string): Promise<LabelCleanupAccess> {
  return call<LabelCleanupAccess>("label_cleanup_access", { account, repo });
}

/** Read only: how many issues and pulls carry each label, for the delete confirmation. */
export function leftoverLabelUsage(
  account: string,
  repo: string,
  labels: readonly string[],
): Promise<LabelUse[]> {
  return call<LabelUse[]>("leftover_label_usage", { account, repo, labels });
}

/** Deletes the confirmed leftover labels, one forge call each; catalog labels are refused. */
export function deleteLeftoverLabels(
  account: string,
  repo: string,
  labels: readonly string[],
): Promise<LabelDeletion[]> {
  return call<LabelDeletion[]>("delete_leftover_labels", { account, repo, labels });
}

/** Reopens the issue (or pull), e.g. to undo a close from the Leitstand. */
export function reopenIssue(target: IssueTarget): Promise<void> {
  return call("reopen_issue", { ...target });
}

/** `SetupStatus` in src-tauri/src/setup.rs: the checks the setup assistant derives its steps from. */
/** What is at an active repo's clone folder (#365); only `missing` may be cloned. */
export type CloneState =
  | { readonly state: "missing" }
  | { readonly state: "ready" }
  /** A clone of another repository; `remote` has its credentials removed. */
  | { readonly state: "foreign"; readonly remote: string }
  | { readonly state: "no_origin" }
  | { readonly state: "not_repo" };

export type CopySource = "override" | "found" | "clone_root";

export interface ActiveRepo {
  readonly account_id: string;
  readonly full_name: string;
  /** The working copy the dispatcher uses: own path, a copy found in a projects folder, else the clone folder. */
  readonly clone_path: string;
  readonly clone: CloneState;
  /** Where `clone_path` comes from (#427): own path, found in a projects folder, or clone folder. */
  readonly copy_source: CopySource;
  /** The path set for this repo, `null` when none. */
  readonly local_path: string | null;
}

export interface SetupStatus {
  /** Path of the CLI the service runs; `null` when it is found neither next to the app nor on PATH. */
  readonly cli: string | null;
  readonly service: "installed" | "missing" | "unsupported";
  /** `null` while the classifier does not answer. */
  readonly classifier: {
    readonly version: string;
    readonly secret_backend: string;
    /** Account id and error text of accounts the last poll could not read; never a token. */
    readonly errors: readonly string[];
    /** Accounts whose token waits for keychain approval (#521). */
    readonly approvals_needed: readonly string[];
    readonly polled: boolean;
  } | null;
  readonly active_repos: readonly ActiveRepo[];
  readonly ready_label: string;
  readonly dispatcher_supported: boolean;
  /** `false` in the sandboxed store builds, which cannot install background services. */
  readonly services_supported: boolean;
  readonly dispatcher_service: "installed" | "missing" | "unsupported";
  /** Switched off by the user until the next app start (#737); not answering is no fault then. */
  readonly service_off?: boolean;
  readonly dispatcher_service_off?: boolean;
  readonly dispatcher_running: boolean;
  /** The stable per-user CLI copy the services run; `null` while not installed. */
  readonly installed_cli: string | null;
  readonly app_version: string;
  readonly installed_cli_version: string | null;
  /** App against installed CLI and running classifier. */
  readonly version_state: "match" | "mismatch" | "unknown";
  /**
   * Per account: can the background services read the token without a keychain prompt (#369).
   * Empty while the stable CLI copy is not installed; `unsupported` for all in the store build.
   */
  readonly token_access: readonly AccountTokenAccess[];
  /**
   * macOS: a service is registered as a login item of the app but waits for the user to allow
   * it under System Settings › General › Login Items (#594). Missing in older builds.
   */
  readonly login_items_approval?: boolean;
  /**
   * Windows: the direct build runs from the MSIX package, whose removal under Settings → Apps
   * leaves a registered service, settings and tokens behind (#1351). Missing in older builds.
   */
  readonly msix_package?: boolean;
}

/** `ServiceTokenAccess` in crates/core/src/secrets.rs: what the services meet reading a token. */
export type ServiceTokenAccess = "readable" | "needsPrompt" | "missing" | "unsupported" | "failed";

/** `AccountAccess` in src-tauri/src/service_access.rs; never carries a token. */
export interface AccountTokenAccess {
  readonly account: string;
  readonly access: ServiceTokenAccess;
}

/** Whether the background services can read the token of `id` without a prompt. */
export function serviceTokenAccess(id: string): Promise<ServiceTokenAccess> {
  return call<ServiceTokenAccess>("service_token_access", { id });
}

/**
 * Lets the services read the token of `id`, usually without a prompt (#594); a system prompt
 * ("Always Allow") appears only where macOS still asks (ad-hoc builds, store and direct build).
 * Resolves after the user answered, to the state afterwards (`needsPrompt` when declined).
 */
export function serviceTokenGrant(id: string): Promise<ServiceTokenAccess> {
  return call<ServiceTokenAccess>("service_token_grant", { id });
}

export type ServiceName = "classifier" | "dispatcher";

/** `Cause` in crates/core/src/activity.rs: what a failure needs to be fixed. */
export type ActivityCause =
  | "keychain_approval"
  | "token_missing"
  | "agent_login"
  | "agent_missing"
  | "network"
  | "forge_server"
  /** The main host could not push a worker machine's branch; the worker delivers again. */
  | "delivery"
  | "other";

/** `Event` in crates/core/src/activity.rs, flattened into the record. */
type ActivityEvent =
  | { readonly event: "started" }
  | {
      readonly event: "poll";
      readonly repos: number;
      readonly classified: number;
      readonly unclassified: number;
      /** Label changes (`owner/repo#n: …`) only. */
      readonly labels_set: readonly string[];
      /** Notes of the orchestration rules ("… more questions pending"); absent when none. */
      readonly notes?: readonly string[];
    }
  | { readonly event: "worker_started"; readonly issue: string; readonly worker: string }
  | {
      readonly event: "start_refused";
      readonly issue: string | null;
      readonly reason: string;
      readonly cause: ActivityCause;
      /** The worker machine it concerns (a delivery); absent for this computer. */
      readonly host?: string;
    }
  /** The main host pushed a worker machine's branch: a delivery failure before it is over. */
  | { readonly event: "delivered"; readonly issue: string; readonly host: string }
  | {
      readonly event: "error";
      readonly account: string | null;
      readonly message: string;
      readonly cause: ActivityCause;
    };

/** `Record` in crates/core/src/activity.rs; texts are redacted before they are written. */
export type ActivityRecord = {
  readonly v: number;
  /** RFC 3339. */
  readonly at: string;
  readonly component: ServiceName;
  readonly version: string;
} & ActivityEvent;

/** `ServiceActivity` in src-tauri/src/activity.rs: newest records per service, oldest first. */
export interface ServiceActivity {
  readonly classifier: readonly ActivityRecord[];
  readonly dispatcher: readonly ActivityRecord[];
}

/** What the background services did recently (#519); never fails, empty without records. */
export function serviceActivity(): Promise<ServiceActivity> {
  return call<ServiceActivity>("service_activity");
}
/** `HourCounts` in src-tauri/src/activity.rs: what one service did in one clock hour. */
export interface HourCounts {
  readonly polls: number;
  readonly starts: number;
  readonly delivered: number;
  readonly refused: number;
  readonly errors: number;
  readonly restarts: number;
}

/** `ComponentHistory` in src-tauri/src/activity.rs: oldest hour first, the current hour last. */
export interface ComponentHistory {
  /** Unix seconds of the oldest record kept; `null` without records. */
  readonly since: number | null;
  readonly hours: readonly HourCounts[];
}

/** `ServiceHistory` in src-tauri/src/activity.rs: both services' last day, per clock hour. */
export interface ServiceHistory {
  /** Unix hour (Unix seconds / 3600) of the first bucket. */
  readonly first_hour: number;
  readonly classifier: ComponentHistory;
  readonly dispatcher: ComponentHistory;
}

/** The services' last day for the status page's history; never fails, empty without records. */
export function serviceHistory(): Promise<ServiceHistory> {
  return call<ServiceHistory>("service_history");
}
export type ServiceAction = "install" | "uninstall" | "start" | "stop" | "restart";

/** Runs every setup check once (service, classifier, active repos). */
export function setupStatus(): Promise<SetupStatus> {
  return call<SetupStatus>("setup_status");
}

/** Registers the classifier as a background service and waits until it answers. */
export function setupInstallService(): Promise<string[]> {
  return call<string[]>("setup_install_service");
}

/** Installs, starts, stops or removes one background service (`gitoodo service <action>`). */
export function setupServiceAction(service: ServiceName, action: ServiceAction): Promise<string[]> {
  return call<string[]>("setup_service_action", { service, action });
}

/**
 * Real process state of a background service in its service manager (#737): `restarting` = not
 * running right now but brought back by the service manager; `off` = stopped and switched off
 * until the next app start.
 */
export type ProcessState =
  "running" | "restarting" | "stopped" | "off" | "not_installed" | "unknown";

export interface ServiceProcess {
  readonly service: ServiceName;
  readonly state: ProcessState;
  readonly pid: number | null;
}

/** What "Quit" does with running background services (`quit_services` in the settings). */
export type QuitChoice = "ask" | "keep_running" | "stop_all";

export interface QuitRequest {
  readonly services: readonly ServiceProcess[];
  /** The orchestrator switch is off (`ControlState.paused`): running services dispatch nothing. */
  readonly paused: boolean;
  /** Why a remembered "stop everything" failed; the dialog then asks. */
  readonly error: string | null;
}

/** Answers the quit dialog: quits the app, stopping the services first for `stop_all`. */
export function quitApp(choice: Exclude<QuitChoice, "ask">, remember: boolean): Promise<void> {
  return call("quit_app", { choice, remember });
}

/** Tells the core that the typed settings are saved, so a waiting quit goes on (#1346). */
export function quitSaved(): Promise<void> {
  return call("quit_saved");
}

/** The window asks whether to discard unsaved drafts (#1386): the quit waits for the answer. */
export function quitHold(): Promise<void> {
  return call("quit_hold");
}

/** The user keeps the unsaved drafts (#1386): the waiting quit is called off. */
export function quitStay(): Promise<void> {
  return call("quit_stay");
}

/**
 * The languages the system prefers, apart from the app's own choice (#1121): the shell starts
 * with the chosen language, so `navigator.languages` names that one. Empty where unknown.
 */
export function systemLanguages(): Promise<readonly string[]> {
  return call<readonly string[]>("system_languages");
}

/** The app start's service step (#1421); `null` before it began. */
export function launchState(): Promise<LaunchState | null> {
  return call<LaunchState | null>("launch_state");
}

/** Each background service with its real process state; empty in store builds. */
export function serviceProcesses(): Promise<readonly ServiceProcess[]> {
  return call<readonly ServiceProcess[]>("service_processes");
}

/** Opens System Settings › General › Login Items, where macOS asks to allow the services (#594). */
export function openLoginItems(): Promise<void> {
  return call("open_login_items");
}

/** Opens a terminal window running `claude /login`, so the user renews an expired Claude login. */
export function claudeLogin(): Promise<void> {
  return call("claude_login");
}

/**
 * Opens a terminal window running `agent`'s own sign-in (Claude Code, Codex): at a usage limit
 * the user signs in with another account; the dispatcher follows the switch by itself.
 */
export function agentLogin(agent: AgentKind): Promise<void> {
  return call("agent_login", { agent });
}

/** Whether the app is only ad-hoc signed (a dev build): the keychain asks again after each build. */
export function adHocBuild(): Promise<boolean> {
  return call<boolean>("ad_hoc_build");
}

/** Catalog label (as in the preview) to existing label; `""` restores the catalog name. */
export function setupMapLabels(mapping: Readonly<Record<string, string>>): Promise<void> {
  return call("setup_map_labels", { mapping });
}

/** Creates the catalog labels the repo is missing; resolves to how many were created. */
export function setupCreateLabels(account: string, repo: string): Promise<number> {
  return call<number>("setup_create_labels", { account, repo });
}

/** The working copy of any repo of a known account (#430), active or not. */
export function setupLocalCopy(account: string, repo: string): Promise<ActiveRepo> {
  return call("setup_local_copy", { account, repo });
}

/** Gitoodo section in the `AGENTS.md` of a repo's local copy (#569). */
export type AgentsMdState = "missing" | "outdated" | "current";

/** State of that section; fails with `no_copy` while the local copy is not a clone of the repo. */
export function setupAgentsMdStatus(account: string, repo: string): Promise<AgentsMdState> {
  return call("setup_agents_md_status", { account, repo });
}

/** Writes the section into the local copy's `AGENTS.md`; call only after the user asked for it. */
export function setupWriteAgentsMd(account: string, repo: string): Promise<void> {
  return call("setup_write_agents_md", { account, repo });
}

/** Clones an active repo into the dispatcher's clone folder; refuses when anything is there. */
export function setupCloneRepo(account: string, repo: string): Promise<void> {
  return call("setup_clone_repo", { account, repo });
}

/**
 * Native folder picker (#592): Finder on macOS, the system dialog elsewhere. Opens at `start`
 * (`~` allowed) or its nearest existing parent; `null` when cancelled.
 */
export function chooseFolder(
  title: string,
  message: string,
  prompt: string,
  start: string | null,
): Promise<string | null> {
  return call<string | null>("choose_folder", { title, message, prompt, start });
}

/** One picked repo of an account (#755). */
export interface CopyRepo {
  readonly account: string;
  readonly repo: string;
}

/** A checkout of a picked repo found in a named folder (#755); `path` starts with `~` at home. */
export interface FoundCopy extends CopyRepo {
  readonly path: string;
}

/** A folder below the home folder that holds checkouts of `repos` picked repos (#755). */
interface SuggestedFolder {
  readonly folder: string;
  readonly repos: number;
}

/** The clone folder's volume and what the folder holds now (#755). */
export interface CloneSpace {
  readonly path: string;
  readonly free_bytes: number | null;
  readonly used_bytes: number;
  /** Above 10 GiB: Settings and the status window hint at it. */
  readonly large: boolean;
}

/** The named folders as stored (`~/…`) and the checkouts of picked repos found in them. */
export interface CopiesScan {
  readonly folders: readonly string[];
  readonly found: readonly FoundCopy[];
}

/** Picked repos with a checkout in `folders` (depth 3, matched by `origin`) (#755). */
export function copiesScan(
  folders: readonly string[],
  repos: readonly CopyRepo[],
): Promise<CopiesScan> {
  return call("copies_scan", { folders, repos });
}

/**
 * The home scan's suggestions (#755), and on macOS the folders it left out because the system asks
 * before they are opened (`guarded`), or, once searched on request, refused (`denied`, #1114).
 */
export interface HomeSuggest {
  readonly suggestions: readonly SuggestedFolder[];
  readonly guarded: readonly string[];
  readonly denied: readonly string[];
}

/**
 * Home folders holding checkouts of the picked repos: a bounded scan, offered only (#755). With
 * `guarded` the folders macOS guards are searched too, which may show its privacy prompt (#1114).
 */
export function copiesSuggest(repos: readonly CopyRepo[], guarded = false): Promise<HomeSuggest> {
  return call("copies_suggest", { repos, guarded });
}

/** Free space and size of `cloneRoot`, or of the stored clone folder for `null` (#755). */
export function copiesSpace(cloneRoot: string | null): Promise<CloneSpace> {
  return call("copies_space", { cloneRoot });
}

/** Each repo's size in KiB as the forge reports it; `null` where it does not (#755). */
export function copiesRepoSizes(account: string): Promise<Record<string, number | null>> {
  return call("copies_repo_sizes", { account });
}

/** Stores the clone folder and the checkout folders (#755). */
export function copiesApply(cloneRoot: string, projectsFolders: readonly string[]): Promise<void> {
  return call("copies_apply", { cloneRoot, projectsFolders });
}

/** Result of moving the clones to a new clone folder; `left` holds path and reason. */
export interface MovedClones {
  readonly moved: readonly string[];
  readonly left: readonly (readonly [string, string])[];
}

/** Moves the clones from `from` to `to`; clones with worktrees in use stay (#755). */
export function copiesMove(from: string, to: string): Promise<MovedClones> {
  return call("copies_move", { from, to });
}

type CloneJobState = "queued" | "running" | "done" | "failed" | "cancelled";

export interface CloneJob extends CopyRepo {
  readonly state: CloneJobState;
  readonly percent: number;
  readonly error: string | null;
}

/** Background clones of this session (#755): per repo and the size-weighted total. */
export interface ClonesStatus {
  readonly jobs: readonly CloneJob[];
  readonly percent: number;
  readonly active: boolean;
}

/** Queues background clones; at most two run at a time (#755). */
export function clonesStart(
  repos: readonly (CopyRepo & { readonly size_kb: number | null })[],
): Promise<ClonesStatus> {
  return call("clones_start", { repos });
}

export function clonesStatus(): Promise<ClonesStatus> {
  return call("clones_status", {});
}

/** Cancels one clone, or all unfinished ones without arguments; removes the partial folder. */
export function clonesCancel(account?: string, repo?: string): Promise<ClonesStatus> {
  return call("clones_cancel", { account: account ?? null, repo: repo ?? null });
}

/**
 * Sets the repo's own working copy (#427), or with `null` (or blank) goes back to the lookup. A
 * folder holding something other than this repo is refused (#592): `CmdError` of kind
 * `orchestrator` with reason `path_foreign`, `path_no_origin` or `path_not_repo`.
 */
export function setupSetLocalPath(
  account: string,
  repo: string,
  path: string | null,
): Promise<void> {
  return call("setup_set_local_path", { account, repo, path });
}

export type ReadinessItemId =
  | "token-permissions"
  // The repository's target branch exists (#2714); Gitoodo never changes the default branch.
  | "target-branch"
  | "merge-styles"
  | "delete-branch-after-merge"
  | "branch-protection"
  | "required-checks"
  | "labels"
  // The base branch rule against the autopilot's needs (#942); left out when unknown.
  | "merge-account"
  | "worker-push"
  | "reporting-checks"
  | "approvals"
  // Recommendations against unchecked merges (#2387); only where they apply.
  | "base-push"
  | "review-check"
  | "approvals-check";

type ReadinessState = "fits" | "needs-change" | "unreadable";

export type ReadinessReason =
  | "token-not-admin"
  | "target-branch-missing"
  | "method-not-allowed"
  | "no-method-allowed"
  | "branch-not-deleted"
  | "not-protected"
  | "no-required-checks"
  | "labels-missing"
  | "merge-account-not-allowed"
  | "cannot-push"
  | "check-never-reports"
  | "approvals-required"
  | "force-push-allowed"
  | "direct-push-allowed"
  | "check-not-required"
  | "unsupported"
  | "denied";

/** One line of a repo's readiness checklist (#380). */
export interface ReadinessItem {
  readonly id: ReadinessItemId;
  readonly state: ReadinessState;
  readonly reason: ReadinessReason | null;
  /** Current value or effective fallback, e.g. the merge style used instead. */
  readonly detail: string | null;
  /** Gitoodo can change it with this token (one call, idempotent). */
  readonly fixable: boolean;
}

/** The forge settings of `repo` (full name) against the recommended profile. */
export function repoReadiness(account: string, repo: string): Promise<readonly ReadinessItem[]> {
  return call<readonly ReadinessItem[]>("repo_readiness", { account, repo });
}

/** Changes one checklist item and resolves to the checklist read again. */
export function repoReadinessFix(
  account: string,
  repo: string,
  item: ReadinessItemId,
): Promise<readonly ReadinessItem[]> {
  return call<readonly ReadinessItem[]>("repo_readiness_fix", { account, repo, item });
}

/** Why the branch protection refused a merge (#942); mirrors `merge_block::BlockCause`. */
export type MergeBlockCause =
  | "merge_allowlist"
  | "check_missing"
  | "check_not_run"
  | "check_failing"
  | "approvals"
  | "outdated"
  | "unknown"
  | "unreadable"
  | "server"
  | "promise";

/** What the card of an unexplained refusal found fine (#1880); mirrors `merge_block::Fine`. */
export type MergeBlockFine = "allowlist" | "checks" | "approvals" | "up_to_date";

/** The diagnosed refusal; field names as the core writes them. */
interface MergeBlock {
  readonly cause: MergeBlockCause;
  readonly forge: ForgeKind;
  readonly branch: string;
  // The core leaves empty optional fields out (`skip_serializing_if`), so they may be missing.
  readonly rule?: string | null;
  /** The account that merges (the worker account). */
  readonly login: string;
  /** Missing when the cause is not about checks. */
  readonly checks?: readonly string[];
  /** A missing check was looked for on other recent commits too (base branch, other PRs). */
  readonly looked_elsewhere?: boolean;
  /** How often Gitoodo started CI for the head again (`check_not_run`). */
  readonly reruns?: number;
  /** The last start of CI for the head failed (`check_not_run`). */
  readonly rerun_failed?: boolean;
  /** The branch is behind its base and the house rules forbid updating it (`check_not_run`). */
  readonly behind?: boolean;
  readonly required_approvals?: number | null;
  readonly approvals?: number | null;
  /** "Allow the merge account" can fix it from the card. */
  readonly fixable: boolean;
  /** The forge page of the exact setting. */
  readonly settings_url: string;
  /** The forge's own answer to the merge, on one capped line (#1880). */
  readonly message?: string | null;
  /** What was read and found fine, for a refusal no rule explains (#1880). */
  readonly fine?: readonly MergeBlockFine[];
  /** The pull request on the forge (#1880); missing in entries written before. */
  readonly pull_url?: string;
  /** The promises a `promise` hold is about, with why each holds the merge (#2349). */
  readonly promises?: readonly {
    readonly promise: string;
    readonly unmet: "not_run" | "failed";
  }[];
  /** The head commit a `promise` hold is about; "Run the check" and "Merge anyway" apply to it (#3003). */
  readonly head?: string;
}

/** One merge that waits for a repository setting; the dispatcher writes it. */
export interface MergeBlockEntry {
  readonly account: string;
  readonly repo: string;
  readonly pull: number;
  readonly issue: number;
  readonly block: MergeBlock;
  readonly since: number;
  readonly fixed: boolean;
  /** The person asked to try the merge again now (#1880); the dispatcher takes it. */
  readonly retry?: boolean;
}

/** Every merge that waits for a repository setting (#942). */
export function mergeBlocks(): Promise<readonly MergeBlockEntry[]> {
  return call<readonly MergeBlockEntry[]>("merge_blocks");
}

/** "Allow the merge account": adds it to the rule's merge allowlist with the person's account. */
export function mergeBlockFix(
  account: string,
  repo: string,
  pull: number,
): Promise<readonly MergeBlockEntry[]> {
  return call<readonly MergeBlockEntry[]>("merge_block_fix", { account, repo, pull });
}

/** "Try again" (#1880): the dispatcher tries the merge at its next round, past its back-off. */
export function mergeBlockRetry(
  account: string,
  repo: string,
  pull: number,
): Promise<readonly MergeBlockEntry[]> {
  return call<readonly MergeBlockEntry[]>("merge_block_retry", { account, repo, pull });
}

/** "Run the check" on a merge held for promises (#3003): a worker is sent back for the head. */
export function mergeBlockPromiseRerun(
  account: string,
  repo: string,
  pull: number,
): Promise<readonly MergeBlockEntry[]> {
  return call<readonly MergeBlockEntry[]>("merge_block_promise_rerun", { account, repo, pull });
}

/** "Merge anyway" on a merge held for promises (#3003): valid for the card's head commit only. */
export function mergeBlockPromiseWaive(
  account: string,
  repo: string,
  pull: number,
): Promise<readonly MergeBlockEntry[]> {
  return call<readonly MergeBlockEntry[]>("merge_block_promise_waive", { account, repo, pull });
}

/** One step of the repo setup plan (#398, #399), in the order the core runs them. */
export type SetupStepKind =
  | "create-repo"
  | "merge-style"
  | "delete-branch-after-merge"
  | "require-gate-check"
  | "protect-base"
  /** An existing base branch rule that still lets someone push directly or force-push is
   * closed (Forgejo/Gitea). */
  | "lock-base"
  | "protect-release"
  | "labels"
  | "ci-workflow"
  | "test-guidance"
  /** A new project's local folder (#1653): the first push from it, or a clone into it. */
  | "local-copy"
  /** The new repository turned on in Gitoodo, `paused` or `active` (#1653). */
  | "activate"
  /** The separate merge account gets write access; `detail` is its login. */
  | "worker-access"
  /** Accounts Gitoodo merges with join the base branch's merge allowlist (#2528); `detail`
   * names them, comma-separated. */
  | "merge-access";

/** Why the plan leaves a profile step out. */
export type SetupSkipReason =
  | "unsupported"
  | "denied"
  | "no-ci"
  | "no-template"
  /** No runner the forge lists can take the gate workflow. */
  | "no-runner"
  /** The release branch does not exist yet: nothing to protect until it does. */
  | "no-branch"
  /** The gate check is not required: no workflow reports it. */
  | "no-workflow"
  /** The gate check is not required: writing its workflow failed in this run. */
  | "workflow-failed"
  /** The gate check is not required: the forge did not list its runners to the token. */
  | "unverified"
  /** The gate workflow waits in an open pull request into the base branch; `url` links it. */
  | "pull-open"
  /** The gate check is not required yet: its workflow comes as a pull request, and requiring
   * the check before that is merged would hold every other pull request. */
  | "workflow-pull";

/** A setup step in the plan. */
interface SetupPlanStep {
  readonly kind: SetupStepKind;
  readonly detail: string | null;
  /** The gate workflow comes as a pull request: the base branch takes no direct commit. */
  readonly via_pull?: boolean;
}

/** A profile step the plan leaves out. */
interface SetupSkip {
  readonly kind: SetupStepKind;
  readonly reason: SetupSkipReason;
  /** The forge page where it can be changed by hand, or the open pull request (`pull-open`). */
  readonly url?: string | null;
}

/** A pull request a setup step opened or found open. */
export interface SetupPull {
  readonly number: number;
  readonly url: string;
}

export interface SetupPlan {
  readonly repo_exists: boolean;
  readonly steps: readonly SetupPlanStep[];
  readonly skipped: readonly SetupSkip[];
  readonly suggestions?: readonly SetupFileSuggestion[];
}

export interface SetupFileSuggestion {
  readonly path: string;
  readonly content: string;
}

export interface SetupStepResult {
  readonly kind: SetupStepKind;
  readonly done: boolean;
  /** Error category of a failed step (`forbidden`, `not_found`, `unreachable`, …). */
  readonly error: string | null;
  /** The exact token permission the forge refused for. */
  readonly missing_permission: string | null;
  /** What went wrong in a local step (git's words), shown under its error. */
  readonly message?: string | null;
  /** Left out on purpose in this run, with the reason; neither done nor failed. */
  readonly skipped?: SetupSkipReason | null;
  /** The pull request that brings the change into a base branch that takes no direct commit. */
  readonly pull?: SetupPull | null;
  /** The forge page where the step can be done by hand, when the API could not do it. */
  readonly settings_url?: string | null;
}

/** Set for a repo that is to be created; absent when an existing repo is adopted. */
export interface NewProject {
  readonly private: boolean;
  /** The local folder (#1653): cloned into when missing or empty, pushed when it has files. */
  readonly folder?: string | null;
  /** The person confirmed the secret-looking files the folder check named. */
  readonly allow_secrets?: boolean;
  /** Turns the new repository on in Gitoodo afterwards; absent leaves it off. */
  readonly activate?: "paused" | "active" | null;
  /** The branch the new repository starts with and Gitoodo works against (#2714); absent or
   * blank is `main`. */
  readonly branch?: string | null;
}

/** Why a folder cannot become a new project's local copy (#1653). */
export type FolderRefusal = "not_folder" | "inside_repo" | "foreign" | "no_files";

/** What a chosen folder means for a new repository (#1653); checking changes nothing. */
export type FolderCheck =
  | { readonly kind: "clone" }
  | {
      readonly kind: "publish";
      /** No git repository yet: one is created. */
      readonly init: boolean;
      /** A first commit is made from the files. */
      readonly commit: boolean;
      /** Files the pushed commit holds. */
      readonly files: number;
      readonly gitignore: boolean;
      /** Secret-looking files (`.env`, keys) the first commit would take in. */
      readonly secrets: readonly string[];
      /** Files of 50 MiB or more, which many forges refuse. */
      readonly large: readonly string[];
      /** An existing repository has changes outside its commits; they stay local. */
      readonly uncommitted: boolean;
      /** The checked-out branch of an existing repository. */
      readonly branch: string | null;
    }
  | { readonly kind: "refused"; readonly reason: FolderRefusal; readonly detail: string | null };

/** What `path` would mean as the local folder of the new repo `repo` (full name). */
export function projectFolderCheck(
  account: string,
  repo: string,
  path: string,
): Promise<FolderCheck> {
  return call<FolderCheck>("project_folder_check", { account, repo, path });
}

/** The folder a new project goes to by default: the clone folder, then owner and name. */
export function projectFolderSuggest(repo: string): Promise<string> {
  return call<string>("project_folder_suggest", { repo });
}

/** The setup steps still missing for `repo` (full name); `ci` adds the gate workflow. */
export function repoSetupPlan(
  account: string,
  repo: string,
  create: NewProject | null,
  ci: boolean,
): Promise<SetupPlan> {
  return call<SetupPlan>("repo_setup_plan", { account, repo, create, ci });
}

/** Plans again and runs every missing step; safe to run twice. */
export function repoSetupApply(
  account: string,
  repo: string,
  create: NewProject | null,
  ci: boolean,
): Promise<readonly SetupStepResult[]> {
  return call<readonly SetupStepResult[]>("repo_setup_apply", { account, repo, create, ci });
}

/** Starts the dispatcher in the background unless one already answers. */
export function setupStartDispatcher(): Promise<void> {
  return call("setup_start_dispatcher");
}

/** All comments of the issue, oldest first (the snapshot carries only the latest three). */
export function getIssueComments(target: IssueTarget): Promise<readonly Comment[]> {
  return call<readonly Comment[]>("issue_comments", { ...target });
}

/**
 * Subscribes to a backend event; returns a cleanup function usable directly in `useEffect`.
 * Unsubscribing before `listen` resolved is handled.
 */
export function subscribe<N extends EventName>(
  name: N,
  handler: (payload: EventPayloads[N]) => void,
): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  listen<EventPayloads[N]>(name, handler).then(
    (fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    },
    () => {
      // Outside the Tauri webview (plain browser) there is no event bridge.
    },
  );
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** Whether a chat webhook URL is stored in the keychain; the URL itself is never returned. */
export async function getChatWebhookConfigured(): Promise<boolean> {
  const status = await call<{ configured: boolean }>("get_chat_status");
  return status.configured;
}

/** Stores the webhook URL in the keychain (write-only). */
export function setChatWebhook(url: string): Promise<void> {
  return call("set_chat_webhook", { url });
}

export function clearChatWebhook(): Promise<void> {
  return call("clear_chat_webhook");
}

/** Sends one test message in the given format; rejects with a `chat` error category. */
export function sendChatTest(kind: ChatKind): Promise<void> {
  return call("send_chat_test", { kind });
}

/** Version, commit and variant embedded by the build (#177). */
export function getBuildIdentity(): Promise<BuildIdentity> {
  return call<BuildIdentity>("build_identity");
}

/** What feedback may attach (#213); untrusted shape, reduced by `parseDiagnostics`. */
export function feedbackDiagnostics(): Promise<unknown> {
  return call<unknown>("feedback_diagnostics");
}

/** Offline, bundled agent packages. Paths and ownership come exclusively from Rust. */
export type SkillTarget = "claude" | "codex" | "shared" | "gemini";
export type SkillPackageId = "questions";
export interface SkillPackageEntry {
  readonly id: SkillPackageId;
  readonly name: string;
  readonly path: string;
  readonly state: "missing" | "current" | "outdated" | "modified" | null;
  readonly managed: boolean;
  /** The package folder is a link to another skills folder (#603). */
  readonly linked: boolean;
}
export interface SkillCatalog {
  readonly target: SkillTarget;
  readonly skills_dir: string;
  readonly access_required: boolean;
  readonly packages: readonly SkillPackageEntry[];
}
export function skillCatalog(target: SkillTarget): Promise<SkillCatalog> {
  return call("skill_catalog", { target });
}
/** Installs Gitoodo's question skill into `target` and rolls every bundled skill out again. */
export function installSkillPackage(target: SkillTarget, packageId: SkillPackageId): Promise<void> {
  return call("install_skill_package", { target, packageId });
}

/** One of Gitoodo's skills in one assistant folder (`skill_catalog::SkillState`, #995). */
interface SkillState {
  readonly name: string;
  /** `current`/`outdated`: Gitoodo's (updated by itself); `own`: the user's folder, kept. */
  readonly state: "current" | "outdated" | "own" | "missing";
}
/** One assistant's skill folder (`skill_catalog::Folder`). */
export interface SkillFolder {
  readonly target: SkillTarget;
  readonly path: string;
  /** The store build needs the user's permission for the folder first. */
  readonly access_required: boolean;
  readonly skills: readonly SkillState[];
}
export interface SkillsOverview {
  readonly folders: readonly SkillFolder[];
}
/** Gitoodo's skills per assistant folder; no network. */
export function skillsOverview(): Promise<SkillsOverview> {
  return call("skills_overview");
}
/** Rolls the skills out to every assistant folder again, then reports them. */
export function skillsRefresh(): Promise<SkillsOverview> {
  return call("skills_refresh");
}

/** One permission as Agent Desktop reports it (`agent_desktop::Permission`). */
export interface DesktopPermission {
  /** `accessibility`, `screen_recording`, `automation` (macOS) or `interactive_session` (Windows). */
  readonly name: string;
  /** `granted`, `denied`, `not_determined` or `unknown`. */
  readonly state: string;
}
/** Agent Desktop on this computer (`desktop::DesktopStatus`, #995). */
export interface DesktopStatus {
  /** `false` in the store build, which can neither run npm nor reach other computers. */
  readonly supported: boolean;
  readonly installed: string | null;
  /** Newest version on npm; `null` when the registry was not reachable. */
  readonly latest: string | null;
  /**
   * For the program the workers run under (macOS: Gitoodo Service, read as that program, #1449);
   * empty on Windows and when it could not be asked.
   */
  readonly permissions: readonly DesktopPermission[];
  /** Whether `permissions` were read as the service's program (macOS). */
  readonly checked: boolean;
  /** Missing permissions that were granted to an earlier build of the service (#1452). */
  readonly stale: readonly string[];
  /** A worker was refused for a missing permission since the last good check (#1451). */
  readonly denied: boolean;
  /** An install or update runs right now. */
  readonly busy: boolean;
  /** Why the last automatic update failed, until one succeeds. */
  readonly error: string | null;
}
/** Agent Desktop here; asks npm for the newest version. */
export function desktopStatus(): Promise<DesktopStatus> {
  return call("desktop_status");
}
/** Installs or updates Agent Desktop here with its skills; rejects with reason `desktop_install`. */
export function desktopInstall(): Promise<DesktopStatus> {
  return call("desktop_install");
}
/** Agent Desktop here without asking npm: the live check while a permission is switched on. */
export function desktopAccessCheck(): Promise<DesktopStatus> {
  return call("desktop_access_check");
}
/**
 * Asks macOS for `permission` (`accessibility`, `screen_recording`) for Gitoodo Service, the
 * program the workers run under, and opens its pane in System Settings (#1450).
 */
export function desktopPermissionRequest(permission: string): Promise<DesktopStatus> {
  return call("desktop_permission_request", { permission });
}
/** What the workers on one machine miss for desktop tests (`desktop_access::MachineAccess`). */
export interface MachineAccess {
  /** The worker machine's name; absent for this computer. */
  readonly host?: string;
  /** `accessibility`, `screen_recording` (macOS) or `interactive_session` (Windows). */
  readonly missing: readonly string[];
  /** Missing ones that were granted to an earlier build (this computer only). */
  readonly stale?: readonly string[];
  /** A worker was refused there. */
  readonly denied?: boolean;
}
/** Every machine whose workers wait for a desktop permission, for "Asked of me" (#1451). */
export function desktopAccessOverview(): Promise<readonly MachineAccess[]> {
  return call("desktop_access_overview");
}
export function chooseSkillTarget(
  target: SkillTarget,
  title: string,
  message: string,
  prompt: string,
): Promise<FolderChoice> {
  return call("choose_skill_target", { target, title, message, prompt });
}

/** The rights `mode` needs on `forge`, with the scopes behind each (for the token wizard). */
export function tokenRightsRequired(
  forge: ForgeKind,
  mode: RightsMode,
): Promise<readonly RightNeed[]> {
  return call<readonly RightNeed[]>("token_rights_required", { forge, mode });
}

/** The required rights of `mode` the stored token of `account` lacks on `repo` (full name). */
export function repoRightsCheck(
  account: string,
  repo: string,
  mode: RightsMode,
): Promise<RightsCheck> {
  return call<RightsCheck>("repo_rights_check", { account, repo, mode });
}

export interface RepositoryInstructionSource {
  readonly path: string;
  readonly text: string;
  readonly local: boolean;
}

export interface RepositoryInstructionsData {
  readonly sources: readonly RepositoryInstructionSource[];
  readonly unreadable_local: readonly string[];
}

export function repositoryInstructions(
  account: string,
  repo: string,
): Promise<RepositoryInstructionsData> {
  return invoke("repository_instructions", { account, repo });
}
