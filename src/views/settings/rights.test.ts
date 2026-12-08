import { describe, expect, it } from "vitest";

import type { RightNeed } from "../../core/types";
import { rightsFix, rightsModeOf, scopeTerm, wizardModeFor } from "./rights";

const need = (right: RightNeed["right"], scopes: string[], role: RightNeed["role"]): RightNeed => ({
  right,
  key: `rights.${right}`,
  scopes,
  permissions: [],
  role,
  optional: false,
});

describe("token rights (#567)", () => {
  it("names scopes in the words of each forge's token page", () => {
    expect(scopeTerm("gitea", "write:repository")).toBe("repository: Read and write");
    expect(scopeTerm("gitea", "read:user")).toBe("user: Read");
    expect(scopeTerm("github", "repo:status")).toBe("repo:status");
    expect(scopeTerm("gitlab", "api")).toBe("api");
  });

  it("asks for one scope per missing right, covered scopes once, and the highest role", () => {
    const fix = rightsFix([
      need("push", ["write:repository"], "write"),
      need("labels", ["write:issue"], "write"),
      need("issues", ["write:issue"], "write"),
      need("repo_settings", ["write:repository"], "admin"),
      need("statuses", ["repo", "repo:status"], "write"),
    ]);
    expect(fix).toEqual({ scopes: ["write:repository", "write:issue", "repo"], role: "admin" });
    expect(rightsFix([need("push", ["repo"], "write")]).role).toBe("write");
    expect(rightsFix([])).toEqual({ scopes: [], role: null });
  });

  it("asks the core only for the working modes", () => {
    expect(rightsModeOf("questions")).toBeNull();
    expect(rightsModeOf("direct")).toBe("direct");
    expect(rightsModeOf("orchestrator")).toBe("orchestrator");
  });

  it("preselects the operating mode chosen in onboarding or set in the app (#732)", () => {
    expect(wizardModeFor("orchestrator")).toBe("orchestrator");
    expect(wizardModeFor("direct")).toBe("direct");
    // Without a stored mode the app runs direct.
    expect(wizardModeFor(undefined)).toBe("direct");
  });
});
