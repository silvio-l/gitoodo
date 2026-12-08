// Completing a release and its automation steps (release management rules 9 and 10, #1145), and
// the release session by hand (rule 11, #1146). The core plans, runs and reads the forge; the
// window shows the plan, confirms irreversible steps with a single-use token that only lives in
// the app process, follows the run and starts the session.

import { invoke } from "../platform/platform";
import { reportInvokeError } from "./log";
import type { OwnSession } from "./agentSession";
import type { AgentKind, SessionWorkspace } from "./types";

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await (args === undefined ? invoke<T>(command) : invoke<T>(command, args));
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/** One automation step of a repository's release (`ReleaseStep` in release_run.rs). */
export type ReleaseStep =
  | { readonly kind: "close_milestone" }
  | { readonly kind: "notes"; readonly changelog?: string }
  | { readonly kind: "create_tag"; readonly message?: string }
  | { readonly kind: "create_release"; readonly draft: boolean }
  | {
      readonly kind: "command";
      readonly name: string;
      readonly command: string;
      readonly timeout_secs: number;
      readonly irreversible: boolean;
    };

export type ReleaseStepKind = ReleaseStep["kind"];

/** A problem of the steps; `step` is the index, `null` for the list as a whole. */
export interface StepProblem {
  readonly step: number | null;
  readonly field: string;
  readonly code: string;
  readonly message: string;
}

export interface ReleaseSteps {
  readonly steps: readonly ReleaseStep[];
  /** They are the defaults; the repository has none of its own. */
  readonly defaults: boolean;
}

export type ReleaseStepsSave =
  | { readonly outcome: "saved"; readonly steps: readonly ReleaseStep[] }
  | { readonly outcome: "invalid"; readonly problems: readonly StepProblem[] };

interface MilestoneRef {
  readonly id: number;
  readonly title: string;
}

/** Where the still open issues of a release go when it completes. */
export type MoveOpen =
  { readonly to: "milestone"; readonly id: number } | { readonly to: "next_label" };

/** What to do with a version's tag that is on another commit (`TagChoice` in release_run.rs). */
export type TagChoice = "use_existing" | "replace";

export interface CompleteRequest {
  readonly milestone: number;
  readonly version: string;
  readonly commit?: string;
  readonly move_open?: MoveOpen;
  readonly tag?: TagChoice;
}

/** A version's tag that is on another commit than the one to release (`TagTaken`). */
export interface TagTaken {
  readonly tag: string;
  readonly commit: string;
  readonly wanted: string;
  /** When the tag was made (RFC 3339), if the forge says. */
  readonly date: string | null;
  /** Commits the release's commit has that the tag's has not; 0: a later or unrelated commit. */
  readonly behind: number | null;
  /** Its forge release: then the tag is published and only another version helps. */
  readonly release: { readonly draft: boolean; readonly html_url: string } | null;
}

/** How a run goes on at a step that met a taken tag (`TagResolution`). */
export type TagResolution =
  | { readonly choice: "next_version"; readonly version: string }
  | { readonly choice: "use_existing" }
  | { readonly choice: "replace" };

interface OpenIssue {
  readonly number: number;
  readonly title: string;
}

interface NoteItem {
  readonly kind: "issue" | "pull";
  readonly number: number;
  readonly title: string;
  readonly html_url: string;
  readonly group: "breaking" | "features" | "fixes" | "other";
}

interface PlannedStep {
  readonly step: ReleaseStep;
  readonly irreversible: boolean;
  readonly summary: string;
}

export interface ReleasePlan {
  readonly account: string;
  readonly repo: string;
  readonly milestone: MilestoneRef;
  readonly version: string;
  readonly tag: string;
  readonly base: string | null;
  readonly commit: string | null;
  readonly steps: readonly PlannedStep[];
  readonly items: readonly NoteItem[];
  readonly moving: readonly OpenIssue[];
  readonly move_to: MoveOpen | null;
  readonly notes: string;
  readonly needs_confirmation: boolean;
  readonly tag_choice?: TagChoice | null;
  readonly tag_taken?: TagTaken | null;
  readonly replaces?: string | null;
}

/** Why a release cannot be completed (now). */
export type Refusal =
  | { readonly reason: "milestone_not_found" }
  | { readonly reason: "not_a_release"; readonly title: string }
  | { readonly reason: "closed"; readonly title: string }
  | { readonly reason: "bad_version"; readonly message: string }
  | { readonly reason: "bad_commit"; readonly message: string }
  | {
      readonly reason: "open_issues";
      readonly open: readonly OpenIssue[];
      readonly targets: readonly MilestoneRef[];
    }
  | { readonly reason: "bad_target"; readonly message: string }
  | { readonly reason: "invalid_steps"; readonly problems: readonly StepProblem[] }
  | { readonly reason: "already_completed"; readonly run: string }
  | { readonly reason: "no_base"; readonly message: string }
  | { readonly reason: "needs_confirmation"; readonly steps: readonly string[] }
  | { readonly reason: "run_not_found" }
  | { readonly reason: "busy" }
  | { readonly reason: "not_retryable"; readonly message: string }
  | { readonly reason: "tag_taken"; readonly taken: TagTaken; readonly next: string | null }
  | { readonly reason: "missing_rights"; readonly rights: readonly RightGap[] };

/** A right the token lacks for a release (`rights.issues`, `rights.releases`), with what grants it. */
interface RightGap {
  readonly key: string;
  readonly need: string;
}

export type CompletePreview =
  | { readonly outcome: "plan"; readonly plan: ReleasePlan; readonly token: string | null }
  | { readonly outcome: "refused"; readonly refusal: Refusal };

export type StepState = "pending" | "running" | "done" | "failed" | "skipped";
export type RunStatus = "pending" | "running" | "failed" | "done";

export interface StepRun {
  readonly step: ReleaseStep;
  readonly irreversible: boolean;
  readonly summary: string;
  readonly state: StepState;
  readonly result: string;
  readonly output?: string;
  readonly link?: string | null;
  readonly attempts: number;
  /** The step met the version's tag on another commit; retrying alone cannot help. */
  readonly conflict?: { readonly taken: TagTaken; readonly next: string | null } | null;
}

export interface ReleaseRun {
  readonly id: string;
  readonly event: {
    readonly account: string;
    readonly repo: string;
    readonly milestone: MilestoneRef;
    readonly version: string;
    readonly tag: string;
    readonly at: string;
    /** The completion paused the repository's autopilot ("Danach: Autopilot anhalten"). */
    readonly paused_autopilot?: boolean;
  };
  readonly steps: readonly StepRun[];
  readonly status: RunStatus;
  readonly updated_at: string;
}

export type RunStart =
  | { readonly outcome: "started"; readonly run: ReleaseRun }
  | { readonly outcome: "refused"; readonly refusal: Refusal };

/** A run after a look at the forge or a discard, or why nothing changed. */
export type RunChange =
  | { readonly outcome: "changed"; readonly run: ReleaseRun }
  | { readonly outcome: "refused"; readonly refusal: Refusal };

/** The automation steps of `repo` (the defaults when it has none of its own). */
export function releaseSteps(account: string, repo: string): Promise<ReleaseSteps> {
  return call<ReleaseSteps>("release_steps", { account, repo });
}

/** Stores the steps of `repo`; `null` goes back to the defaults. */
export function setReleaseSteps(
  account: string,
  repo: string,
  steps: readonly ReleaseStep[] | null,
): Promise<ReleaseStepsSave> {
  return call<ReleaseStepsSave>("set_release_steps", { account, repo, steps });
}

/** What completing would do, with the token that confirms exactly this plan once. */
export function releaseCompletePreview(
  account: string,
  repo: string,
  request: CompleteRequest,
): Promise<CompletePreview> {
  return call<CompletePreview>("release_complete_preview", { account, repo, request });
}

/**
 * What the repository's autopilot does once the release is completed: it stops until the person
 * starts the next release, or it goes straight on with it.
 */
export type AfterRelease = "pause" | "continue";

/**
 * Completes the release; its steps go on in the background. With `after` "pause" (also when it
 * is left out) an active autopilot of the repository is paused before the steps run.
 */
export function releaseComplete(
  account: string,
  repo: string,
  request: CompleteRequest,
  token: string | null,
  after?: AfterRelease,
): Promise<RunStart> {
  return call<RunStart>("release_complete", {
    account,
    repo,
    request,
    token,
    ...(after === undefined ? {} : { after }),
  });
}

/** The release runs, newest first; with `account` and `repo` only that repository's. */
export function releaseRuns(account?: string, repo?: string): Promise<ReleaseRun[]> {
  return call<ReleaseRun[]>("release_runs", { account: account ?? null, repo: repo ?? null });
}

/** A token that confirms going on into the irreversible steps of run `id`. */
export function releaseRunConfirmation(id: string): Promise<string | null> {
  return call<string | null>("release_run_confirmation", { id });
}

/** Runs step `step` of run `id` again and goes on after it. */
export function releaseRunRetry(id: string, step: number, token: string | null): Promise<RunStart> {
  return call<RunStart>("release_run_retry", { id, step, token });
}

/** Goes past step `step` of run `id`. */
export function releaseRunSkip(id: string, step: number, token: string | null): Promise<RunStart> {
  return call<RunStart>("release_run_skip", { id, step, token });
}

/** Goes on at step `step` of run `id`, which met a taken tag, with the user's `choice`. */
export function releaseRunResolve(
  id: string,
  step: number,
  choice: TagResolution,
  token: string | null,
): Promise<RunStart> {
  return call<RunStart>("release_run_resolve", { id, step, choice, token });
}

/** Looks at the forge again for the failed tag or release step of run `id`. Writes nothing. */
export function releaseRunCheck(id: string): Promise<RunChange> {
  return call<RunChange>("release_run_check", { id });
}

/**
 * Discards run `id` (failed or waiting): it leaves the list, nothing on the forge is undone; with
 * `reopen` the milestone it closed opens again.
 */
export function releaseRunDiscard(id: string, reopen: boolean): Promise<RunChange> {
  return call<RunChange>("release_run_discard", { id, reopen });
}

/** A release session runs a coding agent on the task, or the person's own shell. */
export type ReleaseSessionMode = "agent" | "terminal";

/** The release task of a repository (`ReleaseSessionTask` in src-tauri/src/release_session.rs). */
export interface ReleaseSessionTask {
  readonly task: string;
  /** It is the default; the repository has none of its own. */
  readonly default: boolean;
  /** The default task, for going back to it. */
  readonly default_task: string;
}

/** The release task of `repo`. */
export function releaseSessionTask(account: string, repo: string): Promise<ReleaseSessionTask> {
  return call<ReleaseSessionTask>("release_session_task", { account, repo });
}

/** Stores the release task of `repo`; `null` or an empty text goes back to the default. */
export function setReleaseSessionTask(
  account: string,
  repo: string,
  task: string | null,
): Promise<ReleaseSessionTask> {
  return call<ReleaseSessionTask>("set_release_session_task", { account, repo, task });
}

/**
 * Opens a release session for release `milestone` of `repo`; one that still runs for the release
 * comes back instead of a second.
 */
export function releaseSessionStart(
  account: string,
  repo: string,
  milestone: number,
  mode: ReleaseSessionMode,
  workspace: SessionWorkspace,
  agent: AgentKind | null,
  task: string | null,
): Promise<OwnSession> {
  return call<OwnSession>("release_session_start", {
    account,
    repo,
    milestone,
    mode,
    workspace,
    agent,
    task,
  });
}

/** The step kinds in the order the editor offers them. */
export const STEP_KINDS: readonly ReleaseStepKind[] = [
  "close_milestone",
  "notes",
  "create_tag",
  "create_release",
  "command",
];

/** Kinds that can still be added: every built-in step once, commands any number of times. */
export function addableKinds(steps: readonly ReleaseStep[]): ReleaseStepKind[] {
  return STEP_KINDS.filter((kind) => kind === "command" || !steps.some((s) => s.kind === kind));
}

/** A new step of `kind` with the core's defaults. */
export function newStep(kind: ReleaseStepKind): ReleaseStep {
  switch (kind) {
    case "close_milestone":
      return { kind };
    case "notes":
      return { kind };
    case "create_tag":
      return { kind };
    case "create_release":
      return { kind, draft: true };
    case "command":
      return { kind, name: "", command: "", timeout_secs: 600, irreversible: true };
  }
}

/** Whether `step` cannot be undone; the core asks for the confirmation then. */
export function stepIrreversible(step: ReleaseStep): boolean {
  switch (step.kind) {
    case "create_tag":
    case "create_release":
      return true;
    case "command":
      return step.irreversible;
    default:
      return false;
  }
}

/** The run of a release that is not done yet, newest first; done ones only shortly after. */
export function activeRuns(
  runs: readonly ReleaseRun[],
  now: number,
  keepDoneMs: number,
): ReleaseRun[] {
  return runs.filter(
    (run) => run.status !== "done" || now - Date.parse(run.updated_at) < keepDoneMs,
  );
}

/** The first step that failed, or the one that runs. */
export function currentStep(run: ReleaseRun): number {
  const failed = run.steps.findIndex((s) => s.state === "failed");
  if (failed >= 0) return failed;
  const running = run.steps.findIndex((s) => s.state === "running" || s.state === "pending");
  return running >= 0 ? running : run.steps.length - 1;
}

/** The failed step whose tag is taken, with its facts; `null` when the run is not stuck there. */
export function takenStep(
  run: ReleaseRun,
): { readonly index: number; readonly taken: TagTaken; readonly next: string | null } | null {
  if (run.status !== "failed") return null;
  const index = currentStep(run);
  const conflict = run.steps[index]?.conflict;
  return conflict == null ? null : { index, taken: conflict.taken, next: conflict.next };
}

/** Whether the run waits or failed, so it can be discarded. */
export function discardable(run: ReleaseRun): boolean {
  return run.status === "failed" || run.status === "pending";
}

/** Whether the run's own step closed the milestone (it may be reopened when discarding). */
export function closedMilestone(run: ReleaseRun): boolean {
  return run.steps.some((s) => s.step.kind === "close_milestone" && s.state === "done");
}

/** The tag can still be used or moved: it has no forge release. */
export function tagMovable(taken: TagTaken): boolean {
  return taken.release === null;
}

/** Irreversible steps that still lie ahead from `from` on (they need the confirmation). */
export function irreversibleAhead(run: ReleaseRun, from: number): ReleaseStep[] {
  return run.steps
    .slice(from)
    .filter((s) => s.irreversible && (s.state === "pending" || s.state === "failed"))
    .map((s) => s.step);
}
