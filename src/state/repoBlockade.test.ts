import { describe, expect, it } from "vitest";
import type { HostWait, HostWaitReasonKind } from "../core/types";
import { activeStatus } from "./repoWork";
import { repoBlockade } from "./repoBlockade";

const wait = (reason: HostWaitReasonKind, extra: Partial<HostWait> = {}): HostWait => ({
  since: 0,
  reason,
  ...extra,
});

const ready = (number: number, reason: HostWaitReasonKind, labels: string[] = ["host:ubu"]) => ({
  number,
  readiness: "ready" as const,
  labels,
  host_wait: wait(reason),
});

describe("repoBlockade (#2531)", () => {
  it("is a blockade when every ready issue waits for a system nobody connected", () => {
    const issues = Array.from({ length: 55 }, (_, i) => ready(i + 1, "no_platform"));
    const blockade = repoBlockade(issues);
    expect(blockade).toMatchObject({ reason: "no_platform", count: 55, total: 55 });
    expect(blockade?.fix.kind).toBe("labels");
    expect(blockade?.fix.kind === "labels" ? blockade.fix.numbers.length : 0).toBe(55);
    expect(blockade?.alsoHosts).toBe(true);
  });

  it("names the most frequent reason", () => {
    const blockade = repoBlockade([
      ready(1, "unknown_host"),
      ready(2, "no_platform"),
      ready(3, "no_platform"),
    ]);
    expect(blockade).toMatchObject({ reason: "no_platform", count: 2, total: 3 });
  });

  it("is none while one issue can start or runs", () => {
    expect(repoBlockade([ready(1, "no_platform"), { readiness: "ready" as const }])).toBeNull();
    expect(repoBlockade([ready(1, "no_platform"), ready(2, "at_capacity")])).toBeNull();
    expect(
      repoBlockade([ready(1, "no_platform"), { readiness: "in-progress" as const }]),
    ).toBeNull();
    expect(repoBlockade([])).toBeNull();
    expect(repoBlockade([{ readiness: "blocked" as const }])).toBeNull();
  });

  it("offers the fix that fits the reason", () => {
    const login = {
      number: 1,
      readiness: "ready" as const,
      labels: [],
      host_wait: wait("login_expired", {
        login: { host: "ubu", local: true, agent: "claude_code" },
      }),
    };
    expect(repoBlockade([login])?.fix).toEqual({
      kind: "login",
      local: true,
      agent: "claude_code",
      host: "ubu",
    });
    expect(repoBlockade([ready(7, "tool_missing", [])])?.fix).toEqual({ kind: "solve", number: 7 });
    expect(repoBlockade([ready(7, "offline", [])])?.fix).toEqual({ kind: "hosts" });
    // Labels it cannot remove: the machine settings are the way.
    expect(repoBlockade([ready(7, "no_platform", ["ready"])])?.fix).toEqual({ kind: "hosts" });
  });

  it("reaches the sidebar and the card through the active status", () => {
    const issues = [ready(1, "no_platform")];
    expect(activeStatus("active", issues, null)).toMatchObject({ kind: "blocked" });
    expect(activeStatus("paused", issues, null)).toBeNull();
    expect(activeStatus("active", [ready(1, "at_capacity")], null)).toBeNull();
  });
});
