import { describe, expect, it } from "vitest";
import { BUSY_SELECTOR, isUiCalm } from "./uiCalm";

/** A root that contains exactly the elements matching `present`. */
function root(present: readonly string[]): ParentNode {
  return {
    querySelector: (selector: string) =>
      selector.split(", ").some((part) => present.includes(part)) ? ({} as Element) : null,
  } as unknown as ParentNode;
}

describe("ui calm flag for the rating request (#712)", () => {
  it("is calm without onboarding, setup or an error bar", () => {
    expect(isUiCalm(root([]))).toBe(true);
  });

  it("is busy during onboarding, setup or with a visible error bar", () => {
    for (const busy of [
      '[data-testid="onboarding-view"]',
      '[data-testid="settings-setup-page"]',
      ".error-bar",
    ]) {
      expect(BUSY_SELECTOR).toContain(busy);
      expect(isUiCalm(root([busy]))).toBe(false);
    }
  });
});
