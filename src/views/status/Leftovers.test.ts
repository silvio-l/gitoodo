// The leftovers in Settings › Storage (#1812): a card only for what needs a decision, one folded line
// for what Gitoodo saves by itself, nothing without leftovers.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { Leftover } from "../../core/types";
import { LeftoverSection } from "./Leftovers";

const NOW = 1_800_000_000_000;

const leftover = (id: string, over: Partial<Leftover> = {}): Leftover => ({
  id,
  host: "local",
  checkout: "/c/app",
  repo: "app",
  number: Number(id),
  reason: "unsaved",
  commits: 1,
  dirty: false,
  // Saved an hour after it showed up: ten minutes from now.
  since: NOW / 1000 - 50 * 60,
  can_backup: true,
  ...over,
});

const render = (leftovers: readonly Leftover[]) =>
  renderToStaticMarkup(
    createElement(LeftoverSection, { leftovers, now: NOW, onChanged: () => undefined }),
  );

/** The markup from an element, by its test id, up to the folded line (or the end). */
const part = (html: string, testId: string): string => {
  const at = html.indexOf(`data-testid="${testId}"`);
  if (at < 0) return "";
  const fold = html.indexOf('data-testid="settings-storage-leftovers-auto"', at + 1);
  return html.slice(html.lastIndexOf("<", at), fold < 0 ? undefined : fold);
};

describe("LeftoverSection (#1812)", () => {
  it("shows nothing without leftovers", () => {
    expect(render([])).toBe("");
  });

  it("gives what Gitoodo saves by itself one folded line, without a card or a count", () => {
    const html = render([leftover("1"), leftover("2", { since: NOW / 1000 - 30 * 60 })]);
    expect(html).not.toContain('data-testid="settings-storage-leftovers-item"');
    expect(html).not.toContain('data-testid="settings-storage-leftovers-count"');
    const auto = part(html, "settings-storage-leftovers-auto");
    expect(auto).toMatch(/^<details/);
    expect(auto).not.toMatch(/^<details[^>]* open/);
    expect(part(html, "settings-storage-leftovers-auto-toggle")).toMatch(
      /2 leftovers are saved automatically by /,
    );
    // The rows are inside, compact, each with its buttons.
    expect(auto).toContain("leftover leftover--compact");
    expect(auto).toContain('data-testid="settings-storage-leftovers-auto-item-1-backup"');
    expect(auto).toContain('data-testid="settings-storage-leftovers-auto-item-1-discard"');
  });

  it("gives a card with its reason to what needs a decision, and counts only that", () => {
    const html = render([
      leftover("1"),
      leftover("2", { can_backup: false, blocked: "not_git" }),
      leftover("3", { blocked: "failed" }),
    ]);
    expect(part(html, "settings-storage-leftovers-count")).toMatch(/^<span[^>]*>2 leftovers</);
    const cards = part(html, "settings-storage-leftovers-item");
    expect(cards).toContain('data-testid="settings-storage-leftovers-item-0-why"');
    expect(cards).toContain('data-testid="settings-storage-leftovers-item-1-why"');
    expect(cards).not.toContain("leftover--compact");
    expect(part(html, "settings-storage-leftovers-auto-toggle")).toMatch(
      /1 leftover is saved automatically/,
    );
  });

  it("says the next round once the time has passed", () => {
    const html = render([leftover("1", { since: NOW / 1000 - 2 * 3600 })]);
    expect(html).toContain("1 leftover is saved automatically in the next round");
  });
});
