import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { setLanguage } from "../i18n";
import {
  bubblePlace,
  HELP_TIP_CLOSED,
  HelpTip,
  helpTipNext,
  helpTipOpen,
  type HelpTipEvent,
  type HelpTipState,
} from "./HelpTip";

const run = (...events: HelpTipEvent[]): HelpTipState =>
  events.reduce(helpTipNext, HELP_TIP_CLOSED);

describe("help tip (#1847)", () => {
  it("shows at once on hover and on focus, and goes with them", () => {
    expect(helpTipOpen(HELP_TIP_CLOSED)).toBe(false);
    expect(helpTipOpen(run("enter"))).toBe(true);
    expect(helpTipOpen(run("enter", "leave"))).toBe(false);
    expect(helpTipOpen(run("focus"))).toBe(true);
    expect(helpTipOpen(run("focus", "blur"))).toBe(false);
  });

  it("stays open after a click or tap until the next one, and opens on a tap alone", () => {
    // Mouse: hover opens, the click keeps it past leaving, a second click closes.
    expect(helpTipOpen(run("enter", "toggle", "leave"))).toBe(true);
    expect(helpTipOpen(run("enter", "toggle", "toggle"))).toBe(false);
    // Touch has no hover: the tap opens, the next tap closes.
    expect(helpTipOpen(run("toggle"))).toBe(true);
    expect(helpTipOpen(run("toggle", "toggle"))).toBe(false);
    // A click that closed it while hovering opens it again with the next click.
    expect(helpTipOpen(run("enter", "toggle", "toggle", "toggle"))).toBe(true);
  });

  it("closes on Escape until the next hover or focus, and on a press elsewhere", () => {
    expect(helpTipOpen(run("enter", "escape"))).toBe(false);
    expect(helpTipOpen(run("focus", "escape"))).toBe(false);
    expect(helpTipOpen(run("toggle", "escape"))).toBe(false);
    expect(helpTipOpen(run("focus", "escape", "blur", "focus"))).toBe(true);
    expect(helpTipOpen(run("enter", "escape", "leave", "enter"))).toBe(true);
    expect(helpTipOpen(run("toggle", "outside"))).toBe(false);
    // Elsewhere lets go of a kept bubble only; hover or focus still hold it.
    expect(helpTipOpen(run("focus", "toggle", "outside"))).toBe(true);
  });

  it("is a labelled button described by its text, without a control inside", () => {
    setLanguage("en");
    const html = renderToStaticMarkup(
      createElement(HelpTip, { text: "How long it lasts.", label: "Quota lasts", testId: "h" }),
    );
    expect(html).toContain('type="button"');
    expect(html).toContain('aria-label="What does “Quota lasts” mean?"');
    const described = /aria-describedby="([^"]+)"/.exec(html)?.[1];
    expect(described).toMatch(/-tip$/);
    expect(html).toContain('data-testid="h"');
    expect(html.match(/<button/g)).toHaveLength(1);
    // The icon is decoration; the name is the label.
    expect(html).toContain('aria-hidden="true"');
  });

  it("places the bubble below the icon at its start edge, inside the window", () => {
    const view = { width: 900, height: 700 };
    const bubble = { width: 288, height: 80 };
    const icon = { left: 300, right: 324, top: 100, bottom: 124 };
    expect(bubblePlace(icon, bubble, view, false)).toEqual({ left: 292, top: 130 });
    // Right to left it ends at the icon's right edge.
    expect(bubblePlace(icon, bubble, view, true)).toEqual({ left: 324 + 8 - 288, top: 130 });
    // Near the window's end it moves in, near the bottom it goes above.
    const corner = { left: 880, right: 896, top: 650, bottom: 670 };
    expect(bubblePlace(corner, bubble, view, false)).toEqual({ left: 900 - 8 - 288, top: 564 });
    const start = { left: 2, right: 26, top: 10, bottom: 34 };
    expect(bubblePlace(start, bubble, view, true).left).toBe(8);
  });
});
