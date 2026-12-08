// First-run onboarding: which step shows when, skipping, resuming and completion. The progress is
// stored in the settings (`onboarding`), so a fresh profile starts over and a restart resumes.

import type { OnboardingState, RepoRef } from "../../core/types";

/**
 * `repos` (#617): which repos of the connected accounts Gitoodo reads. `mode` (#569): orchestrator
 * or direct, right after the welcome, because Gitoodo is above all the orchestrator and the later
 * texts follow from that choice; orchestrator hands over to the setup assistant at the end.
 * `copies` (#755): where the working copies live and which checkouts exist, before anything is
 * cloned; orchestrator mode only. `workers` (#750): this machine always runs workers; how many at
 * once, its name for `host:` labels and the unknown labels of the picked repos, after accounts and
 * repos; orchestrator mode only.
 * `worker` (#764): who the orchestrator acts as per forge host, before the services start.
 * `work` (#337): which repos Gitoodo works in (none ticked by default) and how many workers run at
 * once; `first` (#337): what happens next, live, with a way to the first job.
 */
export const STEPS = [
  "language",
  "mode",
  "account",
  "repos",
  "copies",
  "worker",
  "work",
  "orchestrator",
  "workers",
  "first",
  "notifications",
  "autostart",
  "usage",
] as const;

export type Step = (typeof STEPS)[number];

const LAST = STEPS.length - 1;

/** Progress of a run started again from the settings: the full flow from the first step. */
export const RESTART: OnboardingState = { done: false, step: 0 };

/** Stored when a run started again from Help or the settings is closed early (#337). */
export const FINISHED: OnboardingState = { done: true, step: LAST };

/**
 * Shown on first launch (no progress stored and no account) and whenever no account exists.
 * Files from before onboarding existed (`null`) with accounts count as finished.
 */
export function shouldShow(state: OnboardingState | null | undefined, accounts: number): boolean {
  if (accounts === 0) return true;
  return state != null && !state.done;
}

/** Steps of this run: the full flow, or only the account after a finished run lost its accounts. */
export function stepsFor(state: OnboardingState | null | undefined): readonly Step[] {
  return state?.done === true ? ["account"] : STEPS;
}

/** Index into `stepsFor(state)` to resume at; out-of-range stored values start over. */
export function resumeIndex(state: OnboardingState | null | undefined): number {
  if (state == null || state.done) return 0;
  return Number.isInteger(state.step) && state.step >= 0 && state.step <= LAST ? state.step : 0;
}

/** Result of leaving a step forward, by "next" or "skip" alike. */
export interface Advance {
  /** Index of the following step, or `null` when the run is over. */
  readonly index: number | null;
  /** Progress to store. */
  readonly state: OnboardingState;
}

/** Next step after `index`; after the last one the run is over and stays finished. */
export function advance(state: OnboardingState | null | undefined, index: number): Advance {
  const steps = stepsFor(state);
  const following = index + 1;
  if (state?.done === true || following >= steps.length) {
    return { index: null, state: { done: true, step: LAST } };
  }
  return { index: following, state: { done: false, step: following } };
}

/** Step before `index`; the first step stays. */
export function previous(index: number): number {
  return Math.max(0, index - 1);
}

/**
 * Where the app opens after the run: the setup assistant once orchestrator mode was chosen in it,
 * unless the orchestrator step already set everything up.
 */
export function handoff(
  steps: readonly Step[],
  mode: "direct" | "orchestrator" | undefined,
  setUp = false,
): "setup" | null {
  return steps.includes("mode") && mode === "orchestrator" && !setUp ? "setup" : null;
}

/**
 * Steps only orchestrator mode runs: the working copies (#755), the worker account (#764), the
 * repos to work in (#337), the setup itself, this machine's workers (#750) and the first job.
 */
const ORCHESTRATOR_ONLY: readonly Step[] = [
  "copies",
  "worker",
  "work",
  "orchestrator",
  "workers",
  "first",
];

/** The orchestrator steps only run in orchestrator mode; direct mode passes over them both ways. */
export function shows(
  step: Step | undefined,
  mode: "direct" | "orchestrator" | undefined,
): boolean {
  return step === undefined || !ORCHESTRATOR_ONLY.includes(step) || mode === "orchestrator";
}

/**
 * "Step x of y" over the steps this mode shows (#337): direct mode passes over the orchestrator
 * steps, so they are neither counted nor numbered.
 */
export function progress(
  steps: readonly Step[],
  index: number,
  mode: "direct" | "orchestrator" | undefined,
): { readonly step: number; readonly total: number } {
  const shown = (from: number, to: number) =>
    steps.slice(from, to).filter((step) => shows(step, mode)).length;
  return { step: shown(0, index + 1), total: shown(0, steps.length) };
}

/**
 * Mode shown as selected on the mode step. A first run (no onboarding finished before) always gets
 * the recommended orchestrator: the stored `direct` is only the settings default then, not a
 * choice, and accounts may already exist (imported or kept from an earlier install). A re-run keeps
 * the stored mode. Shown is not stored: only "next" on the mode step stores it. A store build cannot
 * run the orchestrator, so it always shows direct (#714).
 */
export function shownMode(
  stored: "direct" | "orchestrator" | undefined,
  finishedBefore: boolean,
  variant: BuildVariant = "direct",
): "direct" | "orchestrator" {
  if (variant === "store") return "direct";
  if (!finishedBefore) return recommendedMode(variant);
  return stored ?? recommendedMode(variant);
}

/**
 * Whether an onboarding run was finished before: the run is marked done, or the introduction tour
 * was queued, which happens when a run finishes and survives "restart onboarding".
 */
export function finishedBefore(settings: {
  readonly onboarding?: { readonly done: boolean } | null;
  readonly tour?: unknown;
}): boolean {
  return (
    settings.onboarding?.done === true || (settings.tour !== undefined && settings.tour !== null)
  );
}

/** The build's variant (#177): the store builds run no services, so no orchestrator (#355). */
export type BuildVariant = "direct" | "store";

/** The mode the step recommends: the orchestrator, unless this build cannot run it (#714). */
export function recommendedMode(variant: BuildVariant): "direct" | "orchestrator" {
  return variant === "store" ? "direct" : "orchestrator";
}

/** Whether the mode step offers `mode` for picking; the store build offers direct only (#714). */
export function modeAvailable(mode: "direct" | "orchestrator", variant: BuildVariant): boolean {
  return mode === "direct" || variant !== "store";
}

/**
 * The mode the run follows (#714): a choice stored in this run, else the stored setting (missing
 * means direct, as in the core). The shown preselection counts only once stored, so skipping the
 * mode step neither sets up the orchestrator nor leaves the app in a mode it did not set up. The
 * store build always follows direct.
 */
export function flowMode(
  chosen: "direct" | "orchestrator" | undefined,
  stored: "direct" | "orchestrator" | undefined,
  variant: BuildVariant = "direct",
): "direct" | "orchestrator" {
  if (variant === "store") return "direct";
  return chosen ?? stored ?? "direct";
}

/**
 * Usage statistics switch on the last step (decision of 2026-11-16: on by default in every
 * build). A stored choice stays, so a replay shows what the user picked; without one (first run,
 * or an install that never saw the step) the switch starts on. Only "Finish" stores it.
 */
export const USAGE_DEFAULT = true;

/**
 * Initial position of the usage switch on the last step: the position this run left it in before a
 * restart (#1116), else the stored choice, else the default.
 */
export function initialShare(stored: boolean | null, pending?: boolean | null): boolean {
  return pending ?? stored ?? USAGE_DEFAULT;
}

/** Choices of a run in progress that outlive a restart with its progress (#1116). */
export interface RunChoices {
  readonly mode?: "direct" | "orchestrator" | undefined;
  readonly set_up?: boolean | undefined;
  readonly share?: boolean | undefined;
}

/** The choices a resumed run starts with; a finished run or the account-only run has none. */
export function resumedChoices(state: OnboardingState | null | undefined): RunChoices {
  if (state == null || state.done) return {};
  return {
    mode: state.mode ?? undefined,
    set_up: state.set_up === true,
    share: state.share ?? undefined,
  };
}

/**
 * Progress to store with the run's choices (#1116): a run in progress keeps them, so a restart
 * resumes with the same mode, setup outcome and usage switch; a finished run drops them.
 */
export function withChoices(progress: OnboardingState, choices: RunChoices): OnboardingState {
  if (progress.done) return { done: true, step: progress.step };
  return {
    done: false,
    step: progress.step,
    ...(choices.mode !== undefined && { mode: choices.mode }),
    ...(choices.set_up === true && { set_up: true }),
    ...(choices.share !== undefined && { share: choices.share }),
  };
}

/** Named phases of the progress bar (#617): several steps may share one. */
const PHASES = ["start", "mode", "account", "repos", "orchestrator", "system", "done"] as const;

export type Phase = (typeof PHASES)[number];

const PHASE_OF: Record<Step, Phase> = {
  language: "start",
  account: "account",
  repos: "repos",
  copies: "repos",
  worker: "orchestrator",
  work: "orchestrator",
  orchestrator: "orchestrator",
  workers: "orchestrator",
  first: "orchestrator",
  mode: "mode",
  notifications: "system",
  autostart: "system",
  usage: "done",
};

export interface PhaseState {
  readonly phase: Phase;
  readonly state: "done" | "current" | "open";
}

/** The phases of `steps` in order, each done, current or still open for the step at `index`. */
export function phases(steps: readonly Step[], index: number): PhaseState[] {
  const current = PHASE_OF[steps[index] ?? "usage"];
  const own = PHASES.filter((p) => steps.some((s) => PHASE_OF[s] === p));
  const at = own.indexOf(current);
  return own.map((phase, i) => ({
    phase,
    state: i < at ? "done" : i === at ? "current" : "open",
  }));
}

/**
 * `disabled_repos` after switching every listed repo of one account on or off (#617); entries of
 * other accounts and unlisted repos stay as they are.
 */
export function setReposEnabled(
  disabled: readonly RepoRef[],
  account: string,
  repos: readonly string[],
  enabled: boolean,
): RepoRef[] {
  const listed = new Set(repos);
  const rest = disabled.filter((r) => !(r.account_id === account && listed.has(r.full_name)));
  return enabled
    ? rest
    : [...rest, ...repos.map((full_name) => ({ account_id: account, full_name }))];
}

/**
 * Accessible name of a button whose visible text is `visible`: the visible text first, the account
 * after it (WCAG 2.5.3 Label in Name, #1374); voice control says the visible text.
 */
export function labelWithAccount(visible: string, account: string): string {
  return `${visible} – ${account}`;
}
