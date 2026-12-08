import { afterEach, describe, expect, it, vi } from "vitest";
import type { IssueModel, RepoModel } from "../../core/types";
import {
  BusyError,
  ORCH_BUSY_RETRY_MS,
  ORCH_ERROR_RETRY_MS,
  boardBehind,
  boardRetryMs,
  boardWait,
  orchestratorErrorState,
  orchestratorFailure,
  orchestratorState,
  readinessCounts,
  shownReadiness,
  withTimeout,
} from "./orchestrator";
import { NO_FILTER, pickFacts, pickList } from "./releasePick";

function issue(number: number, readiness: IssueModel["readiness"], score: number): IssueModel {
  return {
    number,
    title: `I ${String(number)}`,
    html_url: `https://forge.example/o/r/issues/${String(number)}`,
    labels: [],
    readiness,
    dependencies: [],
    cycle: false,
    score,
  };
}

function repo(full_name: string, state: RepoModel["state"], issues: IssueModel[]): RepoModel {
  return { account_id: "a", full_name, state, issues };
}

describe("orchestrator view state", () => {
  it("maps command errors to their reason and anything else to unknown", () => {
    expect(orchestratorFailure({ kind: "orchestrator", reason: "cli_missing", message: "" })).toBe(
      "cli_missing",
    );
    expect(orchestratorFailure({ kind: "orchestrator", reason: "start_failed" })).toBe(
      "start_failed",
    );
    expect(orchestratorFailure({ kind: "orchestrator", reason: "busy" })).toBe("busy");
    expect(orchestratorFailure({ kind: "orchestrator", reason: "other" })).toBe("unknown");
    expect(orchestratorFailure({ kind: "store", reason: "unreachable" })).toBe("unknown");
    expect(orchestratorFailure("boom")).toBe("unknown");
    expect(orchestratorFailure(null)).toBe("unknown");
  });

  it("drops off repos, orders repos by state and issues by readiness then score", () => {
    const state = orchestratorState({
      polled_at: "2026-11-12T10:00:00Z",
      repos: [
        repo("o/off", "off", [issue(1, "ready", 9)]),
        repo("o/watched", "observed", []),
        repo("o/busy", "active", [
          issue(3, "blocked", 50),
          issue(4, "ready", 5),
          issue(5, "ready", 20),
          issue(6, "needs-human", 1),
        ]),
      ],
    });
    expect(state.kind).toBe("ready");
    if (state.kind !== "ready") return;
    expect(state.polledAt).toBe("2026-11-12T10:00:00Z");
    expect(state.repos.map((r) => r.full_name)).toEqual(["o/busy", "o/watched"]);
    expect(state.repos[0]?.issues.map((i) => i.number)).toEqual([5, 4, 6, 3]);
    expect(readinessCounts(state.repos[0]?.issues ?? [])).toEqual([
      { readiness: "ready", count: 2 },
      { readiness: "needs-human", count: 1 },
      { readiness: "blocked", count: 1 },
    ]);
  });

  it("groups an issue held for a busy resource with the blocked ones, not the ready ones", () => {
    const held: IssueModel = {
      ...issue(7, "ready", 99),
      resource_wait: { resource: "test machine", until: 1_800_000_000 },
    };
    expect(shownReadiness(held)).toBe("blocked");
    expect(shownReadiness(issue(8, "ready", 1))).toBe("ready");
    expect(readinessCounts([held, issue(8, "ready", 1)])).toEqual([
      { readiness: "ready", count: 1 },
      { readiness: "blocked", count: 1 },
    ]);
  });

  it("is empty when no repo takes part after a poll", () => {
    expect(
      orchestratorState({ polled_at: "2026-11-16T10:00:00Z", repos: [repo("o/off", "off", [])] }),
    ).toEqual({ kind: "empty", polledAt: "2026-11-16T10:00:00Z" });
  });
});

describe("the board follows the release view's poll (#1849)", () => {
  // whispaste: next release v1.5.5; #153 was put into the later release v1.6.0 after the board
  // last read the read model, while the release view kept reading it every half minute.
  const before = "2026-11-23T11:19:00Z";
  const after = "2026-11-23T11:21:00Z";
  const qwen = (extra: Partial<IssueModel>): IssueModel => ({
    ...issue(153, "ready", 533),
    labels: ["gitoodo", "priority:p3", "ready", "typ:feature"],
    ...extra,
  });
  const inNext = {
    ...issue(150, "ready", 600),
    milestone: "v1.5.5",
    release: "milestone" as const,
  };
  const board = (polled: string, issues: IssueModel[]) =>
    orchestratorState({ polled_at: polled, repos: [repo("o/whispaste", "active", issues)] });
  const offered = (state: ReturnType<typeof orchestratorState>) => {
    const issues = state.kind === "ready" ? (state.repos[0]?.issues ?? []) : [];
    const list = pickList(pickFacts(issues, "o/whispaste"), new Set(), NO_FILTER, "score", 50);
    return list.shown.map((f) => f.issue.number);
  };

  it("reads again once the release view saw a newer poll, so a later release's issue goes", () => {
    const stale = board(before, [inNext, qwen({})]);
    expect(offered(stale)).toEqual([153]);
    expect(boardBehind(stale, after)).toBe(true);

    const fresh = board(after, [
      inNext,
      qwen({ milestone: "v1.6.0", release_title: "v1.6.0", outside_focus: true }),
    ]);
    expect(boardBehind(fresh, after)).toBe(false);
    expect(offered(fresh)).toEqual([]);
  });

  it("leaves a board alone that is not shown or reads again on its own", () => {
    expect(boardBehind(board(after, []), after)).toBe(false);
    expect(boardBehind(board(before, [qwen({})]), null)).toBe(false);
    expect(boardBehind({ kind: "loading" }, after)).toBe(false);
    expect(boardBehind({ kind: "busy" }, after)).toBe(false);
    expect(boardBehind({ kind: "polling" }, after)).toBe(false);
    expect(boardBehind({ kind: "empty", polledAt: before }, after)).toBe(true);
  });

  it("reads a failed board again once another view read a model (#1649)", () => {
    expect(boardBehind({ kind: "error", reason: "start_failed" }, after)).toBe(true);
    expect(boardBehind({ kind: "error", reason: "start_failed" }, null)).toBe(false);
  });
});

describe("board retries on its own (#1649)", () => {
  it("asks a busy classifier soon and a failed one now and then, a shown board never", () => {
    expect(boardRetryMs({ kind: "busy" })).toBe(ORCH_BUSY_RETRY_MS);
    expect(boardRetryMs({ kind: "polling" })).toBe(ORCH_BUSY_RETRY_MS);
    expect(boardRetryMs({ kind: "error", reason: "start_failed" })).toBe(ORCH_ERROR_RETRY_MS);
    expect(boardRetryMs({ kind: "error", reason: "unknown" })).toBe(ORCH_ERROR_RETRY_MS);
    expect(boardRetryMs({ kind: "loading" })).toBeNull();
    expect(boardRetryMs({ kind: "empty", polledAt: null })).toBeNull();
  });
});

describe("first poll versus empty board (#714)", () => {
  it("says the first poll runs while polled_at is null, not that no repo takes part", () => {
    expect(orchestratorState({ polled_at: null, repos: [] })).toEqual({ kind: "polling" });
    expect(orchestratorState({ repos: [] })).toEqual({ kind: "polling" });
    expect(orchestratorState({ repos: [repo("o/off", "off", [])] })).toEqual({ kind: "polling" });
    expect(orchestratorState({ polled_at: "2026-11-16T10:00:00Z", repos: [] })).toEqual({
      kind: "empty",
      polledAt: "2026-11-16T10:00:00Z",
    });
  });

  it("picks the notice: first poll, keychain wait or truly no repo", () => {
    const polling = { kind: "polling" } as const;
    const empty = { kind: "empty", polledAt: "2026-11-16T10:00:00Z" } as const;
    expect(boardWait(polling, [])).toBe("first_poll");
    expect(boardWait(empty, [])).toBe("no_repos");
    // A blocked keychain completes the poll with no repo: that is not "no repo takes part".
    expect(boardWait(empty, ["a1"])).toBe("keychain");
    expect(boardWait(polling, ["a1"])).toBe("keychain");
  });
});

describe("busy classifier (#337)", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("turns a busy failure into the busy state and keeps real errors", () => {
    expect(orchestratorErrorState({ kind: "orchestrator", reason: "busy" })).toEqual({
      kind: "busy",
    });
    expect(orchestratorErrorState(new BusyError())).toEqual({ kind: "busy" });
    expect(orchestratorErrorState({ kind: "orchestrator", reason: "unreachable" })).toEqual({
      kind: "error",
      reason: "unreachable",
    });
  });

  it("ends a request that never answers as busy", async () => {
    vi.useFakeTimers();
    const never = new Promise<number>(() => undefined);
    const result = withTimeout(never, 1_000).catch((err: unknown) => err);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(orchestratorErrorState(await result)).toEqual({ kind: "busy" });
  });

  it("passes answers and errors through before the timeout", async () => {
    vi.useFakeTimers();
    await expect(withTimeout(Promise.resolve(7), 1_000)).resolves.toBe(7);
    const failure = Object.assign(new Error("bad"), { kind: "orchestrator", reason: "protocol" });
    await expect(withTimeout(Promise.reject(failure), 1_000)).rejects.toBe(failure);
    expect(vi.getTimerCount()).toBe(0);
  });
});
