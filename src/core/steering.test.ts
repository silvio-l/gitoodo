import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  boostIssue,
  cancelWorker,
  holdWorker,
  instructWorker,
  parkWorker,
  pauseRepo,
  restartWorker,
  resumeRepo,
  stopWorker,
  unboostIssue,
  unholdWorker,
} from "./api";
import type { SteeringReason } from "./types";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

// Contract with src-tauri/src/steering.rs: command names and argument names.
describe("steering bindings (#352)", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockResolvedValue({ action: "x", target: "t" });
  });

  it("send the worker key to the worker commands", async () => {
    await parkWorker("a/o/r#1");
    await stopWorker("a/o/r#1");
    await restartWorker("a/o/r#1");
    await instructWorker("a/o/r#1", "run the tests");
    await holdWorker("a/o/r#1");
    await unholdWorker("a/o/r#1");
    await cancelWorker("a/o/r#1");
    expect(invoke.mock.calls).toEqual([
      ["park_worker", { issue: "a/o/r#1" }],
      ["stop_worker", { issue: "a/o/r#1" }],
      ["restart_worker", { issue: "a/o/r#1" }],
      ["instruct_worker", { issue: "a/o/r#1", text: "run the tests" }],
      ["hold_worker", { issue: "a/o/r#1" }],
      ["unhold_worker", { issue: "a/o/r#1" }],
      ["cancel_worker", { issue: "a/o/r#1" }],
    ]);
  });

  it("send the issue coordinates to boost and unboost", async () => {
    await boostIssue("a", "o/r", 7, "pull");
    await unboostIssue("a", "o/r", 7);
    expect(invoke.mock.calls).toEqual([
      ["boost_issue", { account: "a", repo: "o/r", number: 7, kind: "pull" }],
      ["unboost_issue", { account: "a", repo: "o/r", number: 7, kind: "issue" }],
    ]);
  });

  it("send account and repo to pause and resume", async () => {
    await pauseRepo("a", "o/r");
    await resumeRepo("a", "o/r");
    expect(invoke.mock.calls).toEqual([
      ["pause_repo", { account: "a", repo: "o/r" }],
      ["resume_repo", { account: "a", repo: "o/r" }],
    ]);
  });

  it("name the typed refusal reasons", () => {
    const reasons: SteeringReason[] = [
      "direct_mode",
      "dispatcher_offline",
      "refused",
      "invalid_state",
      "half_typed",
      "invalid_instruction",
    ];
    expect(reasons).toHaveLength(6);
  });
});
