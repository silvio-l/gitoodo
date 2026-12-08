// Who the orchestrator acts as, per forge host (#764). The choice and the forge check live in Rust
// (`src-tauri/src/worker_account.rs`, `gitoodo_core::orchestration::acting`); a new worker account
// is added through the normal token wizard, so its token only ever reaches the system store.

import { invoke, invokeStream } from "../platform/platform";
import { reportInvokeError } from "./log";
import type { ForgeKind, RightNeed } from "./types";

/** An account as the worker-account views show it (no token). */
interface AccountRef {
  readonly id: string;
  readonly label: string;
  readonly login: string;
}

/** One forge host the user works with. */
export interface WorkerHost {
  /** Key of the host, e.g. `https://codeberg.org`; pass it back to `setWorkerAccount`. */
  readonly host: string;
  /** The origin as entered for the user's account (deep links start here). */
  readonly base_url: string;
  readonly kind: ForgeKind;
  /** The user's own accounts on this host. */
  readonly people: readonly AccountRef[];
  /** The activated repositories on this host, full names. */
  readonly repos: readonly string[];
  /** The account the orchestrator writes with now. */
  readonly acting: AccountRef;
  /** It writes with the user's own account. */
  readonly personal: boolean;
  /** Accounts on this host that could be chosen. */
  readonly candidates: readonly AccountRef[];
}

export interface WorkerOverview {
  readonly hosts: readonly WorkerHost[];
  /** Existing install that still acts as the person: show the one-time recommendation. */
  readonly hint: boolean;
}

/** The worker account's access to one repository. */
export interface WorkerRepoAccess {
  readonly repo: string;
  /** The account sees the repository at all. */
  readonly visible: boolean;
  /** Rights it lacks there (all of them when not visible). */
  readonly missing: readonly RightNeed[];
}

/** Result of `check_worker_account`; never contains the token. */
export interface WorkerCheck {
  readonly login: string;
  readonly missing_scopes: readonly string[];
  readonly repos: readonly WorkerRepoAccess[];
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await (args === undefined ? invoke<T>(command) : invoke<T>(command, args));
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/** Who acts on every forge host in use, and whether the one-time hint is due. */
export function workerAccounts(): Promise<WorkerOverview> {
  return call<WorkerOverview>("worker_accounts");
}

/** Lets the orchestrator act as `account` on `host`; `null` means the user's own account. */
export function setWorkerAccount(host: string, account: string | null): Promise<WorkerOverview> {
  return call<WorkerOverview>("set_worker_account", { host, account });
}

/**
 * The other login this computer's git credential store (the keychain entry git uses) holds for
 * the forge host `host`, when that differs from the host's orchestrator account; `null` otherwise.
 * Only the login, never a secret.
 */
export function storedGitLogin(host: string): Promise<string | null> {
  return call<string | null>("worker_stored_git_login", { host });
}

/** Ends the one-time hint without changing anything. */
export function dismissWorkerHint(): Promise<void> {
  return call<undefined>("dismiss_worker_hint");
}

/** Checks the stored token of `account` as worker account: login, scopes, write access per repo. */
export function checkWorkerAccount(account: string): Promise<WorkerCheck> {
  return call<WorkerCheck>("check_worker_account", { account });
}

/** Why Gitoodo cannot create the worker account itself on a host (`worker_setup::Unavailable`). */
type CreateUnavailable = "forge" | "not_admin" | "no_admin_scope";

/** What the automatic setup would do on one host; nothing is written yet. */
export interface CreatePlan {
  readonly host: string;
  readonly kind: ForgeKind;
  /** Login of the own account that does the setup. */
  readonly admin: string;
  /** Gitoodo's id of that account (to renew its token). */
  readonly admin_id: string;
  /** `null`: the worker account can be created automatically. */
  readonly unavailable: CreateUnavailable | null;
  /** Suggested login. */
  readonly login: string;
  /** Suggested e-mail, `null` when there is no safe default. */
  readonly email: string | null;
  /** Repositories the worker account gets write access to. */
  readonly repos: readonly string[];
  /** Scopes of the worker's token. */
  readonly scopes: readonly string[];
}

/** Who holds a login on the forge. */
type LoginState = "free" | "ours" | "taken";

export interface CreateReview {
  readonly login: LoginState;
  /** An account with this login is connected in Gitoodo already. */
  readonly connected: boolean;
}

/** The steps of the automatic setup, in order. */
export type CreateStep = "user" | "access" | "token" | "merge";

/** One repository's outcome of a step (`worker_setup::RepoResult`). */
export interface RepoResult {
  readonly repo: string;
  readonly status: "done" | "unchanged" | "manual" | "failed";
  /** Done: what was granted; manual: what is left; failed: the forge's reason. */
  readonly detail: string | null;
}

export interface StepResult {
  readonly repos: readonly RepoResult[];
  readonly created: boolean;
  readonly overview: WorkerOverview | null;
}

/** What the automatic setup would do on `host`, read from the forge without writing. */
export function workerCreatePlan(host: string): Promise<CreatePlan> {
  return call<CreatePlan>("worker_create_plan", { host });
}

/** Checks login and e-mail and who holds the login; writes nothing. */
export function workerCreateReview(
  host: string,
  login: string,
  email: string,
): Promise<CreateReview> {
  return call<CreateReview>("worker_create_review", { host, login, email });
}

/** Progress of a run (`worker_create::RunEvent`). */
export type RunEvent =
  | { readonly event: "started"; readonly step: CreateStep }
  | { readonly event: "finished"; readonly step: CreateStep; readonly result: StepResult }
  | { readonly event: "failed"; readonly step: CreateStep; readonly error: unknown };

export interface RunEnd {
  /** Every step finished. */
  readonly complete: boolean;
  /** Name of the temporary admin token that could not be deleted. */
  readonly token_left: string | null;
  /** The new overview once the token step finished. */
  readonly overview: WorkerOverview | null;
}

/**
 * One-time admin rights for a run whose stored token lacks them: the own Forgejo/Gitea password
 * (Rust issues a short-lived admin token and deletes it after the run) or a pasted admin token.
 * Neither is stored; the caller clears its field after the run.
 */
export type Elevation =
  | { readonly kind: "password"; readonly password: string; readonly otp: string | null }
  | { readonly kind: "token"; readonly token: string };

/** Runs the automatic setup from step `from` on, reporting each step; may be run again. */
export function workerCreateRun(
  host: string,
  login: string,
  email: string,
  from: CreateStep,
  label: string,
  elevation: Elevation | null,
  onEvent: (event: RunEvent) => void,
): Promise<RunEnd> {
  return invokeStream<RunEnd, RunEvent>(
    "worker_create_run",
    { host, login, email, from, label, elevation },
    "onProgress",
    onEvent,
  ).catch((err: unknown) => {
    reportInvokeError("worker_create_run", err);
    throw err;
  });
}

/** `WorkerAccess` in crates/core/src/orchestration/prepare.rs. */
type PreparedAccess =
  | { readonly kind: "own" }
  | { readonly kind: "present" | "granted" | "no_admin"; readonly login: string }
  | { readonly kind: "manual"; readonly login: string; readonly detail: string }
  | { readonly kind: "failed"; readonly login: string; readonly reason: string };

/** `Labels` in crates/core/src/orchestration/prepare.rs. */
type PreparedLabels =
  | { readonly kind: "present" }
  | { readonly kind: "created"; readonly count: number }
  | { readonly kind: "no_right"; readonly missing: readonly string[] }
  | { readonly kind: "failed"; readonly created: number; readonly reason: string };

/** What switching the autopilot on in a repository set up on the forge (`Prepared`). */
export interface Prepared {
  readonly access: PreparedAccess;
  readonly labels: PreparedLabels;
}

/**
 * Prepares `account`/`repo` after the autopilot was switched on there: the worker account's write
 * access (only with admin rights in the repo) and Gitoodo's labels, for that repository only.
 */
export function prepareRepo(account: string, repo: string): Promise<Prepared> {
  return call<Prepared>("prepare_repo", { account, repo });
}

/** Gives the connected worker `account` write access from the own account (GitHub: invites and
 * accepts with the worker's token); with `repo` (`owner/name`) to that repository only. */
export function grantWorkerAccess(
  account: string,
  repo?: string,
): Promise<{ readonly repos: readonly RepoResult[] }> {
  return call<{ readonly repos: readonly RepoResult[] }>("grant_worker_access", {
    account,
    repo: repo ?? null,
  });
}
