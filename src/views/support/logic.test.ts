import { describe, expect, it } from "vitest";
import {
  INITIAL_SUPPORT,
  LATER_PAUSE_DAYS,
  LINK_PAUSE_DAYS,
  askAllowed,
  askLater,
  declineAsks,
  localDay,
  paymentLinkOpened,
  readSupportState,
  recordSuccess,
  supportChannel,
  supportWays,
  type SupportLinks,
  type SupportState,
} from "./logic";

const DAY = 24 * 60 * 60 * 1000;
/** Local 9:00 on day `d` after 2026-11-09, so day boundaries do not depend on the time zone. */
const at = (d: number, hour = 9) => new Date(2026, 10, 9 + d, hour).getTime();

/** Applies successes at the given times; returns the final state and which ones asked. */
function run(times: readonly number[], start: SupportState = INITIAL_SUPPORT) {
  let state = start;
  const asks: number[] = [];
  times.forEach((time, i) => {
    const result = recordSuccess(state, time);
    state = result.state;
    if (result.ask) asks.push(i);
  });
  return { state, asks };
}

describe("shared cap with the rating request (#712)", () => {
  it("a closed cap counts the success but neither shows nor counts an ask", () => {
    const ready = run([at(0), at(0, 15), at(1)]).state;
    expect(askAllowed(ready, at(1, 12))).toBe(true);
    const held = recordSuccess(ready, at(1, 12), true);
    expect(held.ask).toBe(false);
    expect(held.state.asks).toBe(0);
    expect(held.state.paused_until).toBe(0);
    expect(held.state.successes).toBe(ready.successes + 1);
    // The next success with an open cap asks.
    expect(recordSuccess(held.state, at(2), false).ask).toBe(true);
  });

  it("the card's answers only change the support counters", () => {
    // Anti-gating: answers return a SupportState and nothing else; the Rust side has a test
    // that saving them leaves `rating.json` and `asks.json` untouched.
    const asked = run([at(0), at(0, 15), at(1), at(1, 12)]).state;
    const keys = Object.keys(INITIAL_SUPPORT).sort();
    for (const answer of [
      askLater(asked, at(2)),
      declineAsks(asked),
      paymentLinkOpened(asked, at(2)),
    ]) {
      expect(Object.keys(answer).sort()).toEqual(keys);
    }
  });
});

describe("support ask timing", () => {
  it("asks on the next success after three successes on two days", () => {
    const { state, asks } = run([at(0), at(0, 15), at(1), at(1, 12)]);
    expect(asks).toEqual([3]);
    expect(state.asks).toBe(1);
    expect(state.successes).toBe(4);
    expect(state.days).toBe(2);
  });

  it("does not ask before the threshold", () => {
    // Three successes, but all on one day: not enough days.
    expect(run([at(0), at(0, 10), at(0, 11), at(0, 12), at(0, 13)]).asks).toEqual([]);
    // Two days, but only two successes before the third one.
    expect(run([at(0), at(1), at(2)]).asks).toEqual([]);
  });

  it("counts calendar days in local time", () => {
    expect(localDay(at(0, 0))).toBe(localDay(at(0, 23)));
    expect(localDay(at(1, 0))).toBe(localDay(at(0, 23)) + 1);
  });

  it("pauses 90 days after an ask or Later and stops after three asks", () => {
    const first = run([at(0), at(1), at(1, 12), at(2)]);
    expect(first.asks).toEqual([3]);
    const later = askLater(first.state, at(2));
    expect(run([at(3), at(LATER_PAUSE_DAYS + 1)], later).asks).toEqual([]);
    const second = run([at(LATER_PAUSE_DAYS + 3)], later);
    expect(second.asks).toEqual([0]);
    const third = run([at(2 * LATER_PAUSE_DAYS + 4)], second.state);
    expect(third.asks).toEqual([0]);
    expect(third.state.asks).toBe(3);
    expect(run([at(5 * LATER_PAUSE_DAYS)], third.state).asks).toEqual([]);
  });

  it("never asks again after declining", () => {
    const { state } = run([at(0), at(1), at(1, 12), at(2)]);
    const declined = declineAsks(state);
    expect(askAllowed(declined, at(1000))).toBe(false);
    expect(run([at(500), at(900)], declined).asks).toEqual([]);
  });

  it("pauses 270 days after a payment link was opened", () => {
    const base = run([at(0), at(1), at(1, 12)]).state;
    const opened = paymentLinkOpened(base, at(1, 13));
    expect(run([at(LINK_PAUSE_DAYS)], opened).asks).toEqual([]);
    expect(run([at(LINK_PAUSE_DAYS + 2)], opened).asks).toEqual([0]);
  });

  it("treats a cancelled checkout as no payment: nothing is marked paid", () => {
    const base = run([at(0), at(1), at(1, 12)]).state;
    const opened = paymentLinkOpened(base, at(2));
    // Only the pause changes; no field records a payment and the cap is untouched.
    expect(Object.keys(opened).sort()).toEqual(Object.keys(INITIAL_SUPPORT).sort());
    expect({ ...opened, paused_until: 0 }).toEqual({ ...base, paused_until: 0 });
  });

  it("never shortens a running pause", () => {
    const long = paymentLinkOpened(INITIAL_SUPPORT, at(0));
    expect(askLater(long, at(1)).paused_until).toBe(long.paused_until);
    expect(long.paused_until).toBe(at(0) + LINK_PAUSE_DAYS * DAY);
  });

  it("reads odd stored values robustly", () => {
    expect(readSupportState(null)).toEqual(INITIAL_SUPPORT);
    expect(readSupportState({ successes: "4", asks: -1, days: 2.7, declined: "yes" })).toEqual({
      ...INITIAL_SUPPORT,
      days: 2,
    });
  });
});

const LINKS: SupportLinks = {
  paypal: "https://www.paypal.com/donate/?hosted_button_id=X",
  kofi: "https://ko-fi.com/x",
  github: "https://github.com/sponsors/x",
  bmac: "https://buymeacoffee.com/x",
  project: "https://github.com/x/y",
};

describe("support channel matrix", () => {
  it("maps builds fail-closed", () => {
    expect(supportChannel({ store: false, os: "macos" })).toBe("direct");
    expect(supportChannel({ store: true, os: "macos" })).toBe("apple-store");
    expect(supportChannel({ store: false, os: "windows" })).toBe("windows");
    expect(supportChannel({ store: true, os: "windows" })).toBe("windows");
    expect(supportChannel({ store: false, os: "other" })).toBe("unknown");
    expect(supportChannel(null)).toBe("unknown");
  });

  it("offers payment links in direct and Windows builds, Buy Me a Coffee behind more", () => {
    for (const channel of ["direct", "windows"] as const) {
      expect(supportWays(channel, LINKS)).toEqual({
        primary: ["paypal", "kofi", "github"],
        more: ["bmac"],
        project: true,
        missing: [],
      });
    }
  });

  it("offers only star and share in the App Store and unknown builds, without naming links", () => {
    for (const channel of ["apple-store", "unknown"] as const) {
      expect(supportWays(channel, { ...LINKS, paypal: "" })).toEqual({
        primary: [],
        more: [],
        project: true,
        missing: [],
      });
    }
  });

  it("hides a way whose link is missing and names it", () => {
    const ways = supportWays("direct", { ...LINKS, kofi: "", bmac: "http://insecure.example" });
    expect(ways.primary).toEqual(["paypal", "github"]);
    expect(ways.more).toEqual([]);
    expect(ways.missing).toEqual(["kofi", "bmac"]);
    const noProject = supportWays("apple-store", { ...LINKS, project: " " });
    expect(noProject.project).toBe(false);
    expect(noProject.missing).toEqual(["project"]);
  });
});
