import { readFileSync } from "node:fs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { DayActivity } from "../../core/api";
import { setLanguage } from "../../i18n";
import type { ActivityLoad } from "./dashboardModel";
import { TodayStrip } from "./TodayStrip";

const day = (over: Partial<DayActivity> = {}): DayActivity => ({
  closedIssues: 0,
  mergedPulls: 0,
  answered: 0,
  leftWaiting: 0,
  ...over,
});

// Seven full days with 10 merges, 14 closed and 7 answers in all, then today: 3, 1, 1.
const days = [
  day({ mergedPulls: 9 }),
  ...Array.from({ length: 7 }, (_, i) =>
    day({ mergedPulls: i < 3 ? 2 : i < 7 ? 1 : 0, closedIssues: 2, answered: 1 }),
  ),
  day({ mergedPulls: 3, closedIssues: 1, answered: 1 }),
];
const ready: ActivityLoad = {
  state: "ready",
  data: { days, answered: 8, medianAnswerSecs: 600 },
};

const render = (load: ActivityLoad) => renderToStaticMarkup(createElement(TodayStrip, { load }));

const text = (html: string) => html.replace(/<[^>]+>/g, "|").replace(/\|+/g, "|");

afterEach(() => {
  setLanguage("en");
});

describe("today strip", () => {
  it("shows today's figures with the week's daily average and a quiet arrow", () => {
    setLanguage("de");
    const html = render(ready);
    expect(html).toContain('aria-label="Heute"');
    expect(html).toContain('data-testid="overview-today"');
    expect(text(html)).toContain("|Gemergt, heute|3|↑|über dem Schnitt|Ø Woche: 1,4|");
    expect(text(html)).toContain("|Geschlossen, heute|1|↓|");
    expect(text(html)).toContain("|Ø Woche: 2|");
    // On the average: no arrow, only the words for screen readers.
    expect(text(html)).toContain("|Beantwortet, heute|1|im Schnitt|Ø Woche: 1|");
    expect(html.match(/aria-hidden="true">[↑↓]</g)).toHaveLength(2);
  });

  it("names the definition on hover in every tile", () => {
    setLanguage("en");
    const html = render(ready);
    const hint = "Since midnight. Week avg: per day over the last 7 full days, today not included.";
    expect(html.split(`title="${hint}"`)).toHaveLength(4);
    expect(text(html)).toContain("|Merged today|3|↑|above average|Week avg: 1.4|");
    expect(text(html)).toContain("|Closed today|1|↓|below average|Week avg: 2|");
  });

  it("shows a dash while reading, never a zero", () => {
    setLanguage("en");
    const html = render({ state: "loading" });
    expect(text(html)).toContain("|Merged today|–|reading …|");
    expect(html).not.toContain("↑");
    expect(text(render({ state: "error" }))).toContain("|Closed today|–|not loaded|");
  });

  it("without seven full days the average is a dash and no arrow shows", () => {
    setLanguage("en");
    const short: ActivityLoad = {
      state: "ready",
      data: { days: days.slice(-3), answered: 0, medianAnswerSecs: null },
    };
    const html = render(short);
    expect(text(html)).toContain("|Merged today|3|Week avg: –|");
    expect(html).not.toMatch(/[↑↓]/);
  });

  it("lays its four tiles out like the week strip, above it", () => {
    const css = readFileSync(new URL("./OverviewView.css", import.meta.url), "utf8");
    // No grid of its own: the strip follows `.kpis` (two by two, one row of four when wide).
    expect(css).not.toMatch(/\.kpis--day\s*\{/);
    const view = readFileSync(new URL("./OverviewView.tsx", import.meta.url), "utf8");
    expect(view.indexOf("<TodayStrip")).toBeLessThan(view.indexOf('data-testid="overview-kpis"'));
    expect(render(ready).match(/<li /g)).toHaveLength(4);
  });

  it("shows today's lead time against the week's, longer pointing up (#1811)", () => {
    setLanguage("de");
    const withLead: ActivityLoad = {
      state: "ready",
      data: {
        days: [...days.slice(0, -1), day({ mergedPulls: 3, medianLeadSecs: 5 * 3600 })],
        answered: 8,
        medianAnswerSecs: 600,
        medianLeadWeekSecs: 2 * 3600,
      },
    };
    const html = render(withLead);
    expect(html).toContain('data-testid="overview-today-lead"');
    // What the lead time counts sits behind a question mark, not in a late native tooltip (#1847).
    expect(html).toContain('data-testid="overview-help-lead"');
    expect(html).toContain('aria-label="Was heißt „Durchlaufzeit, heute“?"');
    expect(html.slice(html.indexOf('data-testid="overview-today-lead"'))).not.toContain("title=");
    expect(text(html)).toMatch(/\|Durchlaufzeit, heute\|5[^|]*\|↑\|länger [^|]*\|Median Woche: 2/);
  });

  it("says so when nothing was merged today, and reads older figures without lead times", () => {
    setLanguage("en");
    const html = render(ready);
    expect(text(html)).toContain("|Lead time today|–|Nothing merged today yet · Week median: –|");
  });
});
