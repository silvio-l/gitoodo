import { describe, expect, it } from "vitest";
import { askToProblem, cleanLogin } from "./askToModel";

describe("askToModel (#1511)", () => {
  it("cleans what was typed", () => {
    expect(cleanLogin("  @silvio ")).toBe("silvio");
    expect(cleanLogin("@@maik")).toBe("maik");
  });

  it("takes a person's login and refuses placeholders, blanks and system accounts", () => {
    expect(askToProblem("silvio")).toBeNull();
    expect(askToProblem("Maik-L")).toBeNull();
    expect(askToProblem("")).toBe("blank");
    expect(askToProblem("two words")).toBe("spaces");
    for (const login of ["human", "X", "nobody", "-to-"]) {
      expect(askToProblem(login)).toBe("placeholder");
    }
    for (const login of ["ghost", "renovate[bot]", "project_12_bot", "forgejo-actions"]) {
      expect(askToProblem(login)).toBe("system");
    }
  });
});
