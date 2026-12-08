import { describe, expect, it } from "vitest";

import type { OwnSession } from "../../core/agentSession";
import type { CompletePreview, ReleaseRun, ReleaseSessionTask } from "../../core/releaseRun";
import type { ReleaseReport } from "../../core/types";
import { releaseHandlers } from "./release";
import { releaseRunHandlers } from "./releaseRun";

const call = (name: string, args: Record<string, unknown> = {}): unknown => {
  const handler = releaseRunHandlers[name] ?? releaseHandlers[name];
  if (handler === undefined) throw new Error(name);
  return handler(args);
};

describe("release runs and sessions in the browser demo", { timeout: 20_000 }, () => {
  const report = () => call("release_status") as ReleaseReport;
  const first = () => {
    const repo = report().repos[0];
    if (repo === undefined) throw new Error("no repo");
    return repo;
  };
  const args = () => ({ account: first().account_id, repo: first().full_name });
  const next = () => {
    const found = first().release.releases?.find((r) => r.next === true);
    if (found === undefined) throw new Error("no next release");
    return found;
  };

  it("starts with a run at an irreversible command and one at a taken tag", () => {
    const runs = call("release_runs", { account: null, repo: null }) as ReleaseRun[];
    expect(runs.map((r) => r.status)).toEqual(["failed", "failed"]);
    expect(runs[0]?.steps.at(-1)).toMatchObject({ state: "failed", irreversible: true });
    const stuck = runs[1]?.steps.find((s) => s.conflict != null);
    expect(stuck?.step.kind).toBe("create_tag");
    expect(stuck?.conflict).toMatchObject({
      taken: { tag: "v1.3.0", behind: 128, release: null },
      next: "v1.3.1",
    });
  });

  it("refuses a version whose tag is taken until a choice is made", () => {
    const repo = report().repos[1];
    if (repo === undefined) throw new Error("no second repo");
    const where = { account: repo.account_id, repo: repo.full_name };
    const release = repo.release.releases?.find((r) => r.title === "v1.4.0");
    if (release === undefined) throw new Error("no v1.4.0");
    const request = { milestone: release.id, version: "v1.4.0", move_open: { to: "next_label" } };
    const refused = call("release_complete_preview", { ...where, request }) as CompletePreview;
    expect(refused).toMatchObject({
      outcome: "refused",
      refusal: { reason: "tag_taken", taken: { tag: "v1.4.0", behind: 350 }, next: "v1.4.1" },
    });
    const existing = call("release_complete_preview", {
      ...where,
      request: { ...request, tag: "use_existing" },
    }) as CompletePreview;
    if (existing.outcome !== "plan") throw new Error("no plan");
    expect(existing.plan.tag_choice).toBe("use_existing");
    expect(existing.plan.steps.find((s) => s.step.kind === "create_tag")?.summary).toMatch(
      /existing tag/,
    );
    const moved = call("release_complete_preview", {
      ...where,
      request: { ...request, tag: "replace" },
    }) as CompletePreview;
    if (moved.outcome !== "plan") throw new Error("no plan");
    expect(moved.plan.replaces).not.toBeNull();
    const next = call("release_complete_preview", {
      ...where,
      request: { ...request, version: "v1.4.1" },
    }) as CompletePreview;
    expect(next.outcome).toBe("plan");
  });

  it("goes on at a taken tag under the next version, or discards the run", () => {
    const all = () => call("release_runs", { account: null, repo: null }) as ReleaseRun[];
    const stuck = all().find((r) => r.id === "run-demo-2");
    if (stuck === undefined) throw new Error("no stuck run");
    const at = stuck.steps.findIndex((s) => s.conflict != null);
    const taken = call("release_run_resolve", {
      id: stuck.id,
      step: at,
      choice: { choice: "next_version", version: "v1.3.0" },
      token: "demo-token",
    });
    expect(taken).toMatchObject({ outcome: "refused", refusal: { reason: "bad_version" } });
    const resolved = call("release_run_resolve", {
      id: stuck.id,
      step: at,
      choice: { choice: "next_version", version: "v1.3.1" },
      token: "demo-token",
    }) as { outcome: string; run: ReleaseRun };
    expect(resolved.outcome).toBe("started");
    expect(resolved.run.event).toMatchObject({ version: "v1.3.1", tag: "v1.3.1" });
    expect(resolved.run.event.milestone.title).toBe("v1.3.1");
    expect(resolved.run.steps[at]).toMatchObject({ state: "pending", conflict: null });
    // A running run is not discarded; the first (failed) one is, and leaves the list.
    expect(call("release_run_discard", { id: stuck.id, reopen: false })).toMatchObject({
      outcome: "refused",
    });
    expect(call("release_run_discard", { id: "run-demo-1", reopen: false })).toMatchObject({
      outcome: "changed",
      run: { id: "run-demo-1" },
    });
    expect(all().some((r) => r.id === "run-demo-1")).toBe(false);
  });

  it("asks where open issues go before it plans", () => {
    const request = { milestone: next().id, version: next().title };
    const refused = call("release_complete_preview", { ...args(), request }) as CompletePreview;
    expect(refused).toMatchObject({ outcome: "refused", refusal: { reason: "open_issues" } });
    const planned = call("release_complete_preview", {
      ...args(),
      request: { ...request, move_open: { to: "next_label" } },
    }) as CompletePreview;
    if (planned.outcome !== "plan") throw new Error("no plan");
    expect(planned.plan.steps.map((s) => s.step.kind)).toEqual([
      "close_milestone",
      "notes",
      "create_tag",
      "create_release",
    ]);
    expect(planned.plan.moving.length).toBeGreaterThan(0);
    expect(planned.token).not.toBeNull();
  });

  it("keeps the session task per repo and treats the default as none of its own", () => {
    const read = () => call("release_session_task", args()) as ReleaseSessionTask;
    expect(read().default).toBe(true);
    call("set_release_session_task", { ...args(), task: "Ship it." });
    expect(read()).toMatchObject({ task: "Ship it.", default: false });
    call("set_release_session_task", { ...args(), task: read().default_task });
    expect(read().default).toBe(true);
  });

  it("starts one terminal session per release and returns it again", () => {
    const start = () =>
      call("release_session_start", {
        ...args(),
        milestone: next().id,
        mode: "terminal",
        workspace: "local_copy",
        agent: null,
      }) as OwnSession;
    const session = start();
    expect(session).toMatchObject({
      agent: null,
      terminal: true,
      release: { milestone: next().id, title: next().title },
    });
    expect(start().id).toBe(session.id);
  });
});
