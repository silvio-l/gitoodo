// AI model per step (#341) and agent per step (#425): the pickers of the settings and the read
// of the stored choice. The selection and the fallback itself live in the core (`agent/model.rs`,
// `agent/worker.rs`); the lists come from the core too (`agent/catalog.rs`: Codex's as the
// installed CLI lists them, the others' aliases), with the built-in lists below until they arrive.

import { t } from "../i18n";
import type { AgentKind, AgentModels, AiConfig, AppMode, StepAgents, StepModels } from "./types";

/**
 * The stored value of settings from before concrete models: the CLI's own default. It is no
 * longer offered; reading it yields the step's recommended model (`DEFAULT_MODEL` in the core).
 */
export const DEFAULT_MODEL = "default";

/** Aliases of the user's Claude subscription (`MODELS` in crates/core/src/agent/model.rs). */
export const AI_MODELS: readonly string[] = ["opus", "sonnet", "haiku"];

/**
 * Antigravity model ids built in (`ANTIGRAVITY_MODELS` in the core), only until the list of the
 * installed CLI (`agy models`) arrives.
 */
const ANTIGRAVITY_MODELS: readonly string[] = [
  "gemini-4-neon-high",
  "gemini-4-neon-xhigh",
  "gemini-4-neon-medium",
  "gemini-4-neon-low",
  "gemini-4-carbon-medium",
  "gemini-4-carbon-high",
  "gemini-4-carbon-low",
  "gemini-4-argon-medium",
  "gemini-4-argon-high",
  "gemini-4-argon-low",
  "gemini-4-hydrogen-high",
  "gemini-4-hydrogen-xhigh",
  "gemini-4-hydrogen-medium",
  "gemini-4-hydrogen-low",
  "gemini-pro-orchestrator-neon",
  "gemini-pro-orchestrator",
  "gemini-pro-orchestrator-argon",
  "gemini-3.8-flash-high",
  "gemini-3.8-flash-medium",
  "gemini-3.8-flash-low",
  "claude-opus-5-5-low",
  "claude-opus-5-5-medium",
  "claude-opus-5-5-high",
  "claude-sonnet-5-5-low",
  "claude-sonnet-5-5-medium",
  "claude-sonnet-5-5-high",
  "gpt-oss-120b-medium",
];

/** Gemini CLI aliases (`GEMINI_MODELS` in the core). */
const GEMINI_MODELS: readonly string[] = ["pro", "flash", "flash-lite"];

/**
 * Codex model ids built in (`CODEX_MODELS` in the core), in the order of the CLI's `model/list`;
 * only until the list read from the installed CLI arrives.
 */
const CODEX_MODELS: readonly string[] = [
  "gpt-6.2-sol",
  "gpt-6.2-astra",
  "gpt-6.1-terra",
  "gpt-6.1-sol",
  "gpt-6-astra",
  "gpt-6-sol",
  "gpt-6-luna",
  "gpt-5.6-sol",
  "gpt-5.6-terra",
  "gpt-5.6-luna",
];

export type AiStep = Exclude<keyof StepModels, "workers">;

/**
 * Whether the model of `kind` is typed as the agent names it (OpenCode, Pi; #1821): their models
 * come from the providers set up in the agent, so there is no list; empty runs the agent's own
 * default model.
 */
export function typedModel(kind: AgentKind): boolean {
  return kind === "opencode" || kind === "pi";
}

/** Whether `kind` takes a model choice: every agent but the ACP agent, whose arguments set one. */
export function takesModel(kind: AgentKind): boolean {
  return kind !== "acp";
}

/** Whether `id` is a model of a listed agent (another agent's choice a typed agent must not run). */
function listedModel(id: string): boolean {
  return (
    AI_MODELS.includes(id) ||
    GEMINI_MODELS.includes(id) ||
    CODEX_MODELS.includes(id) ||
    ANTIGRAVITY_MODELS.includes(id) ||
    (catalogs.codex?.models.some((m) => m.id === id) ?? false) ||
    (catalogs.antigravity?.models.some((m) => m.id === id) ?? false)
  );
}

/** A typed model as the core passes it on: not another agent's, no flag, no spaces. */
function typedChoice(stored: string | undefined): string {
  const id = stored?.trim() ?? "";
  if (unset(id) || listedModel(id) || id.startsWith("-") || /\s/.test(id)) return "";
  return id;
}

let catalogs: Partial<Record<AgentKind, AgentModels>> = {};
const listeners = new Set<() => void>();

/** Puts the lists of the core (`agent_models`) in use; `[]` goes back to the built-in ones. */
export function setModelCatalogs(list: readonly AgentModels[]): void {
  const next: Partial<Record<AgentKind, AgentModels>> = {};
  for (const entry of list) next[entry.kind] = entry;
  catalogs = next;
  for (const listener of listeners) listener();
}

/** The list of `kind` in use, `undefined` before the core sent one. */
export function modelCatalog(kind: AgentKind): AgentModels | undefined {
  return catalogs[kind];
}

/** Calls `listener` whenever the lists change (for `useSyncExternalStore`). */
export function subscribeModelCatalogs(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The lists in use; a new object after every change. */
export function modelCatalogs(): Partial<Record<AgentKind, AgentModels>> {
  return catalogs;
}

/**
 * The models the settings offer for `step` on `kind` (`models_for` in the core, #442): the whole
 * catalogue of the agent for every step, Codex's in the order its CLI lists them.
 */
export function stepModels(_step: AiStep, kind: AgentKind): readonly string[] {
  const listed = catalogs[kind];
  if (listed !== undefined && listed.models.length > 0) return listed.models.map((m) => m.id);
  switch (kind) {
    case "claude_code":
      return AI_MODELS;
    case "gemini":
      return GEMINI_MODELS;
    case "codex":
      return CODEX_MODELS;
    case "antigravity":
      return ANTIGRAVITY_MODELS;
    case "opencode":
    case "pi":
    case "acp":
      return [];
  }
}

/**
 * The model `step` runs on `kind` unless another one is picked (`current_recommended` in the
 * core): the strongest for the chat and the workers, a fast and cheaper one for the answer
 * drafts. Codex's follows its CLI's list: the newest model of the family the built-in one names.
 */
export function recommendedModel(step: AiStep, kind: AgentKind): string {
  const listed = catalogs[kind]?.recommended[step];
  if (listed !== undefined && listed !== "") return listed;
  switch (kind) {
    case "claude_code":
      return step === "drafting" ? "sonnet" : "opus";
    case "gemini":
      return step === "drafting" ? "flash" : "pro";
    case "codex":
      return step === "drafting" ? "gpt-6-luna" : "gpt-6.2-astra";
    case "antigravity":
      return step === "drafting" ? "gemini-3.8-flash-medium" : "gemini-4-neon-medium";
    // Their own default model (#1821): no recommendation of Gitoodo's.
    case "opencode":
    case "pi":
    case "acp":
      return "";
  }
}

/** Whether a stored value means "no choice": the step runs the current recommendation. */
function unset(stored: string | undefined): boolean {
  const value = stored?.trim() ?? "";
  return value === "" || value === DEFAULT_MODEL;
}

/**
 * The value to store for a pick: the recommended model is stored as "no choice", so the step keeps
 * following the recommendation when the CLI brings a newer model; any other model stays as picked.
 */
function storedPick(model: string, recommended: string): string {
  return model === recommended ? "" : model;
}

/**
 * The stored model `kind` no longer offers according to the list read from its CLI, if so; the
 * step runs the recommendation instead (the core's fallback). Only Codex lists can lose a model.
 */
export function goneModel(stored: string | undefined, kind: AgentKind): string | null {
  const listed = catalogs[kind];
  const id = stored?.trim() ?? "";
  if (kind !== "codex" || listed === undefined || unset(id)) return null;
  if (listed.source !== "cli" && listed.source !== "stale") return null;
  if (AI_MODELS.includes(id) || GEMINI_MODELS.includes(id)) return null;
  return listed.models.some((m) => m.id === id) ? null : id;
}

/**
 * The model `step` actually runs with on `kind`: the stored one when that agent offers it,
 * otherwise the recommended one (the core replaces an old default or a model of another agent
 * the same way).
 */
export function pickedModel(ai: AiConfig | undefined, step: AiStep, kind: AgentKind): string {
  if (!takesModel(kind)) return "";
  if (typedModel(kind)) return typedChoice(ai?.models?.[step]);
  const model = ai?.models?.[step];
  return model !== undefined && stepModels(step, kind).includes(model)
    ? model
    : recommendedModel(step, kind);
}

export const AI_STEPS: readonly AiStep[] = ["chat", "drafting", "orchestrator"];

/**
 * Steps that run only in orchestrator mode (#1372): the orchestrator chat tab and the dispatcher's
 * workers (`AgentStep` in the core). The answer drafts on question cards run in both modes.
 */
const ORCHESTRATOR_STEPS: readonly AiStep[] = ["chat", "orchestrator"];

/** Whether `step` has no effect in `mode`; files from before the setting mean direct mode. */
export function stepWaitsForOrchestrator(step: AiStep, mode: AppMode | undefined): boolean {
  return mode !== "orchestrator" && ORCHESTRATOR_STEPS.includes(step);
}

/**
 * The stored model of a step; missing settings or an old "default" mean the recommended model of
 * the step's agent.
 */
export function stepModel(ai: AiConfig | undefined, step: AiStep): string {
  const stored = ai?.models?.[step].trim() ?? "";
  if (stored !== "" && stored !== DEFAULT_MODEL) return stored;
  return recommendedModel(step, stepAgent(ai, step));
}

/**
 * Model names read the same in every language: the CLI's display name where its list gives one
 * (`GPT-6.2-Astra`), aliases capitalised, other versioned ids as they are.
 */
export function modelLabel(model: string): string {
  for (const listed of Object.values(catalogs)) {
    const label = listed.models.find((m) => m.id === model)?.label;
    if (label !== undefined && label !== null && label !== "") return label;
  }
  return /\d/.test(model) ? model : model.charAt(0).toUpperCase() + model.slice(1);
}

/** The stored value of a step as it is: empty means the current recommendation. */
function storedModel(ai: AiConfig | undefined, step: AiStep): string {
  const stored = ai?.models?.[step] ?? "";
  return unset(stored) ? "" : stored.trim();
}

/**
 * The AI config with one step's model changed; the other steps and the workers keep theirs. The
 * recommended model is stored as "no choice", so the step follows the next recommendation.
 */
export function withStepModel(ai: AiConfig, step: AiStep, model: string): AiConfig {
  const workers = ai.models?.workers;
  const models: StepModels = {
    chat: storedModel(ai, "chat"),
    drafting: storedModel(ai, "drafting"),
    orchestrator: storedModel(ai, "orchestrator"),
    ...(workers === undefined ? {} : { workers }),
    [step]: storedPick(model, recommendedModel(step, stepAgent(ai, step))),
  };
  return { ...ai, models };
}

/**
 * Every agent, in the order every list of the app shows them (`AgentKind::ALL` in the core). The
 * workers run on all of them; the orchestrator chat on every agent that speaks MCP
 * ({@link takesTools}).
 */
export const AGENTS: readonly AgentKind[] = [
  "claude_code",
  "codex",
  "antigravity",
  "gemini",
  "opencode",
  "pi",
  "acp",
];

/**
 * Whether the agent can run the orchestrator chat with Gitoodo's scoped MCP tools.
 */
export function takesTools(kind: AgentKind): boolean {
  return AGENTS.includes(kind);
}

/**
 * Product names; they read the same in every language. The ACP agent has no product name: it is
 * whatever program the user set up, named in the user's language.
 */
export const AGENT_NAME: Readonly<Record<AgentKind, string>> = {
  claude_code: "Claude Code",
  codex: "Codex",
  antigravity: "Antigravity",
  gemini: "Gemini CLI",
  opencode: "OpenCode",
  pi: "Pi",
  get acp() {
    return t("assist.acpAgent");
  },
};

/** The stored agent of a step; missing settings mean Claude Code (#428). */
export function stepAgent(ai: AiConfig | undefined, step: AiStep): AgentKind {
  return ai?.agents?.[step] ?? "claude_code";
}

/**
 * The AI config with one step's agent changed; the other steps keep theirs. The step switches to
 * the new agent's recommended model (it keeps its model where the agent takes no model choice).
 */
export function withStepAgent(ai: AiConfig, step: AiStep, kind: AgentKind): AiConfig {
  const agents: StepAgents = {
    chat: stepAgent(ai, "chat"),
    drafting: stepAgent(ai, "drafting"),
    orchestrator: stepAgent(ai, "orchestrator"),
    [step]: kind,
  };
  const withAgents: AiConfig = { ...ai, agents };
  // The workers take the new agent's own choice (#963); a chat follows its recommendation.
  const model = step === "orchestrator" ? workerModel(ai, kind) : recommendedModel(step, kind);
  return withStepModel(withAgents, step, model);
}

/**
 * The model the workers run on `kind` (#963): that agent's own choice, else the workers' step
 * choice when it is one of that agent's models, else its recommended model (`StepModels::choice`
 * and `select_for_agent` in the core).
 */
export function workerModel(ai: AiConfig | undefined, kind: AgentKind): string {
  if (!takesModel(kind)) return "";
  if (typedModel(kind)) {
    const own = typedChoice(ai?.models?.workers?.[kind]);
    return own !== "" ? own : pickedModel(ai, "orchestrator", kind);
  }
  const own = ai?.models?.workers?.[kind]?.trim() ?? "";
  if (own !== "" && stepModels("orchestrator", kind).includes(own)) return own;
  return pickedModel(ai, "orchestrator", kind);
}

/**
 * The AI config with the workers' model of `kind` changed; every other agent keeps its own. The
 * step's model follows when `kind` is the step's agent, so older readers see the same choice.
 */
export function withWorkerModel(ai: AiConfig, kind: AgentKind, model: string): AiConfig {
  const next =
    stepAgent(ai, "orchestrator") === kind ? withStepModel(ai, "orchestrator", model) : ai;
  const models: StepModels = {
    chat: storedModel(next, "chat"),
    drafting: storedModel(next, "drafting"),
    orchestrator: storedModel(next, "orchestrator"),
    workers: {
      ...ai.models?.workers,
      [kind]: storedPick(model, recommendedModel("orchestrator", kind)),
    },
  };
  return { ...next, models };
}

/** The stored workers' model of `kind`, as it is (empty: not chosen). */
export function storedWorkerModel(ai: AiConfig | undefined, kind: AgentKind): string {
  const own = ai?.models?.workers?.[kind]?.trim() ?? "";
  if (own !== "") return own;
  return stepAgent(ai, "orchestrator") === kind ? storedModel(ai, "orchestrator") : "";
}

/** The stored model of a chat step as it is (empty: the recommendation runs). */
export function storedStepModel(ai: AiConfig | undefined, step: AiStep): string {
  return storedModel(ai, step);
}
