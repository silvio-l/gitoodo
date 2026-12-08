import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../../i18n";
import type { MachineModel } from "../../core/types";
import { machineModelText } from "./WorkerAgents";

const WINPC: MachineModel = {
  host: "winpc",
  agent: "codex",
  chosen: "gpt-6.2-astra",
  uses: "gpt-6-astra",
  why: "not_offered",
  version: "0.162.1",
};

afterEach(() => {
  setLanguage("en");
});

describe("a machine whose agent lacks the worker model", () => {
  it("names the machine, the agent and what its workers run instead", () => {
    const text = machineModelText(WINPC);
    expect(text).toContain("Codex on winpc doesn't offer this model.");
    expect(text).toContain("gpt-6-astra");
  });

  it("says the agent's default when there is no recommendation there", () => {
    const blind: MachineModel = { host: "winpc", agent: "codex", chosen: "o", why: "unknown" };
    const older: MachineModel = { ...blind, why: "older_version", version: "0.162.1" };
    expect(machineModelText(older)).toBe(
      "Codex on winpc is older (0.162.1) and reports no model list. Its workers there run Codex's default model.",
    );
    expect(machineModelText(blind)).toContain("winpc doesn't report which models Codex has there.");
  });

  it("names a refusal, in German too", () => {
    setLanguage("de");
    const refused = machineModelText({ ...WINPC, why: "refused" });
    expect(refused).toContain("Codex auf winpc hat dieses");
    expect(refused).toContain("zuletzt abgelehnt. Dort läuft gpt-6-astra.");
  });

  it("has every reason in every language", () => {
    for (const lang of ["de", "en", "es", "ar", "hi", "zh-Hans"] as const) {
      setLanguage(lang);
      for (const why of ["not_offered", "older_version", "unknown", "refused"] as const) {
        const text = machineModelText({ ...WINPC, why });
        expect(text).toContain("winpc");
        expect(text).not.toContain("settings.");
        expect(text).not.toMatch(/\{\w+\}/);
      }
    }
  });
});
