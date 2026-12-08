import { afterEach, describe, expect, it } from "vitest";
import {
  AI_MODELS,
  AI_STEPS,
  AGENTS,
  DEFAULT_MODEL,
  goneModel,
  modelLabel,
  pickedModel,
  recommendedModel,
  setModelCatalogs,
  stepAgent,
  stepModel,
  stepModels,
  storedWorkerModel,
  takesModel,
  takesTools,
  typedModel,
  withStepAgent,
  withStepModel,
  withWorkerModel,
  workerModel,
} from "./aiModels";
import type { AgentModels, AiConfig } from "./types";

afterEach(() => {
  setModelCatalogs([]);
});

/** Codex's list as a newer CLI might give it: a newer astra, display names, no gpt-6-astra. */
const LATER: AgentModels = {
  kind: "codex",
  source: "cli",
  cli_version: "0.170.0",
  read_at: 1_800_000_000,
  models: [
    { id: "gpt-7-sol", label: "GPT-7-Sol" },
    { id: "gpt-7-astra", label: "GPT-7-Astra" },
    { id: "gpt-6-luna", label: null },
  ],
  recommended: {
    chat: "gpt-7-astra",
    drafting: "gpt-6-luna",
    orchestrator: "gpt-7-astra",
    triage: "gpt-6-luna",
  },
};

const AI: AiConfig = { language: "app", custom_language: "" };

describe("model per step", () => {
  it("is the recommended model where nothing is stored", () => {
    expect(stepModel(undefined, "chat")).toBe("opus");
    expect(stepModel(AI, "drafting")).toBe("sonnet");
    expect(stepModel(AI, "orchestrator")).toBe("opus");
  });

  it("reads an old default as the recommended model of the step's agent", () => {
    const old: AiConfig = {
      ...AI,
      models: { chat: DEFAULT_MODEL, drafting: DEFAULT_MODEL, orchestrator: DEFAULT_MODEL },
      agents: { chat: "codex", drafting: "gemini", orchestrator: "codex" },
    };
    // Never "default": the Codex chat runs Codex's recommended model (app server).
    expect(stepModel(old, "chat")).toBe("gpt-6.2-astra");
    expect(stepModel(old, "drafting")).toBe("flash");
    expect(stepModel(old, "orchestrator")).toBe("gpt-6.2-astra");
  });

  it("changes one step and keeps the others", () => {
    const first = withStepModel(AI, "drafting", "haiku");
    const second = withStepModel(first, "chat", "sonnet");
    // Steps without a choice stay without one: they follow the recommendation.
    expect(second.models).toEqual({ chat: "sonnet", drafting: "haiku", orchestrator: "" });
    expect(second.language).toBe("app");
  });

  it("stores the recommended model as no choice, so the step follows the next one", () => {
    const picked = withStepModel(AI, "chat", "opus");
    expect(picked.models?.chat).toBe("");
    expect(stepModel(picked, "chat")).toBe("opus");
    const codex: AiConfig = {
      ...AI,
      agents: { chat: "codex", drafting: "codex", orchestrator: "codex" },
    };
    const recommended = withStepModel(codex, "chat", "gpt-6.2-astra");
    expect(recommended.models?.chat).toBe("");
    // A newer CLI recommends a newer model: the unset step runs it without an app update.
    setModelCatalogs([LATER]);
    expect(stepModel(recommended, "chat")).toBe("gpt-7-astra");
    // An older model picked on purpose stays.
    expect(withStepModel(codex, "chat", "gpt-6-luna").models?.chat).toBe("gpt-6-luna");
  });

  it("offers the subscription aliases", () => {
    expect(AI_MODELS).toEqual(["opus", "sonnet", "haiku"]);
  });

  it("names aliases capitalised and versioned ids as they are", () => {
    expect(modelLabel("opus")).toBe("Opus");
    expect(modelLabel("gpt-6-astra")).toBe("gpt-6-astra");
  });

  it("names a listed model by the CLI's display name", () => {
    setModelCatalogs([LATER]);
    expect(modelLabel("gpt-7-astra")).toBe("GPT-7-Astra");
    expect(modelLabel("gpt-6-luna")).toBe("gpt-6-luna");
    expect(modelLabel("sonnet")).toBe("Sonnet");
  });
});

describe("recommended model", () => {
  it("is the strongest for chat and workers and a fast one for drafts", () => {
    expect(recommendedModel("chat", "claude_code")).toBe("opus");
    expect(recommendedModel("drafting", "claude_code")).toBe("sonnet");
    expect(recommendedModel("orchestrator", "claude_code")).toBe("opus");
    expect(recommendedModel("chat", "gemini")).toBe("pro");
    expect(recommendedModel("drafting", "gemini")).toBe("flash");
    expect(recommendedModel("orchestrator", "gemini")).toBe("pro");
    expect(recommendedModel("orchestrator", "codex")).toBe("gpt-6.2-astra");
    expect(recommendedModel("chat", "codex")).toBe("gpt-6.2-astra");
    expect(recommendedModel("drafting", "codex")).toBe("gpt-6-luna");
    expect(recommendedModel("chat", "antigravity")).toBe("gemini-4-neon-medium");
    expect(recommendedModel("orchestrator", "antigravity")).toBe("gemini-4-neon-medium");
    expect(recommendedModel("drafting", "antigravity")).toBe("gemini-3.8-flash-medium");
  });

  it("follows the list read from the CLI, in its order", () => {
    setModelCatalogs([LATER]);
    expect(recommendedModel("chat", "codex")).toBe("gpt-7-astra");
    expect(recommendedModel("drafting", "codex")).toBe("gpt-6-luna");
    expect(stepModels("chat", "codex")).toEqual(["gpt-7-sol", "gpt-7-astra", "gpt-6-luna"]);
    expect(recommendedModel("chat", "claude_code")).toBe("opus");
    setModelCatalogs([]);
    expect(recommendedModel("chat", "codex")).toBe("gpt-6.2-astra");
  });

  it("is always one of the offered models", () => {
    for (const step of AI_STEPS) {
      // OpenCode, Pi and the ACP agent have no list (#1821): no recommendation, their default.
      for (const kind of AGENTS.filter((k) => stepModels(step, k).length > 0)) {
        expect(stepModels(step, kind)).toContain(recommendedModel(step, kind));
      }
    }
  });
});

describe("agent order", () => {
  it("lists every agent everywhere, as the core does", () => {
    expect(AGENTS).toEqual([
      "claude_code",
      "codex",
      "antigravity",
      "gemini",
      "opencode",
      "pi",
      "acp",
    ]);
  });

  // #1821: OpenCode and Pi take a typed model id, the ACP agent none; Pi runs no orchestrator chat.
  it("types the models of OpenCode and Pi and takes none for the ACP agent", () => {
    expect(typedModel("opencode") && typedModel("pi") && !typedModel("codex")).toBe(true);
    expect(takesModel("acp")).toBe(false);
    expect(takesTools("pi")).toBe(true);
    expect(takesTools("opencode")).toBe(true);
    const ai = { models: { chat: "ollama/qwen3-coder", drafting: "", orchestrator: "opus" } };
    expect(pickedModel(ai as AiConfig, "chat", "opencode")).toBe("ollama/qwen3-coder");
    // Another agent's model, a flag or a blank is never handed to them.
    expect(pickedModel(ai as AiConfig, "orchestrator", "pi")).toBe("");
    const flag = { models: { chat: "--yolo", drafting: "a b", orchestrator: "" } };
    expect(pickedModel(flag as AiConfig, "chat", "pi")).toBe("");
    expect(pickedModel(flag as AiConfig, "drafting", "pi")).toBe("");
    expect(pickedModel(ai as AiConfig, "chat", "acp")).toBe("");
  });
});

describe("agent per step", () => {
  it("is Claude Code where nothing is stored", () => {
    expect(stepAgent(undefined, "drafting")).toBe("claude_code");
    expect(stepAgent(AI, "chat")).toBe("claude_code");
  });

  it("changes one step, keeps the others and switches to the agent's recommended model", () => {
    const withModel = withStepModel(AI, "drafting", "haiku");
    const first = withStepAgent(withModel, "chat", "gemini");
    const second = withStepAgent(first, "orchestrator", "codex");
    expect(second.agents).toEqual({
      chat: "gemini",
      drafting: "claude_code",
      orchestrator: "codex",
    });
    // The switched steps follow their new agent's recommendation.
    expect(second.models).toEqual({ chat: "", drafting: "haiku", orchestrator: "" });
    expect(stepModel(second, "chat")).toBe("pro");
    expect(stepModel(second, "orchestrator")).toBe("gpt-6.2-astra");
  });

  it("gives a Codex chat Codex's recommended model", () => {
    const ai = withStepAgent(withStepModel(AI, "chat", "sonnet"), "chat", "codex");
    expect(ai.models?.chat).toBe("");
    expect(pickedModel(ai, "chat", "codex")).toBe("gpt-6.2-astra");
    const drafting = withStepAgent(ai, "drafting", "codex");
    expect(pickedModel(drafting, "drafting", "codex")).toBe("gpt-6-luna");
    expect(stepModel(withStepAgent(ai, "chat", "claude_code"), "chat")).toBe("opus");
  });
});

describe("models of the picked agent", () => {
  it("offers each agent's whole catalogue in every step", () => {
    expect(stepModels("chat", "claude_code")).toEqual(AI_MODELS);
    expect(stepModels("drafting", "gemini")).toEqual(["pro", "flash", "flash-lite"]);
    expect(stepModels("orchestrator", "codex")).toContain("gpt-6-astra");
    expect(stepModels("chat", "codex")).toEqual(stepModels("orchestrator", "codex"));
    expect(stepModels("drafting", "codex")).toContain("gpt-6-luna");
  });

  it("runs the recommended model when the stored one belongs to another agent", () => {
    const ai: AiConfig = {
      ...AI,
      models: { chat: "opus", drafting: "sonnet", orchestrator: "opus" },
      agents: { chat: "claude_code", drafting: "claude_code", orchestrator: "gemini" },
    };
    expect(pickedModel(ai, "orchestrator", "gemini")).toBe("pro");
    expect(pickedModel(ai, "orchestrator", "claude_code")).toBe("opus");
    const flash = withStepModel(ai, "orchestrator", "flash");
    expect(pickedModel(flash, "orchestrator", "gemini")).toBe("flash");
    expect(pickedModel(undefined, "chat", "codex")).toBe("gpt-6.2-astra");
    expect(pickedModel(undefined, "drafting", "claude_code")).toBe("sonnet");
    const old: AiConfig = {
      ...AI,
      models: { chat: DEFAULT_MODEL, drafting: DEFAULT_MODEL, orchestrator: DEFAULT_MODEL },
    };
    expect(pickedModel(old, "drafting", "claude_code")).toBe("sonnet");
  });
});

describe("workers' model per agent (#963)", () => {
  it("keeps each agent's own choice and falls back to the step's", () => {
    expect(workerModel(AI, "claude_code")).toBe("opus");
    expect(workerModel(AI, "codex")).toBe("gpt-6.2-astra");
    expect(workerModel(AI, "gemini")).toBe("pro");
    const codex = withWorkerModel(AI, "codex", "gpt-6-sol");
    expect(workerModel(codex, "codex")).toBe("gpt-6-sol");
    // Another agent's choice leaves the step (Claude Code) as it was.
    expect(stepModel(codex, "orchestrator")).toBe("opus");
    const both = withWorkerModel(codex, "claude_code", "sonnet");
    expect(stepModel(both, "orchestrator")).toBe("sonnet");
    expect(workerModel(both, "codex")).toBe("gpt-6-sol");
    // A chat's model change keeps the workers' choices.
    expect(withStepModel(both, "chat", "haiku").models?.workers).toEqual({
      codex: "gpt-6-sol",
      claude_code: "sonnet",
    });
  });

  it("switches the workers to the new agent's own choice", () => {
    const codex = withWorkerModel(AI, "codex", "gpt-6-luna");
    expect(stepModel(withStepAgent(codex, "orchestrator", "codex"), "orchestrator")).toBe(
      "gpt-6-luna",
    );
    expect(stepModel(withStepAgent(AI, "orchestrator", "gemini"), "orchestrator")).toBe("pro");
  });

  it("stores the recommended worker model as no choice", () => {
    const codex = withWorkerModel(AI, "codex", "gpt-6.2-astra");
    expect(codex.models?.workers?.codex).toBe("");
    expect(storedWorkerModel(codex, "codex")).toBe("");
    expect(storedWorkerModel(withWorkerModel(AI, "codex", "gpt-6-sol"), "codex")).toBe("gpt-6-sol");
  });
});

describe("a chosen model the CLI no longer offers", () => {
  it("is named only for a list read from Codex", () => {
    expect(goneModel("gpt-6-astra", "codex")).toBeNull();
    setModelCatalogs([LATER]);
    expect(goneModel("gpt-6-astra", "codex")).toBe("gpt-6-astra");
    expect(goneModel("gpt-7-astra", "codex")).toBeNull();
    expect(goneModel("", "codex")).toBeNull();
    expect(goneModel(DEFAULT_MODEL, "codex")).toBeNull();
    // A leftover alias of another agent is not a Codex model that went away.
    expect(goneModel("opus", "codex")).toBeNull();
    // The picker shows the recommendation the step runs instead.
    const ai: AiConfig = {
      ...AI,
      models: { chat: "gpt-6-astra", drafting: "", orchestrator: "" },
      agents: { chat: "codex", drafting: "claude_code", orchestrator: "claude_code" },
    };
    expect(pickedModel(ai, "chat", "codex")).toBe("gpt-7-astra");
    setModelCatalogs([{ ...LATER, source: "built_in" }]);
    expect(goneModel("gpt-6-astra", "codex")).toBeNull();
  });
});
