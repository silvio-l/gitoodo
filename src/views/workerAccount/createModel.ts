// Automatic worker account (#764): the input checks, the order of the steps, how a step's result
// reads and what is left for the user. The forge calls live in Rust (`worker_create.rs`); this is
// pure, so it is tested without a forge.

import type { CmdError, ForgeKind } from "../../core/types";
import type {
  CreatePlan,
  CreateStep,
  RepoResult,
  RunEvent,
  StepResult,
} from "../../core/workerApi";
import type { MessageKey } from "../../i18n";

/** The steps in the order they run: the token last, so the account works once it is chosen. */
export const CREATE_STEPS: readonly CreateStep[] = ["user", "access", "merge", "token"];

export const STEP_TEXT: Readonly<Record<CreateStep, MessageKey>> = {
  user: "workerAccount.createStepUser",
  access: "workerAccount.createStepAccess",
  merge: "workerAccount.createStepMerge",
  token: "workerAccount.createStepToken",
};

/** Forges where Gitoodo can create the account itself (with an administrator's token). */
export function canCreateOn(kind: ForgeKind): boolean {
  return kind !== "github";
}

/** The plan allows the automatic setup. */
export function creatable(plan: CreatePlan): boolean {
  return plan.unavailable === null && canCreateOn(plan.kind);
}

/**
 * How the worker account comes about on a host: Gitoodo creates it (`auto`), Gitoodo creates it
 * after the user lends admin rights once (`elevate`: an administrator whose token lacks the admin
 * scope), or the user follows the guide (`guide`: GitHub, no administrator, plan not readable).
 */
export type SetupMode = "auto" | "elevate" | "guide";

export function setupMode(plan: CreatePlan | null): SetupMode {
  if (plan === null || !canCreateOn(plan.kind)) return "guide";
  if (plan.unavailable === null) return "auto";
  return plan.unavailable === "no_admin_scope" ? "elevate" : "guide";
}

/** How admin rights are lent once: Forgejo/Gitea by password (or a pasted token), GitLab by a
 * pasted token only. */
export function elevationWays(kind: ForgeKind): readonly ("password" | "token")[] {
  return kind === "gitea" ? ["password", "token"] : ["token"];
}

/** Per-host state as the step header sums it up; `checking` while the plan loads, `ready` once
 * a worker account acts. */
export type HostSetup = SetupMode | "checking" | "ready";

/** The step header's line: Gitoodo creates the account, the guide, all set, or nothing yet. */
export function stepStatus(hosts: readonly HostSetup[]): MessageKey | null {
  if (hosts.length === 0 || hosts.includes("checking")) return null;
  if (hosts.every((h) => h === "ready")) return "workerAccount.statusReady";
  if (hosts.some((h) => h === "auto" || h === "elevate")) return "workerAccount.statusAuto";
  return "workerAccount.statusGuide";
}

/** The one line why the guide is shown instead of the automatic card. */
export function guideReason(plan: CreatePlan | null, failed: boolean): MessageKey | null {
  if (failed) return "workerAccount.createPlanFailed";
  if (plan === null) return null;
  if (plan.kind === "github" || plan.unavailable === "forge") return "workerAccount.whyGithub";
  if (plan.unavailable === "not_admin") return "workerAccount.whyNotAdmin";
  return null;
}

/** Same rule as `worker_setup::valid_login` in the core. */
export function validLogin(login: string): boolean {
  return (
    /^[A-Za-z0-9](?:[A-Za-z0-9._-]{0,37}[A-Za-z0-9])?$/.test(login) &&
    !/[._-]{2}/.test(login) &&
    !/\.(git|atom)$/i.test(login)
  );
}

/** Same rule as `worker_setup::valid_email` in the core. */
export function validEmail(email: string): boolean {
  const at = email.indexOf("@");
  if (at <= 0 || at !== email.lastIndexOf("@") || /\s/.test(email)) return false;
  const domain = email.slice(at + 1);
  return domain.includes(".") && !domain.startsWith(".") && !domain.endsWith(".");
}

/** The first problem of the form, if any. */
export function inputProblem(login: string, email: string): "login" | "email" | null {
  if (!validLogin(login.trim())) return "login";
  if (!validEmail(email.trim())) return "email";
  return null;
}

export type StepState = "waiting" | "running" | "done" | "attention" | "failed";

export const STATE_TEXT: Readonly<Record<StepState, MessageKey>> = {
  waiting: "workerAccount.stepWaiting",
  running: "workerAccount.stepRunning",
  done: "workerAccount.stepDone",
  attention: "workerAccount.stepAttention",
  failed: "workerAccount.stepFailed",
};

/** How a step that came back reads: a failed repository fails the step (it is run again), one
 * left to the user marks it. */
export function stepOutcome(result: StepResult): StepState {
  if (result.repos.some((r) => r.status === "failed")) return "failed";
  if (result.repos.some((r) => r.status === "manual")) return "attention";
  return "done";
}

export interface RunState {
  readonly states: Readonly<Record<CreateStep, StepState>>;
  /** Per-repository results of the latest run of each step. */
  readonly repos: Readonly<Partial<Record<CreateStep, readonly RepoResult[]>>>;
}

export function initialRun(): RunState {
  return {
    states: { user: "waiting", access: "waiting", merge: "waiting", token: "waiting" },
    repos: {},
  };
}

/** The step to run next: the first one not finished. `null` when all are. */
export function nextStep(run: RunState): CreateStep | null {
  return (
    CREATE_STEPS.find((s) => run.states[s] !== "done" && run.states[s] !== "attention") ?? null
  );
}

export function withState(run: RunState, step: CreateStep, state: StepState): RunState {
  return { ...run, states: { ...run.states, [step]: state } };
}

export function withResult(run: RunState, step: CreateStep, result: StepResult): RunState {
  return {
    states: { ...run.states, [step]: stepOutcome(result) },
    repos: { ...run.repos, [step]: result.repos },
  };
}

/** The run after one progress message. */
export function withEvent(run: RunState, event: RunEvent): RunState {
  switch (event.event) {
    case "started":
      return withState(run, event.step, "running");
    case "finished":
      return withResult(run, event.step, event.result);
    case "failed":
      return withState(run, event.step, "failed");
  }
}

/** Which field a refused elevation points at, so the error is linked to it. */
export function elevationField(error: unknown): "password" | "otp" | "token" | null {
  const err = typeof error === "object" && error !== null ? (error as Partial<CmdError>) : {};
  if (err.kind !== "worker_setup") return null;
  switch (err.reason) {
    case "wrong_password":
    case "password_blocked":
      return "password";
    case "otp_required":
    case "otp_invalid":
      return "otp";
    case "token_not_admin":
    case "token_rejected":
      return "token";
    default:
      return null;
  }
}

/** Every repository outcome left for the user (manual) or failed, in step order. */
export function leftovers(run: RunState): readonly RepoResult[] {
  return CREATE_STEPS.flatMap((s) => run.repos[s] ?? []).filter(
    (r) => r.status === "manual" || r.status === "failed",
  );
}

/** One leftover in words. */
export function leftoverText(r: RepoResult): { key: MessageKey; vars: Record<string, string> } {
  if (r.status === "failed") {
    return { key: "workerAccount.repoFailed", vars: { repo: r.repo, reason: r.detail ?? "" } };
  }
  const key: MessageKey =
    r.detail === "accept_invitation"
      ? "workerAccount.repoAcceptInvitation"
      : r.detail === "merge_nobody"
        ? "workerAccount.repoMergeNobody"
        : "workerAccount.repoMergeRule";
  return { key, vars: { repo: r.repo } };
}

/** The text of a failed command: the setup's own reasons first, the forge's reason kept. */
export function setupErrorText(
  error: unknown,
  login: string,
): {
  key: MessageKey;
  vars: Record<string, string>;
} {
  const err = typeof error === "object" && error !== null ? (error as Partial<CmdError>) : {};
  const message = typeof err.message === "string" ? err.message : "";
  if (err.kind === "keychain") return { key: "workerAccount.errKeychain", vars: {} };
  if (err.kind !== "worker_setup") return { key: "workerAccount.errUnknown", vars: {} };
  switch (err.reason) {
    case "login_taken":
      return { key: "workerAccount.createLoginTaken", vars: { login } };
    case "invalid_login":
      return { key: "workerAccount.createLoginInvalid", vars: {} };
    case "invalid_email":
      return { key: "workerAccount.createEmailInvalid", vars: {} };
    case "forbidden":
      return { key: "workerAccount.errForbidden", vars: {} };
    case "token_rejected":
      return { key: "workerAccount.errRejected", vars: {} };
    case "unreachable":
      return { key: "workerAccount.errUnreachable", vars: {} };
    case "otp_required":
      return { key: "workerAccount.errOtpRequired", vars: {} };
    case "otp_invalid":
      return { key: "workerAccount.errOtpInvalid", vars: {} };
    case "wrong_password":
      return { key: "workerAccount.errWrongPassword", vars: {} };
    case "password_blocked":
      return { key: "workerAccount.errPasswordBlocked", vars: {} };
    case "token_not_admin":
      return { key: "workerAccount.errTokenNotAdmin", vars: {} };
    default:
      return { key: "workerAccount.errForge", vars: { message } };
  }
}

/** The token wizard's admin-scope line for the own account (#764). */
export function adminScopeText(kind: ForgeKind, scope: "optional" | "needed"): MessageKey {
  if (kind === "gitlab") {
    return scope === "needed"
      ? "workerAccount.adminScopeNeededGitlab"
      : "workerAccount.adminScopeOptionalGitlab";
  }
  return scope === "needed" ? "workerAccount.adminScopeNeeded" : "workerAccount.adminScopeOptional";
}
