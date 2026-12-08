import { describe, expect, it } from "vitest";
import type { DayActivity } from "../../core/api";
import type { SnapshotEvent } from "../../core/types";
import {
  INITIAL_SUPPORT,
  LATER_PAUSE_DAYS,
  LINK_PAUSE_DAYS,
  askLater,
  declineAsks,
  offerReview,
  paymentLinkOpened,
  recordAsk,
  recordSuccess,
  reviewAsk,
  type SupportState,
} from "../support/logic";
import {
  metricScope,
  readLastWeek,
  reviewDue,
  reviewPeriod,
  reviewSummary,
  reviewWeek,
  type ReviewDue,
} from "./model";
import { activityDays, weekTotals } from "../overview/dashboardModel";

const DAY = 24 * 60 * 60 * 1000;
/** Local 9:00 on day `d` after Monday 2026-11-09. */
const at = (d: number, hour = 9) => new Date(2026, 10, 9 + d, hour);
const MONDAY = 1;

/** Simulates the app over `days` launches (one per entry) and returns which ones offered. */
function launches(days: readonly number[], enabled = true): number[] {
  let lastWeek: number | null = null;
  const offered: number[] = [];
  for (const d of days) {
    const week = reviewWeek(at(d), MONDAY);
    const due: ReviewDue = reviewDue({ enabled, lastWeek, week });
    if (due === "start") lastWeek = week;
    if (due === "due") {
      offered.push(d);
      // Offering stores the week, whether the card is then closed, ignored or used.
      lastWeek = week;
    }
  }
  return offered;
}

describe("weekly review timing", () => {
  it("starts quietly, then offers once per week", () => {
    // Launches on Mon, Wed, Sun, next Mon, Tue, the Monday after and a Friday.
    expect(launches([0, 2, 6, 7, 8, 14, 18])).toEqual([7, 14]);
  });

  it("weeks follow the region's first weekday", () => {
    // Sunday 2026-11-15 belongs to the Monday week of the 9th, but starts a Sunday week.
    expect(reviewWeek(at(6), MONDAY)).toBe(at(0, 0).getTime());
    expect(reviewWeek(at(6), 7)).toBe(at(6, 0).getTime());
  });

  it("never offers while switched off, and resumes after switching on", () => {
    expect(launches([0, 7, 14, 21], false)).toEqual([]);
    const week = reviewWeek(at(21), MONDAY);
    expect(reviewDue({ enabled: false, lastWeek: 0, week })).toBe("off");
    expect(reviewDue({ enabled: true, lastWeek: reviewWeek(at(14), MONDAY), week })).toBe("due");
  });

  it("a dismissed review stays away for the rest of the week", () => {
    const week = reviewWeek(at(7), MONDAY);
    expect(reviewDue({ enabled: true, lastWeek: week, week })).toBe("done");
    expect(reviewDue({ enabled: true, lastWeek: week, week: reviewWeek(at(13), MONDAY) })).toBe(
      "done",
    );
    expect(reviewDue({ enabled: true, lastWeek: week, week: reviewWeek(at(14), MONDAY) })).toBe(
      "due",
    );
  });

  it("reads the stored week leniently", () => {
    expect(readLastWeek(null)).toBeNull();
    expect(readLastWeek("abc")).toBeNull();
    expect(readLastWeek("-5")).toBeNull();
    expect(readLastWeek("1762729200000")).toBe(1_762_729_200_000);
  });
});

function day(part: Partial<DayActivity>): DayActivity {
  return { closedIssues: 0, mergedPulls: 0, answered: 0, leftWaiting: 0, ...part };
}

describe("weekly review content", () => {
  it("shows answered questions, median answer time, merged pulls and throughput", () => {
    expect(
      reviewSummary([
        day({ answered: 3, answerSecs: [600, 3600, 7200], mergedPulls: 2 }),
        day({ answered: 1, answerSecs: [4000], closedIssues: 5 }),
      ]),
    ).toEqual({ answered: 4, medianAnswerSecs: 3800, mergedPulls: 2, closedIssues: 5 });
  });

  it("skips a quiet week", () => {
    expect(reviewSummary([day({ leftWaiting: 3 })])).toBeNull();
    expect(reviewSummary([])).toBeNull();
    expect(reviewSummary(undefined)).toBeNull();
  });

  it("looks back on the last full week, from its first local midnight to the running week", () => {
    // Wednesday 18 Nov 2026: the Monday week of the 9th; a Sunday week starts on the 8th.
    const monday = reviewPeriod(at(9, 15), MONDAY);
    expect(monday.start).toEqual(at(0, 0));
    expect(monday.end).toEqual(at(7, 0));
    expect(monday.days).toEqual([0, 1, 2, 3, 4, 5, 6].map((d) => at(d, 0)));
    expect(reviewPeriod(at(9, 15), 7).start).toEqual(at(-1, 0));
    // Over the clock change (25 Oct 2026 in Europe) every day still starts at 00:00.
    const change = reviewPeriod(new Date(2026, 10, 2, 9), MONDAY);
    expect(change.days.map((d) => d.getHours())).toEqual([0, 0, 0, 0, 0, 0, 0]);
    expect(change.days[6]).toEqual(new Date(2026, 10, 1));
  });

  it("shows the same four figures as the overview's bars for that week (#1388)", () => {
    // Monday 23 Nov 2026: the overview's twelve weeks and the review's last week.
    const now = new Date(2026, 10, 23, 10);
    const days = activityDays(now, MONDAY);
    const activity = days.map((_, i) =>
      day({
        closedIssues: i % 3,
        mergedPulls: i % 2,
        answered: i % 4 === 0 ? 2 : 0,
        ...(i % 4 === 0 ? { answerSecs: [600 * (i + 1), 60 * i] } : {}),
      }),
    );
    const period = reviewPeriod(now, MONDAY);
    const from = days.findIndex((d) => d.getTime() === period.start.getTime());
    const summary = reviewSummary(activity.slice(from, from + 7));
    const week = weekTotals(days, activity).find(
      (w) => w.start.getTime() === period.start.getTime(),
    );
    expect(summary).not.toBeNull();
    expect(week).toBeDefined();
    expect(summary).toEqual({
      answered: week?.answered,
      medianAnswerSecs: week?.medianAnswerSecs,
      mergedPulls: week?.mergedPulls,
      closedIssues: week?.closedIssues,
    });
  });

  it("covers every account's dashboard repos once all accounts synced", () => {
    const snap = (account: string, repos: string[], synced = true): SnapshotEvent => ({
      account,
      questions: [],
      dashboard: repos.map((full_name) => ({ full_name, counts: [], pulls: [] })),
      error: null,
      repos: null,
      synced,
    });
    expect(metricScope([snap("a", ["o/x"])], 2)).toBeNull();
    expect(metricScope([snap("a", ["o/x"]), snap("b", [], false)], 2)).toBeNull();
    // Rows not read yet in this run are no scope of zero repos.
    expect(
      metricScope([snap("a", ["o/x"]), { ...snap("b", []), rows_pending: true }], 2),
    ).toBeNull();
    expect(metricScope([snap("b", ["o/y"]), snap("a", ["o/x", "o/x"])], 2)).toEqual([
      { account: "a", repo: "o/x" },
      { account: "b", repo: "o/y" },
    ]);
  });
});

/** Three successes over two days: past the ask threshold. */
function experienced(): SupportState {
  let state = INITIAL_SUPPORT;
  for (const time of [at(0), at(0, 15), at(1)]) state = recordSuccess(state, time.getTime()).state;
  return state;
}

describe("support ask inside the weekly review", () => {
  it("keeps the thresholds: no ask before three successes on two days", () => {
    const one = recordSuccess(INITIAL_SUPPORT, at(0).getTime()).state;
    expect(reviewAsk(one, at(7).getTime(), false)).toBe(false);
    expect(reviewAsk(experienced(), at(7).getTime(), false)).toBe(true);
  });

  it("counts as an ask and starts the 90-day pause", () => {
    const shown = recordAsk(experienced(), at(7).getTime());
    expect(shown.asks).toBe(1);
    expect(shown.paused_until).toBe(at(7).getTime() + LATER_PAUSE_DAYS * DAY);
    expect(reviewAsk(shown, at(14).getTime(), false)).toBe(false);
    expect(reviewAsk(shown, at(7 + LATER_PAUSE_DAYS).getTime(), false)).toBe(true);
  });

  it("stops after three asks, whether from reviews or after answers", () => {
    let state = experienced();
    let time = at(7).getTime();
    state = recordAsk(state, time);
    time += (LATER_PAUSE_DAYS + 1) * DAY;
    const success = recordSuccess(state, time);
    expect(success.ask).toBe(true);
    state = success.state;
    time += (LATER_PAUSE_DAYS + 1) * DAY;
    expect(reviewAsk(state, time, false)).toBe(true);
    state = recordAsk(state, time);
    expect(state.asks).toBe(3);
    expect(reviewAsk(state, time + 1000 * DAY, false)).toBe(false);
    expect(recordSuccess(state, time + 1000 * DAY).ask).toBe(false);
  });

  it("respects the 270-day pause after a payment link and Nicht mehr fragen", () => {
    const opened = paymentLinkOpened(experienced(), at(2).getTime());
    expect(reviewAsk(opened, at(2 + LATER_PAUSE_DAYS + 1).getTime(), false)).toBe(false);
    expect(reviewAsk(opened, at(2 + LINK_PAUSE_DAYS + 1).getTime(), false)).toBe(true);
    expect(reviewAsk(declineAsks(experienced()), at(500).getTime(), false)).toBe(false);
    const later = askLater(experienced(), at(2).getTime());
    expect(reviewAsk(later, at(3).getTime(), false)).toBe(false);
  });

  it("allows at most one prompt per session", () => {
    const state = experienced();
    // The review prompted first: the answer afterwards shows no inline ask.
    const afterReview = recordSuccess(state, at(7).getTime(), true);
    expect(afterReview.ask).toBe(false);
    expect(afterReview.state.asks).toBe(0);
    expect(afterReview.state.successes).toBe(state.successes + 1);
    // The inline ask came first: the review carries no ask in the same session.
    expect(reviewAsk(state, at(7).getTime(), true)).toBe(false);
  });
});

describe("weekly review under the shared prompt cap (#707, #712)", () => {
  /** A stand-in for the Rust cap (`claim_review`): one prompt per session, then `null`. */
  function session(lastAskDaysAgo: number | null) {
    let prompted = false;
    const calls: boolean[] = [];
    const claim = (carryAsk: boolean) => {
      calls.push(carryAsk);
      if (prompted) return Promise.resolve(null);
      prompted = true;
      return Promise.resolve(carryAsk && (lastAskDaysAgo === null || lastAskDaysAgo >= 14));
    };
    return { claim, calls };
  }

  it("carries the ask when the support rules and the cap allow it, and records it", async () => {
    const state = experienced();
    const cap = session(null);
    const result = await offerReview(state, at(7).getTime(), cap.claim);
    expect(cap.calls).toEqual([true]);
    expect(result.offer).toEqual({ ask: true });
    expect(result.state.asks).toBe(1);
    expect(result.state.paused_until).toBeGreaterThan(at(7).getTime());
  });

  it("shows without the ask within 14 days of another ask (e.g. the rating request)", async () => {
    const state = experienced();
    const result = await offerReview(state, at(7).getTime(), session(7).claim);
    expect(result.offer).toEqual({ ask: false });
    expect(result.state).toBe(state);
  });

  it("waits for a later session when the cap already prompted this session", async () => {
    const state = experienced();
    const cap = session(null);
    await cap.claim(false); // the inline card or the rating request came first
    const result = await offerReview(state, at(7).getTime(), cap.claim);
    expect(result.offer).toBeNull();
    expect(result.state).toBe(state);
  });

  it("never asks the cap to carry an ask the support rules do not allow", async () => {
    const declined = declineAsks(experienced());
    const cap = session(null);
    const result = await offerReview(declined, at(7).getTime(), cap.claim);
    expect(cap.calls).toEqual([false]);
    expect(result.offer).toEqual({ ask: false });
    expect(result.state).toBe(declined);
  });
});
