import { describe, expect, it } from "vitest";
import type { IssueModel, RepoModel } from "../../core/types";
import {
  applySuccess,
  boostAction,
  needsConfirm,
  NO_OVERRIDES,
  pruneOverrides,
  repoAction,
  steerFailure,
  workerActions,
} from "./steering";

function issue(
  number: number,
  readiness: IssueModel["readiness"],
  extra: Partial<IssueModel> = {},
): IssueModel {
  return {
    number,
    title: `I ${String(number)}`,
    html_url: "",
    labels: [],
    readiness,
    dependencies: [],
    cycle: false,
    score: 0,
    ...extra,
  };
}

const lease = { worker: "w", host: "h", expires_at: "2026-11-12T10:00:00Z" };

describe("steering actions (#352)", () => {
  it("offers pause or continue, restart and cancel only for a worker this host runs (#884)", () => {
    expect(workerActions(true)).toEqual(["hold", "restart", "cancel"]);
    expect(workerActions(true, true)).toEqual(["unhold", "restart", "cancel"]);
    expect(workerActions(false)).toEqual([]);
    expect(workerActions(false, true)).toEqual([]);
  });

  it("asks before the actions that end the process", () => {
    expect(needsConfirm("cancel")).toBe(true);
    expect(needsConfirm("restart")).toBe(true);
    expect(needsConfirm("hold")).toBe(false);
    expect(needsConfirm("unhold")).toBe(false);
  });

  it("boosts waiting issues, unboosts boosted ones and leaves held work alone", () => {
    const cases: [IssueModel, boolean, ReturnType<typeof boostAction>][] = [
      [issue(1, "ready"), false, "boost"],
      [issue(2, "blocked"), false, "boost"],
      [issue(3, "ready"), true, "unboost"],
      [issue(4, "in-progress"), false, null],
      [issue(5, "in-review"), false, null],
      // A lease left behind on a flagged issue holds nothing; one in force does.
      [issue(6, "stalled", { lease }), false, "boost"],
      [issue(8, "needs-human", { lease: { ...lease, active: true } }), false, null],
      [issue(7, "in-progress", { lease }), true, "unboost"],
    ];
    for (const [i, boosted, want] of cases)
      expect(boostAction(i, boosted), `#${String(i.number)}`).toBe(want);
  });

  it("pauses active repos, resumes paused ones and offers nothing else", () => {
    expect(repoAction("active")).toBe("pause");
    expect(repoAction("paused")).toBe("resume");
    expect(repoAction("observed")).toBeNull();
    expect(repoAction("off")).toBeNull();
  });

  it("asks before stop and restart only", () => {
    const asks = (
      ["park", "stop", "restart", "boost", "unboost", "pause", "resume"] as const
    ).filter(needsConfirm);
    expect(asks).toEqual(["stop", "restart"]);
  });

  it("maps steering errors to their reason and keeps the dispatcher's words for a refusal", () => {
    expect(steerFailure({ kind: "steering", reason: "direct_mode", message: "x" })).toEqual({
      reason: "direct_mode",
      detail: null,
    });
    expect(steerFailure({ kind: "steering", reason: "dispatcher_offline" })).toEqual({
      reason: "dispatcher_offline",
      detail: null,
    });
    expect(
      steerFailure({ kind: "steering", reason: "refused", message: " no running worker " }),
    ).toEqual({ reason: "refused", detail: "no running worker" });
    expect(steerFailure({ kind: "steering", reason: "refused", message: "" })).toEqual({
      reason: "refused",
      detail: null,
    });
    // An instruction into a half-typed line (#883) has its own reason.
    expect(steerFailure({ kind: "steering", reason: "half_typed", message: "x" })).toEqual({
      reason: "half_typed",
      detail: null,
    });
    expect(steerFailure({ kind: "steering", reason: "invalid_instruction" }).reason).toBe(
      "invalid_instruction",
    );
    expect(steerFailure({ kind: "steering", reason: "invalid_state" }).reason).toBe(
      "invalid_state",
    );
    expect(steerFailure({ kind: "steering", reason: "new_reason" }).reason).toBe("unknown");
    expect(steerFailure({ kind: "forge_failure", message: "boom" })).toEqual({
      reason: "unknown",
      detail: null,
    });
    expect(steerFailure("boom").reason).toBe("unknown");
    expect(steerFailure(null).reason).toBe("unknown");
  });

  it("assumes the effect of a successful boost or pause, not of worker actions", () => {
    let o = applySuccess(NO_OVERRIDES, "a/o/r#1", "boost");
    o = applySuccess(o, "a/o/r#2", "unboost");
    o = applySuccess(o, "a/o/r", "pause");
    o = applySuccess(o, "a/o/s", "resume");
    expect(applySuccess(o, "a/o/r#1", "stop")).toBe(o);
    expect([...o.boosted]).toEqual([
      ["a/o/r#1", true],
      ["a/o/r#2", false],
    ]);
    expect([...o.repoState]).toEqual([
      ["a/o/r", "paused"],
      ["a/o/s", "active"],
    ]);
    expect(NO_OVERRIDES.boosted.size).toBe(0);
  });

  it("keeps assumed changes until the read model confirms them", () => {
    const repos: RepoModel[] = [
      {
        account_id: "a",
        full_name: "o/r",
        state: "paused",
        issues: [issue(1, "ready", { boosted: true }), issue(2, "ready")],
      },
      { account_id: "a", full_name: "o/s", state: "active", issues: [] },
    ];
    const pruned = pruneOverrides(
      {
        boosted: new Map([
          ["a/o/r#1", true],
          ["a/o/r#2", true],
          ["a/o/gone#3", false],
        ]),
        repoState: new Map([
          ["a/o/r", "paused"],
          ["a/o/s", "paused"],
        ]),
      },
      repos,
    );
    expect([...pruned.boosted]).toEqual([["a/o/r#2", true]]);
    expect([...pruned.repoState]).toEqual([["a/o/s", "paused"]]);
    expect(pruneOverrides(NO_OVERRIDES, repos)).toEqual(NO_OVERRIDES);
  });
});
