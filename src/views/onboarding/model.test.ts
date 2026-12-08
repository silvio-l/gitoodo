import { describe, expect, it } from "vitest";
import {
  FINISHED,
  labelWithAccount,
  RESTART,
  STEPS,
  shownMode,
  finishedBefore,
  flowMode,
  modeAvailable,
  recommendedMode,
  advance,
  handoff,
  initialShare,
  USAGE_DEFAULT,
  shows,
  phases,
  previous,
  resumeIndex,
  setReposEnabled,
  shouldShow,
  progress,
  stepsFor,
  resumedChoices,
  withChoices,
} from "./model";

describe("shouldShow", () => {
  it("shows on first launch without progress or accounts", () => {
    expect(shouldShow(null, 0)).toBe(true);
    expect(shouldShow(undefined, 0)).toBe(true);
  });

  it("shows whenever no account exists, also after a finished run", () => {
    expect(shouldShow({ done: true, step: 4 }, 0)).toBe(true);
  });

  it("shows an unfinished run even with an account", () => {
    expect(shouldShow({ done: false, step: 2 }, 1)).toBe(true);
  });

  it("stays hidden once finished with an account, and for files from before onboarding", () => {
    expect(shouldShow({ done: true, step: 4 }, 1)).toBe(false);
    expect(shouldShow(null, 2)).toBe(false);
  });
});

describe("resume", () => {
  it("starts at the first step without progress", () => {
    expect(stepsFor(null)).toEqual(STEPS);
    expect(resumeIndex(null)).toBe(0);
  });

  it("resumes at the stored step", () => {
    expect(resumeIndex({ done: false, step: 8 })).toBe(8);
    expect(stepsFor({ done: false, step: 10 })[10]).toBe("notifications");
    expect(stepsFor(null)[1]).toBe("mode");
  });

  it("asks for the usage statistics as the very last step, after everything is set up", () => {
    expect(STEPS.at(-1)).toBe("usage");
    expect(STEPS.indexOf("usage")).toBeGreaterThan(STEPS.indexOf("autostart"));
    expect(stepsFor(null).at(-1)).toBe("usage");
    expect(phases(STEPS, STEPS.length - 1).at(-1)).toEqual({ phase: "done", state: "current" });
  });

  it("starts over on a stored step out of range", () => {
    expect(resumeIndex({ done: false, step: STEPS.length })).toBe(0);
    expect(resumeIndex({ done: false, step: -1 })).toBe(0);
  });

  it("asks only for the account after a finished run", () => {
    expect(stepsFor({ done: true, step: 4 })).toEqual(["account"]);
    expect(resumeIndex({ done: true, step: 4 })).toBe(0);
  });
});

describe("advance", () => {
  it("moves on and stores the step, the same for next and skip", () => {
    expect(advance(null, 0)).toEqual({ index: 1, state: { done: false, step: 1 } });
    expect(advance({ done: false, step: 2 }, 2)).toEqual({
      index: 3,
      state: { done: false, step: 3 },
    });
  });

  it("finishes after the last step and the state stays finished", () => {
    const last = STEPS.length - 1;
    const end = advance({ done: false, step: last }, last);
    expect(end.index).toBeNull();
    expect(end.state.done).toBe(true);
    expect(shouldShow(end.state, 1)).toBe(false);
  });

  it("finishes the account-only run after its one step", () => {
    const last = STEPS.length - 1;
    expect(advance({ done: true, step: last }, 0)).toEqual({
      index: null,
      state: { done: true, step: last },
    });
  });
});

describe("restart", () => {
  it("runs the full flow again from the first step, also with accounts", () => {
    expect(shouldShow(RESTART, 1)).toBe(true);
    expect(stepsFor(RESTART)).toEqual(STEPS);
    expect(resumeIndex(RESTART)).toBe(0);
  });

  it("closed early, it stays finished and does not come back with accounts", () => {
    expect(shouldShow(FINISHED, 1)).toBe(false);
    expect(advance(FINISHED, 0).index).toBeNull();
  });
});

describe("previous", () => {
  it("goes back one step and not before the first", () => {
    expect(previous(2)).toBe(1);
    expect(previous(0)).toBe(0);
  });
});

describe("handoff", () => {
  it("opens the setup assistant only after orchestrator mode was picked in this run", () => {
    expect(handoff(STEPS, "orchestrator")).toBe("setup");
    expect(handoff(STEPS, "direct")).toBeNull();
    expect(handoff(STEPS, undefined)).toBeNull();
    expect(handoff(stepsFor({ done: true, step: 5 }), "orchestrator")).toBeNull();
  });

  it("stays in the app once the orchestrator step set everything up", () => {
    expect(handoff(STEPS, "orchestrator", true)).toBeNull();
  });
});

describe("shows", () => {
  it("passes over the orchestrator step outside orchestrator mode", () => {
    expect(shows("orchestrator", "orchestrator")).toBe(true);
    expect(shows("orchestrator", "direct")).toBe(false);
    expect(shows("orchestrator", undefined)).toBe(false);
    expect(shows("repos", "direct")).toBe(true);
    // #755: the working copies are asked for in orchestrator mode only, before the setup.
    expect(shows("copies", "orchestrator")).toBe(true);
    expect(shows("copies", "direct")).toBe(false);
    expect(STEPS.indexOf("copies")).toBe(STEPS.indexOf("repos") + 1);
  });
  it("passes over the worker account step outside orchestrator mode (#764)", () => {
    expect(shows("worker", "orchestrator")).toBe(true);
    expect(shows("worker", "direct")).toBe(false);
    // repos, copies, worker account, then the setup that installs the services.
    expect(STEPS.indexOf("worker")).toBe(STEPS.indexOf("copies") + 1);
    expect(STEPS.indexOf("work")).toBe(STEPS.indexOf("worker") + 1);
    expect(STEPS.indexOf("orchestrator")).toBe(STEPS.indexOf("work") + 1);
  });
  it("asks which repos to work in before the setup, and shows the first job after it (#337)", () => {
    expect(shows("work", "orchestrator")).toBe(true);
    expect(shows("work", "direct")).toBe(false);
    expect(shows("first", "orchestrator")).toBe(true);
    expect(shows("first", "direct")).toBe(false);
    expect(STEPS.indexOf("first")).toBe(STEPS.indexOf("workers") + 1);
  });
});

describe("finishedBefore", () => {
  it("is false on a fresh install and true after a finished or restarted run", () => {
    expect(finishedBefore({ onboarding: null, tour: null })).toBe(false);
    expect(finishedBefore({ onboarding: { done: false }, tour: null })).toBe(false);
    expect(finishedBefore({ onboarding: { done: true }, tour: null })).toBe(true);
    expect(finishedBefore({ onboarding: { done: false }, tour: "seen" })).toBe(true);
  });
  it("shows the workers step only in orchestrator mode (#750)", () => {
    expect(STEPS.indexOf("workers")).toBe(STEPS.indexOf("orchestrator") + 1);
    expect(shows("workers", "orchestrator")).toBe(true);
    expect(shows("workers", "direct")).toBe(false);
  });
});

describe("shownMode", () => {
  it("preselects the recommended orchestrator on a first run, even with the default direct stored", () => {
    expect(shownMode(undefined, false)).toBe("orchestrator");
    expect(shownMode("direct", false)).toBe("orchestrator");
    expect(shownMode("orchestrator", false)).toBe("orchestrator");
  });

  it("keeps the stored mode when an onboarding was finished before", () => {
    expect(shownMode("direct", true)).toBe("direct");
    expect(shownMode("orchestrator", true)).toBe("orchestrator");
    expect(shownMode(undefined, true)).toBe("orchestrator");
  });

  it("offers only the direct mode in the store build (#714)", () => {
    expect(shownMode(undefined, false, "store")).toBe("direct");
    expect(shownMode("orchestrator", true, "store")).toBe("direct");
    expect(recommendedMode("store")).toBe("direct");
    expect(recommendedMode("direct")).toBe("orchestrator");
    expect(modeAvailable("orchestrator", "store")).toBe(false);
    expect(modeAvailable("direct", "store")).toBe(true);
    expect(modeAvailable("orchestrator", "direct")).toBe(true);
  });
});

describe("flowMode: skipping the mode step (#714)", () => {
  it("follows what is stored, not the preselection, so a skip never sets up the orchestrator for a direct-mode app", () => {
    // Fresh install, mode skipped: nothing stored, the app runs in direct mode.
    const skipped = flowMode(undefined, undefined);
    expect(skipped).toBe("direct");
    const steps = stepsFor(null);
    expect(shows("orchestrator", skipped)).toBe(false);
    expect(handoff(steps, skipped)).toBeNull();
    // Stored or chosen modes win; the store build always runs directly.
    expect(flowMode(undefined, "orchestrator")).toBe("orchestrator");
    expect(flowMode("orchestrator", "direct")).toBe("orchestrator");
    expect(flowMode("direct", "orchestrator")).toBe("direct");
    expect(flowMode("orchestrator", "orchestrator", "store")).toBe("direct");
  });
});

describe("phases (#617)", () => {
  it("groups steps into named phases with done, current and open", () => {
    const at = (i: number) => phases(STEPS, i).map((p) => `${p.phase}:${p.state}`);
    expect(at(0)).toEqual([
      "start:current",
      "mode:open",
      "account:open",
      "repos:open",
      "orchestrator:open",
      "system:open",
      "done:open",
    ]);
    const of = (step: (typeof STEPS)[number]) => at(STEPS.indexOf(step));
    expect(of("notifications")).toEqual([
      "start:done",
      "mode:done",
      "account:done",
      "repos:done",
      "orchestrator:done",
      "system:current",
      "done:open",
    ]);
    expect(of("autostart")).toEqual(of("notifications"));
    // The copies step stays in the repos phase; the worker account (#764), work repos,
    // orchestrator, workers (#750) and first job steps have their own phase (#1118).
    expect(of("copies")).toEqual(of("repos"));
    for (const step of ["worker", "work", "orchestrator", "workers", "first"] as const)
      expect(of(step).filter((p) => p.endsWith(":current"))).toEqual(["orchestrator:current"]);
    expect(of("usage").at(-1)).toBe("done:current");
  });
  it("a run with only the account step has one phase", () => {
    expect(phases(["account"], 0)).toEqual([{ phase: "account", state: "current" }]);
  });
});

describe("setReposEnabled (#617)", () => {
  const other = { account_id: "b", full_name: "x/1" };
  it("switches all listed repos of one account off and on, leaving the rest", () => {
    const off = setReposEnabled([other], "a", ["x/1", "x/2"], false);
    expect(off).toEqual([
      other,
      { account_id: "a", full_name: "x/1" },
      { account_id: "a", full_name: "x/2" },
    ]);
    expect(setReposEnabled(off, "a", ["x/1"], true)).toEqual([
      other,
      { account_id: "a", full_name: "x/2" },
    ]);
  });
  it("does not duplicate repos that were already off", () => {
    const once = setReposEnabled([], "a", ["x/1"], false);
    expect(setReposEnabled(once, "a", ["x/1", "x/2"], false)).toHaveLength(2);
  });
});

describe("progress", () => {
  const at = (step: string) => STEPS.indexOf(step as (typeof STEPS)[number]);
  it("counts every step in orchestrator mode", () => {
    expect(progress(STEPS, at("notifications"), "orchestrator")).toEqual({
      step: at("notifications") + 1,
      total: STEPS.length,
    });
  });
  it("leaves the orchestrator steps out in direct mode, with no gap in the numbers", () => {
    expect(progress(STEPS, at("repos"), "direct")).toEqual({
      step: at("repos") + 1,
      total: STEPS.length - 6,
    });
    expect(progress(STEPS, at("notifications"), "direct")).toEqual({
      step: at("repos") + 2,
      total: STEPS.length - 6,
    });
  });
});

describe("usage statistics switch", () => {
  it("is on by default on a first run", () => {
    expect(USAGE_DEFAULT).toBe(true);
    expect(initialShare(null)).toBe(true);
  });

  it("shows the stored choice in a replay", () => {
    expect(initialShare(false)).toBe(false);
    expect(initialShare(true)).toBe(true);
  });
});

describe("run choices across a restart (#1116)", () => {
  it("stores the run's choices with its progress and resumes with them", () => {
    const stored = withChoices(
      { done: false, step: 12 },
      {
        mode: "orchestrator",
        set_up: false,
        share: false,
      },
    );
    expect(stored).toEqual({ done: false, step: 12, mode: "orchestrator", share: false });
    const resumed = resumedChoices(stored);
    expect(resumed).toEqual({ mode: "orchestrator", set_up: false, share: false });
    // The resumed last step still hands over to the setup assistant and keeps the switch off.
    expect(handoff(stepsFor(stored), resumed.mode, resumed.set_up)).toBe("setup");
    expect(initialShare(true, resumed.share)).toBe(false);
  });

  it("keeps a finished orchestrator setup, so no setup assistant follows", () => {
    const stored = withChoices({ done: false, step: 12 }, { mode: "orchestrator", set_up: true });
    const resumed = resumedChoices(stored);
    expect(handoff(stepsFor(stored), resumed.mode, resumed.set_up)).toBeNull();
  });

  it("drops the choices once the run is finished or started over", () => {
    expect(withChoices({ done: true, step: 12 }, { mode: "orchestrator", share: true })).toEqual({
      done: true,
      step: 12,
    });
    expect(resumedChoices({ done: true, step: 12, mode: "orchestrator" })).toEqual({});
    expect(resumedChoices(RESTART)).toEqual({ mode: undefined, set_up: false, share: undefined });
    expect(resumedChoices(null)).toEqual({});
  });

  it("prefers the run's switch position over the stored consent", () => {
    expect(initialShare(false, true)).toBe(true);
    expect(initialShare(false, undefined)).toBe(false);
    expect(initialShare(null, null)).toBe(USAGE_DEFAULT);
  });
});

describe("labelWithAccount (#1374)", () => {
  it("starts with the visible text and names the account after it", () => {
    const name = labelWithAccount("Token ersetzen …", "Kiezwerk");
    expect(name.startsWith("Token ersetzen …")).toBe(true);
    expect(name).toContain("Kiezwerk");
  });
});
