// The agents' model lists in the browser demo (#341): Codex's as its CLI listed it this morning,
// Claude Code's and Gemini CLI's aliases. `?models=stale`: Codex could not be asked, its last
// list stays in use; `?models=builtin`: no list was ever read.

import { workerModel } from "../../core/aiModels";
import type { AgentModels, AiConfig, WorkerModelTable } from "../../core/types";

function mode(): string | null {
  const search = (globalThis.location as Location | undefined)?.search ?? "";
  return new URLSearchParams(search).get("models");
}

const CODEX: readonly [string, string][] = [
  ["gpt-6.2-sol", "GPT-6.2-Sol"],
  ["gpt-6.2-astra", "GPT-6.2-Astra"],
  ["gpt-6.1-terra", "GPT-6.1 Terra"],
  ["gpt-6.1-sol", "GPT-6.1-Sol"],
  ["gpt-6-astra", "GPT-6-Astra"],
  ["gpt-6-sol", "GPT-6-Sol"],
  ["gpt-6-luna", "GPT-6-Luna"],
  ["gpt-5.6-sol", "GPT-5.6-Sol"],
  ["gpt-5.6-terra", "GPT-5.6-Terra"],
  ["gpt-5.6-luna", "GPT-5.6-Luna"],
];

function aliases(kind: "claude_code" | "gemini"): AgentModels {
  const claude = kind === "claude_code";
  return {
    kind,
    source: "aliases",
    cli_version: null,
    read_at: null,
    models: (claude ? ["opus", "sonnet", "haiku"] : ["pro", "flash", "flash-lite"]).map((id) => ({
      id,
      label: null,
    })),
    recommended: claude
      ? { chat: "opus", drafting: "sonnet", orchestrator: "opus", triage: "haiku" }
      : { chat: "pro", drafting: "flash", orchestrator: "pro", triage: "flash-lite" },
  };
}

function codex(now: number): AgentModels {
  const built = mode() === "builtin";
  const morning = new Date(now);
  morning.setHours(8, 40, 0, 0);
  return {
    kind: "codex",
    source: built ? "built_in" : mode() === "stale" ? "stale" : "cli",
    cli_version: built ? null : "0.169.0",
    read_at: built ? null : Math.floor(Math.min(morning.getTime(), now) / 1000),
    models: CODEX.map(([id, label]) => ({ id, label: built ? null : label })),
    recommended: {
      chat: "gpt-6.2-astra",
      drafting: "gpt-6-luna",
      orchestrator: "gpt-6.2-astra",
      triage: "gpt-6-luna",
    },
  };
}

/** The inherited table as the core builds it (`sized_worker_model`, #2534): the makers' everyday
 * coding model for S and M where the worker model is their strongest, Flash only for S. */
export function demoWorkerModelRules(ai: AiConfig | undefined): WorkerModelTable {
  if (ai?.worker_model_rules !== undefined) return ai.worker_model_rules;
  const on = ai?.triage?.small_task_model !== false;
  const row = (s: string, m: string) => ({
    size_s: on ? s : "",
    size_m: on ? m : "",
    size_l: "",
    ui: "",
    docs: "",
  });
  const codexModel = workerModel(ai, "codex");
  const sol = codexModel.replace(/-astra$/, "-sol");
  const codexSized = sol !== codexModel && CODEX.some(([id]) => id === sol) ? sol : "";
  const sonnet = workerModel(ai, "claude_code") === "opus" ? "sonnet" : "";
  return {
    claude_code: row(sonnet, sonnet),
    gemini: row(workerModel(ai, "gemini") === "pro" ? "flash" : "", ""),
    codex: row(codexSized, codexSized),
    antigravity: row("", ""),
  };
}

export const agentModelsHandlers: Readonly<Record<string, (args?: unknown) => unknown>> = {
  agent_models: () => [aliases("claude_code"), codex(Date.now()), aliases("gemini")],
};
