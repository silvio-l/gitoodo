// The onboarding page scrolls under a sticky bar: focus must stop below it (#1054, WCAG 2.4.11).
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const css = readFileSync(fileURLToPath(new URL("Onboarding.css", import.meta.url)), "utf8").replace(
  /\/\*[\s\S]*?\*\//g,
  "",
);
const view = readFileSync(fileURLToPath(new URL("OnboardingView.tsx", import.meta.url)), "utf8");

function rule(selector: string): string {
  const match = new RegExp(`(?:^|\\})\\s*${selector.replace(".", "\\.")}\\s*\\{([^}]*)\\}`).exec(
    css,
  );
  return match?.[1] ?? "";
}

describe("onboarding focus below the sticky bar", () => {
  it("keeps the bar sticky and pads the scroll port by its measured height", () => {
    expect(rule(".onboarding__bar")).toMatch(/position:\s*sticky/);
    expect(rule(".onboarding")).toMatch(
      /scroll-padding-block-start:\s*calc\(var\(--onboarding-bar-size,/,
    );
  });

  it("measures the bar into --onboarding-bar-size", () => {
    expect(view).toContain('"--onboarding-bar-size"');
  });
});
