// #2671: how the release tree words the core's release forecast.
import { beforeAll, describe, expect, it } from "vitest";

import { setLanguage } from "../../i18n";
import { forecastPart } from "./releaseForecast";

const NOW = new Date(2026, 11, 1, 12, 0);

beforeAll(() => {
  setLanguage("en");
});

describe("forecastPart", () => {
  const range = {
    kind: "range",
    earliest: "2026-12-07",
    likely: "2026-12-09",
    latest: "2026-12-14",
    remaining: 18,
    closed: 56,
    days: 28,
  } as const;

  it("names the likely date and puts the range and its basis in the tooltip", () => {
    const part = forecastPart(range, "2026-12-20", NOW);
    expect(part?.text).toBe("likely 9 Dec");
    expect(part?.late).toBe(false);
    expect(part?.title.split("\n").slice(0, 2)).toEqual([
      "Likely done between 7 Dec and 14 Dec, most likely on 9 Dec.",
      "Based on 56 issues closed in the last 28 days, 18 still open (earlier releases included).",
    ]);
  });

  it("marks a likely date after the due date", () => {
    const part = forecastPart(range, "2026-12-08", NOW);
    expect(part?.late).toBe(true);
    expect(part?.title).toContain("That is after the due date.");
    expect(forecastPart(range, "2026-12-09", NOW)?.late).toBe(false);
    expect(forecastPart(range, undefined, NOW)?.late).toBe(false);
  });

  it("says why there is no date", () => {
    expect(
      forecastPart({ kind: "too_little_history", days: 6, closed: 30 }, null, NOW)?.title,
    ).toBe("A forecast needs 14 days of history, so far: 6.");
    expect(
      forecastPart({ kind: "too_little_history", days: 28, closed: 5 }, null, NOW)?.title,
    ).toBe("A forecast needs 20 issues closed in the last 28 days, so far: 5.");
    const none = forecastPart({ kind: "no_throughput", days: 28 }, null, NOW);
    expect([none?.text, none?.title]).toEqual([
      "no forecast yet",
      "No issue was closed in the last 28 days.",
    ]);
  });

  it("warns about a release that grows and one with no end in sight", () => {
    const growing = forecastPart(
      { kind: "growing", added: 12, closed: 4, remaining: 30 },
      null,
      NOW,
    );
    expect(growing?.text).toBe("growing faster than it shrinks");
    expect(growing?.title).toContain("Last 14 days: 12 added, 4 closed.");
    expect(
      forecastPart({ kind: "not_in_sight", remaining: 900, closed: 21, days: 28 }, null, NOW)?.text,
    ).toBe("no end in sight");
  });

  it("shows nothing without a forecast", () => {
    expect(forecastPart(undefined, "2026-12-08", NOW)).toBeNull();
  });
});
