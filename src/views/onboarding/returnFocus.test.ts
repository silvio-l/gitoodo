import { describe, expect, it } from "vitest";
import { HELP_BUTTON, restoreFocus, returnTargets, type FocusDocument } from "./returnFocus";

interface Fake {
  readonly id: string;
  focused: boolean;
  getAttribute(name: string): string | null;
  focus(): void;
}

function element(id: string): Fake {
  return {
    id,
    focused: false,
    getAttribute: (name) => (name === "data-testid" ? id : null),
    focus() {
      this.focused = true;
    },
  };
}

/** A page whose body has focus, as after the introduction unmounts, showing the given controls. */
function page(shown: Fake[], active?: Fake): FocusDocument & { body: Element } {
  const body = element("") as unknown as Element;
  return {
    body,
    activeElement: (active ?? body) as unknown as Element,
    querySelector: (selector) =>
      (shown.find((e) => selector === `[data-testid=${JSON.stringify(e.id)}]`) ??
        null) as unknown as Element | null,
  };
}

describe("returnTargets", () => {
  it("returns to Hilfe & Feedback after Hilfe > Erste Schritte", () => {
    expect(returnTargets(element(HELP_BUTTON) as unknown as Element)).toEqual([HELP_BUTTON]);
  });

  it("tries the starting control first and Hilfe & Feedback after it", () => {
    expect(returnTargets(element("settings-help-onboarding") as unknown as Element)).toEqual([
      "settings-help-onboarding",
      HELP_BUTTON,
    ]);
  });

  it("falls back to Hilfe & Feedback without a named control (native Help menu)", () => {
    expect(returnTargets(null)).toEqual([HELP_BUTTON]);
    expect(returnTargets(element("") as unknown as Element)).toEqual([HELP_BUTTON]);
  });
});

describe("restoreFocus", () => {
  // Escape and "Einführung schließen" both end the replay the same way: the app mounts again and
  // focus sits on the page body until the gate puts it back.
  it("focuses the new Hilfe & Feedback button once the app shows it", () => {
    const help = element(HELP_BUTTON);
    expect(restoreFocus(page([help]), [HELP_BUTTON])).toBe(true);
    expect(help.focused).toBe(true);
  });

  it("keeps waiting while the app has not shown any target yet", () => {
    expect(restoreFocus(page([]), [HELP_BUTTON])).toBe(false);
  });

  it("prefers the starting control and falls back when it is gone", () => {
    const start = element("settings-help-onboarding");
    const help = element(HELP_BUTTON);
    restoreFocus(page([help]), [start.id, HELP_BUTTON]);
    expect(help.focused).toBe(true);
    restoreFocus(page([start, help]), [start.id, HELP_BUTTON]);
    expect(start.focused).toBe(true);
  });

  it("leaves focus alone once it is somewhere else than the page body", () => {
    const help = element(HELP_BUTTON);
    const other = element("search");
    expect(restoreFocus(page([help], other), [HELP_BUTTON])).toBe(true);
    expect(help.focused).toBe(false);
  });
});
