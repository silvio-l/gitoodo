import { describe, expect, it } from "vitest";

import {
  activeRuns,
  addableKinds,
  currentStep,
  irreversibleAhead,
  newStep,
  STEP_KINDS,
  stepIrreversible,
  type ReleaseRun,
  type ReleaseStep,
  type StepRun,
  type StepState,
} from "./releaseRun";

const UPLOAD: ReleaseStep = {
  kind: "command",
  name: "Upload",
  command: "./upload.sh",
  timeout_secs: 600,
  irreversible: true,
};
const CHECK: ReleaseStep = {
  kind: "command",
  name: "Check",
  command: "make check",
  timeout_secs: 60,
  irreversible: false,
};

function stepRun(step: ReleaseStep, state: StepState): StepRun {
  return {
    step,
    irreversible: stepIrreversible(step),
    summary: step.kind,
    state,
    result: "",
    attempts: state === "pending" ? 0 : 1,
  };
}

function run(
  steps: readonly StepRun[],
  status: ReleaseRun["status"],
  updatedAt = "2026-11-19T10:00:00Z",
): ReleaseRun {
  return {
    id: "run-1",
    event: {
      account: "a",
      repo: "o/r",
      milestone: { id: 1, title: "v1.0.0" },
      version: "v1.0.0",
      tag: "v1.0.0",
      at: updatedAt,
    },
    steps,
    status,
    updated_at: updatedAt,
  };
}

describe("release steps", () => {
  it("creates every kind with the core's defaults", () => {
    expect(STEP_KINDS.map(newStep)).toEqual([
      { kind: "close_milestone" },
      { kind: "notes" },
      { kind: "create_tag" },
      { kind: "create_release", draft: true },
      { kind: "command", name: "", command: "", timeout_secs: 600, irreversible: true },
    ]);
  });

  it("counts tags and forge releases as irreversible, commands as they say", () => {
    expect(stepIrreversible({ kind: "close_milestone" })).toBe(false);
    expect(stepIrreversible({ kind: "notes", changelog: "CHANGELOG.md" })).toBe(false);
    expect(stepIrreversible({ kind: "create_tag" })).toBe(true);
    expect(stepIrreversible({ kind: "create_release", draft: true })).toBe(true);
    expect(stepIrreversible(UPLOAD)).toBe(true);
    expect(stepIrreversible(CHECK)).toBe(false);
  });

  it("offers each built-in step once and commands any number of times", () => {
    expect(addableKinds([])).toEqual(STEP_KINDS);
    expect(addableKinds([{ kind: "notes" }, { kind: "create_tag" }, UPLOAD])).toEqual([
      "close_milestone",
      "create_release",
      "command",
    ]);
    expect(addableKinds(STEP_KINDS.map(newStep))).toEqual(["command"]);
  });
});

describe("release runs", () => {
  const now = Date.parse("2026-11-19T10:05:00Z");

  it("keeps runs that are not done and done ones only for a while", () => {
    const failed = run([stepRun(UPLOAD, "failed")], "failed", "2026-11-18T10:00:00Z");
    const fresh = run([stepRun(UPLOAD, "done")], "done", "2026-11-19T10:00:00Z");
    const old = run([stepRun(UPLOAD, "done")], "done", "2026-11-19T09:00:00Z");
    expect(activeRuns([failed, fresh, old], now, 10 * 60_000)).toEqual([failed, fresh]);
  });

  it("points at the failed step first, then the one that runs, else the last", () => {
    const tag = stepRun({ kind: "create_tag" }, "done");
    expect(
      currentStep(run([tag, stepRun(UPLOAD, "failed"), stepRun(CHECK, "pending")], "failed")),
    ).toBe(1);
    expect(currentStep(run([tag, stepRun(UPLOAD, "running")], "running"))).toBe(1);
    expect(currentStep(run([tag, stepRun(CHECK, "pending")], "pending"))).toBe(1);
    expect(currentStep(run([tag, stepRun(CHECK, "skipped")], "done"))).toBe(1);
  });

  it("names the irreversible steps still ahead, not the done or reversible ones", () => {
    const steps = [
      stepRun({ kind: "create_tag" }, "done"),
      stepRun(UPLOAD, "failed"),
      stepRun(CHECK, "pending"),
      stepRun({ kind: "create_release", draft: false }, "pending"),
    ];
    const r = run(steps, "failed");
    // Retrying the upload runs it and the release.
    expect(irreversibleAhead(r, 1)).toEqual([UPLOAD, { kind: "create_release", draft: false }]);
    // Skipping it leaves only the release.
    expect(irreversibleAhead(r, 2)).toEqual([{ kind: "create_release", draft: false }]);
    expect(irreversibleAhead(r, 4)).toEqual([]);
  });
});
