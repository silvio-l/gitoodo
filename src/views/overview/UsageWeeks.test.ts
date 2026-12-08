import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { setLanguage } from "../../i18n";
import type { AgentUsageWeeks, UsageWeek } from "./usageHistory";
import { UsageWeeks } from "./UsageWeeks";

const at = (day: number, hour = 0) => new Date(2026, 10, day, hour).getTime();

function week(
  startDay: number,
  peak: number | null,
  current = false,
  resetDay: number | null = null,
): UsageWeek {
  return {
    start: at(startDay),
    end: at(startDay + 7),
    peak,
    current,
    window: resetDay === null ? null : { reset: at(resetDay, 10), running: current },
  };
}

function render(agents: readonly AgentUsageWeeks[]): string {
  setLanguage("en");
  return renderToStaticMarkup(createElement(UsageWeeks, { agents }));
}

describe("UsageWeeks (#2411)", () => {
  it("combines multiple agents into one compact section and table", () => {
    const html = render([
      {
        agent: "claude_code",
        weeks: [week(9, null), week(16, 48, false, 22), week(23, 100, true, 29)],
      },
      {
        agent: "codex",
        weeks: [week(9, null), week(16, null), week(23, 100, true, 30)],
      },
      {
        agent: "antigravity",
        weeks: [week(9, null), week(16, 0, false, 20), week(23, 75, true, 27)],
      },
    ]);
    // One section and one table regardless of how many agents participate.
    expect(html.match(/data-testid="overview-usage-weeks"/g)).toHaveLength(1);
    expect(html.match(/data-testid="overview-usage-weeks-table"/g)).toHaveLength(1);
    // One row per agent, all three visible together.
    expect(html.match(/data-testid="overview-usage-agent"/g)).toHaveLength(3);
    expect(html).toContain("Claude Code");
    expect(html).toContain("Codex");
    expect(html).toContain("Antigravity");
    // The explanation lives behind the section's HelpTip instead of repeating per agent.
    expect(html.match(/data-testid="overview-help-usage-weeks"/g)).toHaveLength(1);
    // Running subscription window reset shown once per agent row.
    expect(html.match(/data-testid="overview-usage-week-window"/g)).toHaveLength(3);
    // Empty weeks show a quiet dash (accessible as "no data") without a bar; 0 % keeps its bar.
    expect(html.match(/class="usage-weeks__dash"/g)).toHaveLength(4);
    expect(html.match(/class="usage-weeks__track"/g)).toHaveLength(5);
    expect(html).toContain("no data");
    expect(html).toContain("0%");
    expect(html).toContain("75%");
    expect(html).toContain("100%");
  });

  it("keeps participating agents visible even when no week has been recorded", () => {
    const html = render([
      {
        agent: "claude_code",
        weeks: [week(16, null), week(23, null, true, 29)],
      },
      {
        agent: "codex",
        weeks: [week(16, null), week(23, null, true, 30)],
      },
    ]);
    expect(html).toContain('data-testid="overview-usage-weeks-none"');
    expect(html).toContain('data-testid="overview-usage-weeks-table"');
    expect(html.match(/data-testid="overview-usage-agent"/g)).toHaveLength(2);
  });

  it("renders nothing when the agent list is empty", () => {
    expect(render([])).toBe("");
  });
});
