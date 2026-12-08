// The notification step announces its result: the status region is always rendered, the result
// text sits inside it (#1308, WCAG 4.1.3).
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const view = readFileSync(fileURLToPath(new URL("OnboardingView.tsx", import.meta.url)), "utf8");

describe("onboarding notification result", () => {
  it("renders the result inside a persistent role=status container", () => {
    const open = view.indexOf('data-testid="onboarding-notify-status"');
    expect(open).toBeGreaterThan(0);
    expect(view.slice(open - 40, open)).toContain('role="status"');
    const close = view.indexOf("</div>", open);
    const inside = view.slice(open, close);
    expect(inside).toContain("onboarding-notify-granted");
    expect(inside).toContain("onboarding-notify-unknown");
    // The container itself is not conditional.
    expect(view.slice(open - 120, open)).not.toContain("&&");
  });
});
