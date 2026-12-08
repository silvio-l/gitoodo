import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { DayActivity } from "../../core/api";
import { setLanguage } from "../../i18n";
import { ActivityPanel } from "./ActivityPanel";

const day = (n: number): DayActivity => ({
  closedIssues: n % 3,
  mergedPulls: n % 2,
  answered: n % 4,
  leftWaiting: 0,
});

const dates = (count: number): Date[] =>
  Array.from({ length: count }, (_, i) => new Date(2026, 0, 1 + i));

function render(): string {
  setLanguage("en");
  const weekDays = dates(84);
  const yearDays = dates(365);
  return renderToStaticMarkup(
    createElement(ActivityPanel, {
      days: weekDays,
      load: {
        state: "ready",
        data: { days: weekDays.map((_, i) => day(i)), answered: 5, medianAnswerSecs: 60 },
      },
      yearDays,
      year: yearDays.map((_, i) => day(i)),
      onRetry: () => undefined,
      liveLeftWaiting: 0,
    }),
  );
}

describe("activity panel legends (#2338)", () => {
  it("puts the series legend right under the weekly bars, before the heat map and its scale", () => {
    const html = render();
    const bars = html.indexOf('class="activity__weeks"');
    const legend = html.indexOf('data-testid="overview-activity-readout"');
    const heat = html.indexOf('class="activity__heat-wrap"');
    const scale = html.indexOf('class="activity__scale"');
    expect(bars).toBeGreaterThanOrEqual(0);
    expect(legend).toBeGreaterThan(bars);
    expect(heat).toBeGreaterThan(legend);
    expect(scale).toBeGreaterThan(heat);
  });
});
