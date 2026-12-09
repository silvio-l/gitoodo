// View model of the "new project / adopt repo" flow (#399): the core's plan and step results
// as lines of one checklist, plus the input checks that run before any forge call.

import type {
  FolderCheck,
  FolderRefusal,
  SetupPlan,
  SetupPull,
  SetupSkipReason,
  SetupStepKind,
  SetupStepResult,
} from "../../core/api";
import type { MessageKey } from "../../i18n";
import { recommendedSteps } from "./recommendedSettings";

export type SetupMode = "new" | "adopt";

/**
 * `create` and `change` are planned, `after` follows once a new repo exists, `skipped` is left
 * out with a reason, `done` and `failed` are results of a run.
 */
export type SetupTone = "create" | "change" | "after" | "skipped" | "done" | "failed";

export interface SetupLine {
  readonly kind: SetupStepKind;
  readonly tone: SetupTone;
  readonly detail: string | null;
  readonly reason: SetupSkipReason | null;
  readonly error: string | null;
  readonly missingPermission: string | null;
  /** What went wrong in a local step, in git's words. */
  readonly message: string | null;
  /** The gate workflow comes as a pull request: the base branch takes no direct commit. */
  readonly viaPull: boolean;
  /** The pull request a run opened (or found open) for the step. */
  readonly pull: SetupPull | null;
  /** A forge page to open: where to change the step by hand, or the open pull request. */
  readonly url: string | null;
}

const line = (kind: SetupStepKind, tone: SetupTone, over: Partial<SetupLine> = {}): SetupLine => ({
  kind,
  tone,
  detail: null,
  reason: null,
  error: null,
  missingPermission: null,
  message: null,
  viaPull: false,
  pull: null,
  url: null,
  ...over,
});

const STEP_NAMES: Readonly<Record<SetupStepKind, MessageKey>> = {
  "create-repo": "projectSetup.stepCreateRepo",
  "merge-style": "projectSetup.stepMergeStyle",
  "delete-branch-after-merge": "projectSetup.stepDeleteBranch",
  "require-gate-check": "projectSetup.stepRequireGate",
  "protect-base": "projectSetup.stepProtectBase",
  "lock-base": "projectSetup.stepLockBase",
  "protect-release": "projectSetup.stepProtectRelease",
  labels: "projectSetup.stepLabels",
  "ci-workflow": "projectSetup.stepCi",
  "test-guidance": "projectSetup.stepTestGuidance",
  "local-copy": "projectSetup.stepLocalCopy",
  activate: "projectSetup.stepActivate",
  "worker-access": "projectSetup.stepWorkerAccess",
  "merge-access": "projectSetup.stepMergeAccess",
};

/** The name of a setup step, shared by the project page and the chat's proposal card. */
export function stepNameKey(kind: SetupStepKind): MessageKey {
  return STEP_NAMES[kind];
}

const LOCAL: ReadonlySet<SetupStepKind> = new Set(["local-copy", "activate"]);

/**
 * The plan as checklist lines: steps first, in run order, then what is skipped. A repo that does
 * not exist yet shows its creation and, below it, what follows once it is there: a folder with
 * files is pushed right after the creation (`fills`), an empty one is cloned into at the end,
 * and the activation comes last (#1653).
 */
export function planLines(plan: SetupPlan, ci: boolean, fills = false): readonly SetupLine[] {
  // On a repo that does not exist yet, only its creation is planned now; the merge account's
  // access the core plans with it follows once the repo is there.
  const now = (kind: SetupStepKind) => plan.repo_exists || kind === "create-repo";
  const forge = plan.steps
    .filter((s) => !LOCAL.has(s.kind) && now(s.kind))
    .map((s) =>
      line(s.kind, s.kind === "create-repo" ? "create" : "change", {
        detail: s.detail,
        viaPull: s.via_pull === true,
      }),
    );
  const later = plan.steps
    .filter((s) => !LOCAL.has(s.kind) && !now(s.kind))
    .map((s) => line(s.kind, "after", { detail: s.detail }));
  const local = (kind: SetupStepKind) =>
    plan.steps
      .filter((s) => s.kind === kind)
      .map((s) => line(s.kind, "after", { detail: s.detail }));
  const after = plan.repo_exists
    ? []
    : [...recommendedSteps(ci), "test-guidance" as const].map((kind) => line(kind, "after"));
  const skipped = plan.skipped.map((s) =>
    line(s.kind, "skipped", { reason: s.reason, url: s.url ?? null }),
  );
  const copy = local("local-copy");
  return [
    ...forge,
    ...(fills ? copy : []),
    ...after,
    ...later,
    ...(fills ? [] : copy),
    ...local("activate"),
    ...skipped,
  ];
}

/** A step the run left out on purpose, with its reason (no runner, no workflow, …). */
const skippedIn = (r: SetupStepResult): SetupSkipReason | null =>
  r.done ? null : (r.skipped ?? null);

/**
 * Every step a run reported, with its error category and missing permission; a step left out
 * on purpose (the gate check without a workflow that reports it) says why instead.
 */
export function resultLines(results: readonly SetupStepResult[]): readonly SetupLine[] {
  return results.map((r) => {
    const reason = skippedIn(r);
    if (reason !== null) return line(r.kind, "skipped", { reason, url: r.settings_url ?? null });
    return line(r.kind, r.done ? "done" : "failed", {
      error: r.done ? null : r.error,
      missingPermission: r.done ? null : r.missing_permission,
      message: r.done ? null : (r.message ?? null),
      pull: r.pull ?? null,
      url: r.pull?.url ?? (r.done ? null : (r.settings_url ?? null)),
    });
  });
}

/** Done steps of all that ran; steps left out on purpose count as neither. */
export function resultSummary(results: readonly SetupStepResult[]): {
  readonly done: number;
  readonly total: number;
} {
  const ran = results.filter((r) => skippedIn(r) === null);
  return { done: ran.filter((r) => r.done).length, total: ran.length };
}

/** Why the CI gate workflow cannot be added to this repo, or null when nothing speaks against it. */
export function ciBlocked(plan: SetupPlan | null): SetupSkipReason | null {
  return plan?.skipped.find((s) => s.kind === "ci-workflow")?.reason ?? null;
}

export type NameProblem = "empty" | "invalid" | "too-long";

/** The same rule the backend applies to every path segment, checked before any forge call. */
export function nameProblem(name: string): NameProblem | null {
  if (name.length === 0) return "empty";
  if (name.length > 100) return "too-long";
  if (name === "." || name === ".." || !/^[A-Za-z0-9._-]+$/.test(name)) return "invalid";
  return null;
}

/**
 * A branch name the forge accepts, checked before any forge call (the same rule the backend
 * applies): blank is fine and means `main`; no blanks, `..`, `~^:?*[\`, no leading `-`, `.` or `/`,
 * no trailing `/`, `.` or `.lock`.
 */
export function branchProblem(branch: string): NameProblem | null {
  const name = branch.trim();
  if (name === "") return null;
  if (name.length > 255) return "too-long";
  if (
    Array.from(name).some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127) ||
    /[\s~^:?*[\\]/.test(name) ||
    /^[-./]|[/.]$|\.lock$|\.\.|\/\/|@\{/.test(name) ||
    name === "@"
  ) {
    return "invalid";
  }
  return null;
}

/** An owner may be a nested group (`team/sub`); each segment follows the name rule. */
export function ownerProblem(owner: string): NameProblem | null {
  const trimmed = owner.trim();
  if (trimmed.length === 0) return "empty";
  for (const part of trimmed.split("/")) {
    const problem = nameProblem(part);
    if (problem !== null) return problem === "empty" ? "invalid" : problem;
  }
  return null;
}

/** `owner/name` from the two inputs, without surrounding blanks. */
export function fullName(owner: string, name: string): string {
  return `${owner.trim()}/${name.trim()}`;
}

const STEP_ERRORS: Readonly<Record<string, MessageKey>> = {
  unauthorized: "projectSetup.errUnauthorized",
  forbidden: "projectSetup.errForbidden",
  not_found: "projectSetup.errNotFound",
  rate_limited: "projectSetup.errRateLimited",
  unreachable: "projectSetup.errUnreachable",
  tls: "projectSetup.errTls",
  server_error: "projectSetup.errServer",
  rejected: "projectSetup.errRejected",
  decode: "projectSetup.errDecode",
  invalid_url: "projectSetup.errInvalidUrl",
  // The local folder (#1653).
  folder_not_folder: "projectSetup.folderNotFolder",
  folder_inside_repo: "projectSetup.folderInsideRepo",
  folder_foreign: "projectSetup.folderForeign",
  folder_no_files: "projectSetup.folderNoFiles",
  folder_secrets: "projectSetup.errSecrets",
  push_rejected: "projectSetup.errPushRejected",
  git_failed: "projectSetup.errGit",
  clone_failed: "projectSetup.errClone",
  clone_exists: "projectSetup.errCloneExists",
  store: "projectSetup.errStore",
  // The merge account's access.
  accept_invitation: "projectSetup.errAcceptInvitation",
  unsupported: "projectSetup.skipUnsupported",
};

/** Translated text of a failed step's error category; unknown categories read as "failed". */
export function stepErrorKey(error: string | null): MessageKey {
  return (error === null ? undefined : STEP_ERRORS[error]) ?? "projectSetup.errFailed";
}

const PLAN_ERRORS: Readonly<Record<string, MessageKey>> = {
  token_rejected: "projectSetup.errUnauthorized",
  token_forbidden: "projectSetup.errForbidden",
  forge_unreachable: "projectSetup.errUnreachable",
  tls: "projectSetup.errTls",
  rate_limited: "projectSetup.errRateLimited",
  server_error: "projectSetup.errServer",
  unexpected_response: "projectSetup.errDecode",
  forge_failure: "projectSetup.errInvalidName",
  unknown_account: "projectSetup.errUnknownAccount",
};

const REFUSAL: Readonly<Record<FolderRefusal, MessageKey>> = {
  not_folder: "projectSetup.folderNotFolder",
  inside_repo: "projectSetup.folderInsideRepo",
  foreign: "projectSetup.folderForeign",
  no_files: "projectSetup.folderNoFiles",
};

/** Why a folder cannot be the new project's local copy. */
export function refusalKey(reason: FolderRefusal): MessageKey {
  return REFUSAL[reason];
}

/**
 * Translated text of a refused plan or run; `not_found` depends on what was asked for. A folder
 * the run refused (`orchestrator` / `folder_refused`) names its reason in the message.
 */
export function planErrorKey(
  kind: string,
  mode: SetupMode,
  reason?: string,
  message?: string,
): MessageKey {
  if (kind === "not_found") {
    return mode === "adopt" ? "projectSetup.errRepoNotFound" : "projectSetup.errOwnerNotFound";
  }
  if (kind === "orchestrator" && reason === "folder_refused") {
    return message !== undefined && message in REFUSAL
      ? REFUSAL[message as FolderRefusal]
      : "projectSetup.folderRefused";
  }
  if (kind === "orchestrator" && reason === "cli_missing") return "projectSetup.errCliMissing";
  return PLAN_ERRORS[kind] ?? "projectSetup.errFailed";
}

/** Where the folder choice stands; `blocked` keeps "apply" disabled until resolved. */
export type FolderState =
  | { readonly state: "none" }
  | { readonly state: "checking" }
  | { readonly state: "failed" }
  | { readonly state: "checked"; readonly check: FolderCheck };

/**
 * Whether the folder lets the run start: no folder, a clone, or files whose secret-looking ones
 * the person confirmed. A refused, unchecked or failed check blocks.
 */
export function folderBlocks(folder: FolderState, secretsConfirmed: boolean): boolean {
  if (folder.state === "none") return false;
  if (folder.state !== "checked") return true;
  const { check } = folder;
  if (check.kind === "refused") return true;
  return check.kind === "publish" && check.secrets.length > 0 && !secretsConfirmed;
}

/** The folder step pushes the folder's files (and so runs right after the creation). */
export function folderFills(folder: FolderState): boolean {
  return folder.state === "checked" && folder.check.kind === "publish";
}
