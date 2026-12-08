// Guided orchestrator setup (#276): which step is done, open or blocked, derived only from the
// checks the backend ran just now. Pure logic; nothing here is stored.

import type {
  ActivationPreview,
  AgentsMdState,
  SetupStatus,
  SkillCatalog,
  SkillTarget,
} from "../../core/api";
import type { AgentKind, DispatcherStatusReply, RepoRef } from "../../core/types";
import { agentReady, type AgentCheck } from "./agentCheck";
import { summarize } from "./labelSummary";
import { repoEnabled } from "./model";

export const SETUP_STEPS = [
  "service",
  "account",
  "labels",
  "repo",
  "local",
  "agent",
  "worker",
] as const;
export type SetupStep = (typeof SETUP_STEPS)[number];

/** `waiting`: everything is set up, the step only waits for something outside the app. */
export type StepState = "done" | "todo" | "blocked" | "waiting";

export interface SetupTarget {
  readonly account: string;
  readonly repo: string;
}

export interface SetupChecks {
  readonly status: SetupStatus;
  /** Connected accounts and how many of them need a new token. */
  readonly accounts: number;
  readonly needingToken: number;
  readonly disabled: readonly RepoRef[];
  readonly target: SetupTarget | null;
  /** Catalog labels the target repo is missing; `null` while unknown. */
  readonly missingLabels: number | null;
  readonly dispatcher: DispatcherStatusReply | null;
  /** Gitoodo section of `AGENTS.md` in the target's local copy (#569); `null` while unknown. */
  readonly agentsMd: AgentsMdState | null;
  /** The worker agent's precheck (#714); absent where it was not read. */
  readonly agent?: AgentCheck;
  /**
   * Repos adopted in this run whose local copy still waits for the user or a running clone
   * (#590); absent or 0 when there are none.
   */
  readonly copiesPending?: number;
}

/** A worker agent that is known to be missing or signed out keeps the worker step open (#714). */
function agentBlocks(agent: AgentCheck | undefined): boolean {
  return agent?.state === "not_installed" || agent?.state === "not_logged_in";
}

export function isActive(checks: Pick<SetupChecks, "status" | "disabled">, target: SetupTarget) {
  return (
    repoEnabled(checks.disabled, target.account, target.repo) &&
    checks.status.active_repos.some(
      (r) => r.account_id === target.account && r.full_name === target.repo,
    )
  );
}

/** The target's clone in the dispatcher's clone folder is there (#365). */
function cloneReady(status: SetupStatus, target: SetupTarget): boolean {
  return status.active_repos.some(
    (r) =>
      r.account_id === target.account && r.full_name === target.repo && r.clone.state === "ready",
  );
}

/**
 * The repo step is done once the target is active, the local step once the dispatcher has its
 * clone and every other repo adopted in this run has its copy or was skipped (#590), the agent step once that clone's `AGENTS.md` holds the current Gitoodo section (#569).
 */
export function deriveSteps(checks: SetupChecks): Record<SetupStep, StepState> {
  const { status, target, dispatcher } = checks;
  // The service step is only done once the services can also read every token without a
  // prompt nobody answers in the background (#601, #369).
  const service: StepState =
    status.classifier !== null && status.service !== "missing" && tokensReadable(status)
      ? "done"
      : "todo";
  const account: StepState = checks.accounts > 0 && checks.needingToken === 0 ? "done" : "todo";
  const labels: StepState =
    account !== "done"
      ? "blocked"
      : target !== null && checks.missingLabels === 0
        ? "done"
        : "todo";
  const repo: StepState =
    labels !== "done" ? "blocked" : target !== null && isActive(checks, target) ? "done" : "todo";
  const local: StepState =
    repo !== "done"
      ? "blocked"
      : target !== null && cloneReady(status, target) && (checks.copiesPending ?? 0) === 0
        ? "done"
        : "todo";
  const agent: StepState =
    local !== "done" ? "blocked" : checks.agentsMd === "current" ? "done" : "todo";
  // The worker needs the clone; the agent instructions help it but do not hold it back.
  let worker: StepState = "blocked";
  if (service === "done" && local === "done") {
    // A dispatcher the app spawned stops with it: the step wants the background service (#601).
    if (
      dispatcher?.state !== "running" ||
      !dispatcherServiceReady(status) ||
      agentBlocks(checks.agent)
    ) {
      worker = "todo";
    } else worker = (dispatcher.status?.workers ?? 0) > 0 ? "done" : "waiting";
  }
  return { service, account, labels, repo, local, agent, worker };
}

/** No service needs a keychain prompt for any account; nothing to read in the store build. */
function tokensReadable(status: SetupStatus): boolean {
  return (
    status.token_access.every((a) => a.access === "readable" || a.access === "unsupported") &&
    (status.classifier?.approvals_needed.length ?? 0) === 0
  );
}

/** The dispatcher runs as a background service where this build may install one. */
function dispatcherServiceReady(status: SetupStatus): boolean {
  return !status.services_supported || status.dispatcher_service !== "missing";
}

/** One line of the final check (#601): what is live right now and which step fixes it. */
export type ReadinessItem =
  | "classifier"
  | "tokens"
  | "polling"
  | "clone"
  | "dispatcherService"
  | "dispatcherRunning"
  | "agent";

export interface Readiness {
  readonly item: ReadinessItem;
  readonly ok: boolean;
  /** The step whose single action fixes a red item. */
  readonly fix: SetupStep;
}

/**
 * The final end-to-end check of the assistant (#601): services running, tokens readable by
 * them, the classifier polling without errors, the local copy present with a matching origin,
 * the dispatcher installed as a service and answering, and the worker agent installed and signed
 * in (#714; not in the store build, which runs no agent). "Ready" only when every item is green.
 */
export function readiness(
  checks: Pick<SetupChecks, "status" | "target" | "dispatcher" | "agent">,
): readonly Readiness[] {
  const { status, target, dispatcher } = checks;
  const classifier = status.classifier;
  const clone =
    target !== null &&
    status.active_repos.some(
      (r) =>
        r.account_id === target.account && r.full_name === target.repo && r.clone.state === "ready",
    );
  return [
    { item: "classifier", ok: classifier !== null && status.service !== "missing", fix: "service" },
    { item: "tokens", ok: tokensReadable(status), fix: "service" },
    {
      item: "polling",
      ok: classifier !== null && classifier.polled && classifier.errors.length === 0,
      fix: "account",
    },
    { item: "clone", ok: clone, fix: "local" },
    { item: "dispatcherService", ok: dispatcherServiceReady(status), fix: "worker" },
    { item: "dispatcherRunning", ok: dispatcher?.state === "running", fix: "worker" },
    ...(checks.agent === undefined || checks.agent.state === "store"
      ? []
      : [{ item: "agent" as const, ok: agentReady(checks.agent), fix: "worker" as const }]),
  ];
}

/** Where the assistant resumes: the first step that is not done, or `success` when all are. */
export function currentStep(steps: Record<SetupStep, StepState>): SetupStep | "success" {
  return SETUP_STEPS.find((step) => steps[step] !== "done") ?? "success";
}

/**
 * Repo the assistant sets up: one already active in a connected account, else the user's pick
 * while it still belongs to a connected account.
 */
export function pickTarget(
  status: SetupStatus,
  disabled: readonly RepoRef[],
  accounts: readonly string[],
  chosen: SetupTarget | null,
): SetupTarget | null {
  const active = status.active_repos.find(
    (r) => accounts.includes(r.account_id) && repoEnabled(disabled, r.account_id, r.full_name),
  );
  if (active !== undefined) return { account: active.account_id, repo: active.full_name };
  return chosen !== null && accounts.includes(chosen.account) ? chosen : null;
}

/** What the label step writes: mappings to existing labels and the catalog labels left to create. */
export interface LabelPlan {
  /** Catalog label to existing label, for `setupMapLabels`. */
  readonly mapping: Readonly<Record<string, string>>;
  readonly create: readonly string[];
}

/** `choices` maps a missing catalog label to an existing one; absent or empty means create it. */
export function planLabels(
  missing: readonly string[],
  choices: Readonly<Record<string, string>>,
): LabelPlan {
  const mapping: Record<string, string> = {};
  const create: string[] = [];
  const used = new Set<string>();
  for (const catalog of missing) {
    const existing = choices[catalog] ?? "";
    if (existing !== "" && !used.has(existing)) {
      used.add(existing);
      mapping[catalog] = existing;
    } else {
      create.push(catalog);
    }
  }
  return { mapping, create };
}

/** Existing labels still free for `catalog`: not chosen for another missing role. */
export function freeLabels(
  untouched: readonly string[],
  choices: Readonly<Record<string, string>>,
  catalog: string,
): string[] {
  const taken = new Set(
    Object.entries(choices)
      .filter(([role, name]) => role !== catalog && name !== "")
      .map(([, name]) => name),
  );
  return untouched.filter((name) => !taken.has(name));
}

/**
 * The step the wizard shows (#589): the one the user went to with Back, Next or the progress
 * bar, else the current step; once everything is done, the last step stays reachable.
 */
export function shownStep(current: SetupStep | "success", viewed: SetupStep | null): SetupStep {
  return viewed ?? (current === "success" ? "worker" : current);
}

/** The steps before and after `step` the wizard's Back and Next go to; a blocked one is `null`. */
export function neighbours(
  steps: Record<SetupStep, StepState>,
  step: SetupStep,
): { readonly back: SetupStep | null; readonly next: SetupStep | null } {
  const index = SETUP_STEPS.indexOf(step);
  const at = (i: number): SetupStep | null => {
    const candidate = SETUP_STEPS[i];
    return candidate === undefined || steps[candidate] === "blocked" ? null : candidate;
  };
  return { back: at(index - 1), next: at(index + 1) };
}

/** The step after `step` while it is blocked, so the wizard can say why Next is off (#337). */
export function blockedAfter(
  steps: Record<SetupStep, StepState>,
  step: SetupStep,
): SetupStep | null {
  const next = SETUP_STEPS[SETUP_STEPS.indexOf(step) + 1];
  return next !== undefined && steps[next] === "blocked" ? next : null;
}

/**
 * Skills folder the worker agent reads (#603): Claude Code its own, Codex and Gemini the shared
 * `~/.agents/skills` (Gitoodo then rolls it out to every assistant folder, #995).
 */
export function workerSkillTarget(kind: AgentKind): SkillTarget {
  return kind === "claude_code" ? "claude" : "shared";
}

/** The questions skill is present where the worker agent looks, managed by Gitoodo or not. */
export function workerSeesSkill(catalog: SkillCatalog): boolean {
  const [questions] = catalog.packages;
  return questions?.state != null && questions.state !== "missing";
}

/**
 * Legacy labels the migration renames to catalog names (#591, #567), as `old → new` pairs. A
 * legacy name whose catalog name exists as well is not renamed (the core skips it as `exists`),
 * so it is not counted here; [`summarize`] names those pairs separately.
 */
export function legacyRenames(
  preview: Pick<ActivationPreview, "mapped" | "to_create">,
): readonly { readonly existing: string; readonly catalog: string }[] {
  return summarize(preview).rename;
}

/**
 * Label work left in a repo (#591): catalog labels to create plus legacy labels still to be
 * renamed. The label step is only done at zero, so old names never stay beside new ones.
 */
export function labelWork(preview: Pick<ActivationPreview, "mapped" | "to_create">): number {
  return preview.to_create.length + legacyRenames(preview).length;
}
