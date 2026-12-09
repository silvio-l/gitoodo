import { afterEach, describe, expect, it } from "vitest";
import type { DispatcherStatus, DispatcherStatusReply, MachinePlaces } from "../../core/types";
import { LANGS, setLanguage } from "../../i18n";
import { workerCount, workerCountTexts } from "./workerPlaces";

function machine(
  name: string,
  running: number,
  places: number,
  extra: Partial<MachinePlaces> = {},
): MachinePlaces {
  return { name, online: true, running, places, ...extra };
}

function reply(status: Partial<DispatcherStatus>): DispatcherStatusReply {
  return {
    state: "running",
    status: {
      usage: {
        five_hour: null,
        seven_day: null,
        models: {},
        updated_at: null,
        stale: false,
        source: null,
      },
      threshold_percent: 90,
      throttled: false,
      locked_until: null,
      workers: 0,
      max_workers: 8,
      queued: 0,
      ...status,
    },
  };
}

const fleet = [
  machine("macstudio", 2, 3, { local: true }),
  machine("hpbox", 1, 1),
  machine("macbook-setup", 0, 1),
];

afterEach(() => {
  setLanguage("de");
});

describe("worker count in the status bar", () => {
  it("counts the workers and free places over all machines", () => {
    setLanguage("en");
    const count = workerCount(reply({ places: fleet }), true, false);
    expect(count).toMatchObject({ kind: "counting", running: 3, places: 5, free: 2, capped: null });
    const texts = workerCountTexts(count);
    expect(texts?.lead).toBe("Workers: 3 of 5");
    expect(texts?.rest).toBe("2 free");
    expect(texts?.title.split("\n")).toEqual([
      "Workers: 3 of 5 · 2 free",
      "macstudio 2/3 · hpbox 1/1 · macbook-setup 0/1",
      "A click opens the sessions.",
    ]);
  });

  it("leaves out the places of machines that are offline or paused, and keeps their workers", () => {
    setLanguage("en");
    const count = workerCount(
      reply({
        places: [
          machine("macstudio", 1, 3, { local: true }),
          machine("hpbox", 1, 2, { paused: true }),
          machine("nas", 0, 4, { online: false }),
        ],
      }),
      true,
      false,
    );
    expect(count).toMatchObject({ kind: "counting", running: 2, places: 3, free: 2 });
    const title = workerCountTexts(count)?.title.split("\n");
    expect(title?.[0]).toBe("Workers: 2 of 3 · 2 free");
    expect(title?.[1]).toBe("macstudio 1/3 · hpbox 1/2, takes no new ones · nas unreachable");

    // Stale running count on an offline machine must never inflate the status bar.
    const offlineStale = workerCount(
      reply({
        workers: 4,
        max_workers: 10,
        places: [
          machine("macstudio", 4, 5, { local: true }),
          machine("hpbox", 1, 1, { online: false }),
        ],
      }),
      true,
      false,
    );
    expect(offlineStale).toMatchObject({ kind: "counting", running: 4, places: 5, free: 1 });
  });

  it("shows sleeping test machines and waking workers without counting their slots", () => {
    setLanguage("en");
    const count = workerCount(
      reply({
        places: [
          machine("macstudio", 2, 3, { local: true }),
          machine("box", 1, 2, { online: false }),
        ],
        host_sleep: {
          lab: { sleeping: true, waking: false },
          box: { sleeping: true, waking: true },
        },
      }),
      true,
      false,
    );
    expect(count).toMatchObject({ running: 2, places: 3, free: 1 });
    const title = workerCountTexts(count)?.title;
    expect(title).toContain("lab is asleep.");
    expect(title).toContain("box is waking up…");
    expect(title).not.toContain("box unreachable");
  });

  it("holds the places to the total limit and says so", () => {
    setLanguage("de");
    const count = workerCount(reply({ places: fleet, max_workers: 4 }), true, false);
    expect(count).toMatchObject({ places: 4, free: 1, capped: 4 });
    expect(workerCountTexts(count)?.title).toContain("Höchstens 4 Worker gleichzeitig");
  });

  it("reads naturally with no worker running and with every place taken", () => {
    setLanguage("en");
    const idle = workerCountTexts(
      workerCount(reply({ places: [machine("macstudio", 0, 5, { local: true })] }), true, false),
    );
    expect([idle?.lead, idle?.rest]).toEqual(["Workers: none active", "5 free"]);
    const full = workerCountTexts(
      workerCount(reply({ places: [machine("macstudio", 2, 2, { local: true })] }), true, false),
    );
    expect([full?.lead, full?.rest]).toEqual(["Workers: 2 of 2", "all taken"]);
    const none = workerCountTexts(
      workerCount(
        reply({ places: [machine("macstudio", 0, 2, { local: true, paused: true })] }),
        true,
        false,
      ),
    );
    expect([none?.lead, none?.rest]).toEqual(["Workers: no free place", null]);
  });

  it("says why nothing starts only while places are free", () => {
    setLanguage("de");
    const waits = ["No new session starts: Claude Code: limit reached"];
    const open = workerCount(reply({ places: fleet, host_waits: 2 }), true, false);
    const title = workerCountTexts(open, waits)?.title ?? "";
    expect(title).toContain(waits[0]);
    expect(title).toContain("2 Issues warten auf einen passenden Rechner");
    const taken = workerCount(
      reply({ places: [machine("macstudio", 3, 3, { local: true })] }),
      true,
      false,
    );
    expect(workerCountTexts(taken, waits)?.title).not.toContain(waits[0]);
  });

  it("says paused while no repo has its autopilot on, with the workers finishing", () => {
    setLanguage("de");
    const count = workerCount(reply({ places: fleet, stopped: "no_autopilot" }), true, false);
    expect(count).toMatchObject({ kind: "stopped", reason: "no_autopilot", running: 3 });
    const texts = workerCountTexts(count);
    expect([texts?.lead, texts?.rest]).toEqual(["Worker: pausiert", "3 laufen aus"]);
    const calm = workerCountTexts(
      workerCount(reply({ places: [], stopped: "no_autopilot" }), true, false),
    );
    expect([calm?.lead, calm?.rest]).toEqual(["Worker: pausiert", null]);
  });

  it("says stopped at once when the app stops everything", () => {
    setLanguage("de");
    const count = workerCount(reply({ places: fleet }), true, true);
    expect(count).toMatchObject({ kind: "stopped", reason: "halted" });
    expect(workerCountTexts(count)?.lead).toBe("Worker: angehalten");
  });

  it("hides in direct mode and before the first reply, and says a dash without a dispatcher", () => {
    expect(workerCount(reply({ places: fleet }), false, false)).toEqual({ kind: "hidden" });
    expect(workerCount(null, true, false)).toEqual({ kind: "hidden" });
    expect(workerCount({ state: "unsupported", status: null }, true, false)).toEqual({
      kind: "hidden",
    });
    const offline = workerCount({ state: "offline", status: null }, true, false);
    expect(offline).toEqual({ kind: "offline" });
    setLanguage("de");
    const texts = workerCountTexts(offline);
    expect(texts?.lead).toBe("Worker: –");
    expect(texts?.title).toContain("Der Dispatcher läuft nicht");
  });

  it("falls back to the total limit from an older dispatcher without machines", () => {
    const count = workerCount(reply({ workers: 1, max_workers: 2 }), true, false);
    expect(count).toMatchObject({ kind: "counting", running: 1, places: 2, free: 1, machines: [] });
  });

  it("has every text in every language", () => {
    const counts = [
      workerCount(reply({ places: fleet, host_waits: 1, max_workers: 2 }), true, false),
      workerCount(reply({ places: [machine("a", 0, 2)] }), true, false),
      workerCount(reply({ places: fleet, stopped: "no_autopilot" }), true, false),
      workerCount(reply({ places: fleet }), true, true),
      workerCount({ state: "offline", status: null }, true, false),
    ];
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const count of counts) {
        const texts = workerCountTexts(count);
        expect(texts?.lead.trim()).not.toBe("");
        expect(texts?.title).not.toMatch(/workerBar\.|\{\w+\}/);
      }
    }
  });
});
