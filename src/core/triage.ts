// Triage settings (docs/orchestrator/triage.md): the triage model per agent and the switch for the
// smaller worker model on small tasks. The selection itself lives in the core
// (`crates/core/src/triage/plan.rs`); this mirrors it for the settings page.

import { AGENTS, modelCatalog, stepModels } from "./aiModels";
import type { AgentKind, AiConfig, StepStatus, TriageRepoDetail, TriageSettings } from "./types";

/**
 * The smallest model per agent built in, which triage runs unless another one is picked; Codex's
 * follows its CLI's list (the newest of the luna family, `current_recommended_model` in the core).
 */
const TRIAGE_RECOMMENDED: Readonly<Record<AgentKind, string>> = {
  claude_code: "haiku",
  gemini: "flash-lite",
  codex: "gpt-6-luna",
  antigravity: "gemini-3.8-flash-medium",
  // Their own default model (#1821): triage runs whatever the agent is set up with.
  opencode: "",
  pi: "",
  acp: "",
};

/**
 * The agents triage runs on, in the order of {@link AGENTS}: those with usage figures and a
 * one-shot mode it knows (`AgentKind::reports_usage` in the core, #1821).
 */
export const TRIAGE_AGENTS: readonly AgentKind[] = AGENTS.filter(
  (kind) => TRIAGE_RECOMMENDED[kind] !== "",
);

/** The models triage can run on `kind`: the same as the agent's workers. */
export function triageModels(kind: AgentKind): readonly string[] {
  return stepModels("orchestrator", kind);
}

/** The recommended triage model of `kind`: its smallest. */
export function recommendedTriageModel(kind: AgentKind): string {
  const listed = modelCatalog(kind)?.recommended.triage;
  return listed !== undefined && listed !== "" ? listed : TRIAGE_RECOMMENDED[kind];
}

/** The triage model `kind` runs: the stored one when the agent offers it, else its smallest. */
export function triageModel(ai: AiConfig | undefined, kind: AgentKind): string {
  const own = ai?.triage?.models?.[kind]?.trim() ?? "";
  return own !== "" && triageModels(kind).includes(own) ? own : recommendedTriageModel(kind);
}

/** Whether a task triaged small runs one worker model tier smaller; missing means on. */
export function smallTaskModel(ai: AiConfig | undefined): boolean {
  return ai?.triage?.small_task_model !== false;
}

function triageOf(ai: AiConfig): TriageSettings {
  return ai.triage ?? {};
}

/** The AI config with the triage model of `kind` changed; the other agents keep theirs. */
export function withTriageModel(ai: AiConfig, kind: AgentKind, model: string): AiConfig {
  const triage = triageOf(ai);
  // The recommended model is stored as "no choice", so triage follows the next one.
  const stored = model === recommendedTriageModel(kind) ? "" : model;
  return { ...ai, triage: { ...triage, models: { ...triage.models, [kind]: stored } } };
}

/** The AI config with the small-task rule switched. */
export function withSmallTaskModel(ai: AiConfig, on: boolean): AiConfig {
  return { ...ai, triage: { ...triageOf(ai), small_task_model: on } };
}

/** Longest own rules text per place, in characters (`MAX_RULES_CHARS` in crates/core/src/triage/rules.rs). */
export const TRIAGE_RULES_MAX = 1_500;

/** Characters of a rules text as the core counts them: code points, blanks around it left out. */
export function rulesLength(text: string): number {
  return Array.from(text.replace(/\r\n?/g, "\n").trim()).length;
}

/** The own triage rules for all repositories; empty for none. */
export function triageRules(ai: AiConfig | undefined): string {
  return ai?.triage?.rules ?? "";
}

/** The AI config with the own triage rules for all repositories, trimmed. */
export function withTriageRules(ai: AiConfig, rules: string): AiConfig {
  return { ...ai, triage: { ...triageOf(ai), rules: rules.replace(/\r\n?/g, "\n").trim() } };
}

/**
 * The built-in rules as the settings page shows them, in the order of the prompt
 * (`system()` in crates/core/src/triage/prompt.rs): each a code the model answers with and the
 * key of its translated meaning.
 */
export const BUILT_IN_RULES = [
  {
    group: "triage.rulesPriority",
    rules: [
      { code: "p0", text: "triage.ruleP0" },
      { code: "p1", text: "triage.ruleP1" },
      { code: "p2", text: "triage.ruleP2" },
      { code: "p3", text: "triage.ruleP3" },
    ],
  },
  {
    group: "triage.rulesSize",
    rules: [
      { code: "S", text: "triage.ruleS" },
      { code: "M", text: "triage.ruleM" },
      { code: "L", text: "triage.ruleL" },
    ],
  },
  {
    group: "triage.rulesType",
    rules: [
      { code: "bug · feature · chore · docs · question", text: "triage.ruleType" },
      { code: "report", text: "triage.ruleReport" },
      { code: "area:ui", text: "triage.ruleUi" },
    ],
  },
  {
    group: "triage.rulesReadiness",
    rules: [
      { code: "ready", text: "triage.ruleReady" },
      { code: "needs_decision", text: "triage.ruleDecision" },
      { code: "depends_on · duplicate", text: "triage.ruleLinks" },
    ],
  },
] as const;

/** No daily cap: triage stops only at the user's usage threshold (`UNLIMITED` in the core). */
export const UNLIMITED_TRIAGE = 0;
/** Former defaults, never a choice unless the user picked them (`RETIRED_DEFAULT_LIMITS`). */
const RETIRED_TRIAGE_LIMITS: readonly number[] = [25, 200];
/** The highest cap the core takes (`MAX_DAILY_LIMIT`). */
const MAX_TRIAGE_LIMIT = 2_000;
/** The caps the settings offer, unlimited first (`LIMIT_CHOICES` in the core). */
export const TRIAGE_LIMITS: readonly number[] = [UNLIMITED_TRIAGE, 50, 200, 500, 1_000];

/**
 * The daily cap in effect, read as the core reads it (`cap_of`): [`UNLIMITED_TRIAGE`] without
 * one, also for a former default the user never chose.
 */
export function dailyLimit(ai: AiConfig | undefined): number {
  const stored = ai?.triage?.daily_limit ?? 0;
  const set = ai?.triage?.daily_limit_set === true;
  if (stored === 0 || (!set && RETIRED_TRIAGE_LIMITS.includes(stored))) return UNLIMITED_TRIAGE;
  return Math.min(stored, MAX_TRIAGE_LIMIT);
}

/** The caps to choose from: the offered ones and, where the file holds another, that one too. */
export function limitChoices(current: number): readonly number[] {
  return TRIAGE_LIMITS.includes(current)
    ? TRIAGE_LIMITS
    : [...TRIAGE_LIMITS, current].sort((a, b) => a - b);
}

/** The AI config with triage's daily cap chosen by the user. */
export function withDailyLimit(ai: AiConfig, limit: number): AiConfig {
  return { ...ai, triage: { ...triageOf(ai), daily_limit: limit, daily_limit_set: true } };
}

/** Why triage waits where the user can see the reason: the usage threshold or a chosen cap. */
type TriageWait = "usage" | "budget";

/**
 * Triage's system row (#1471) for one repository (`account` and `owner/name`) or, with `null`,
 * for all of them, in one of three states: it works through the older issues (how far, how long
 * still), it assesses new ones (the issue it runs on), or it waits for a reason the user can
 * read. `null` while there is nothing to say: off, idle, or held by something the status page
 * reports once it lasts (a fault, the runaway guard). `used` (the day's calls) is for the
 * tooltip only.
 */
export type TriageLine =
  | {
      readonly kind: "backlog";
      readonly done: number;
      readonly total: number;
      /** Milliseconds still, estimated from the run's pace; `null` before it can be. */
      readonly etaMs: number | null;
      readonly used: number;
    }
  | {
      readonly kind: "new";
      /** The issue a call runs on: the repository's name and its number. */
      readonly issue: { readonly repo: string; readonly number: number } | null;
      readonly used: number;
    }
  | {
      readonly kind: "waiting";
      readonly reason: TriageWait;
      /** Milliseconds when a used-up cap starts again; `null` for the usage threshold. */
      readonly resetsAt: number | null;
      readonly used: number;
    };

/** Issues done before the pace counts, so a first lucky minute does not promise too much. */
const PACE_MIN_DONE = 3;
/** Seconds of running before the pace counts. */
const PACE_MIN_SECS = 120;

/** `account/owner/repo#n` split into the repository key and the number; `null` if it is none. */
function issueOf(key: string): { readonly repo: string; readonly number: number } | null {
  const hash = key.lastIndexOf("#");
  const number = Number(key.slice(hash + 1));
  if (hash <= 0 || !Number.isInteger(number) || number <= 0) return null;
  return { repo: key.slice(0, hash), number };
}

/** A reason the user sees, from a pass's hold code; `null` for one that is not theirs. */
function waitOf(held: string | undefined): TriageWait | null {
  return held === "usage" || held === "budget" ? held : null;
}

/** Seconds the older issues of `repo` still take at the run's pace; `null` before it can tell. */
function etaOf(repo: TriageRepoDetail): number | null {
  const b = repo.backlog;
  if (b === undefined || b.left === 0) return 0;
  const since = b.since ?? 0;
  const progressed = b.done - (b.from ?? 0);
  const elapsed = b.at - since;
  if (since <= 0 || progressed < PACE_MIN_DONE || elapsed < PACE_MIN_SECS) return null;
  return (b.left * elapsed) / progressed;
}

export function triageLine(
  status: StepStatus | null | undefined,
  scope: { readonly account: string; readonly repo: string } | null,
): TriageLine | null {
  const detail = status?.triage;
  if (status?.on !== true || detail === undefined) return null;
  const key = scope === null ? null : `${scope.account}/${scope.repo}`;
  const repos = detail.repos.filter((r) => key === null || r.repo === key);
  if (repos.length === 0) return null;
  const used = repos.reduce((sum, r) => sum + r.used, 0);
  const running = issueOf(status.current ?? "");
  const current =
    running === null || (key !== null && running.repo !== key)
      ? null
      : { repo: running.repo.slice(running.repo.lastIndexOf("/") + 1), number: running.number };
  // What waits, and whether a reason the user can read holds it.
  const waits: TriageWait[] = [];
  let newActive = false;
  let done = 0;
  let left = 0;
  let eta: number | null = 0;
  for (const r of repos) {
    if (r.waiting > 0) {
      const wait = waitOf(r.held) ?? (r.exhausted ? "budget" : null);
      if (wait !== null) waits.push(wait);
      else if ((r.held ?? "") === "") newActive = true;
    }
    const b = r.backlog;
    if (b === undefined || b.left === 0) continue;
    const wait = waitOf(b.held);
    if (wait !== null) {
      waits.push(wait);
      continue;
    }
    if ((b.held ?? "") !== "" && b.held !== "new_issues") continue;
    done += b.done;
    left += b.left;
    const own = etaOf(r);
    eta = eta === null || own === null ? null : eta + own;
  }
  if (left > 0) {
    return {
      kind: "backlog",
      done,
      total: done + left,
      etaMs: eta === null ? null : eta * 1000,
      used,
    };
  }
  if (current !== null || newActive) return { kind: "new", issue: current, used };
  if (waits.length === 0) return null;
  const reason: TriageWait = waits.every((w) => w === "budget") ? "budget" : "usage";
  return {
    kind: "waiting",
    reason,
    resetsAt: reason === "budget" ? detail.resets_at * 1000 : null,
    used,
  };
}
