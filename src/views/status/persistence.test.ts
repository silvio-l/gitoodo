import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import type { ActivityRecord, SetupStatus } from "../../core/api";
import type { DispatcherStatus } from "../../core/types";
import { classifierStreak, health, recordStreak, type HealthInput } from "./model";
import { lasts } from "./persistence";
import { problemText } from "./partTexts";

const MIN = 60_000;
const T0 = Date.parse("2026-11-20T08:44:56Z");

function rec(atMs: number, event: object, component = "dispatcher"): ActivityRecord {
  return {
    v: 1,
    at: new Date(atMs).toISOString(),
    component,
    version: "1.2.3",
    ...event,
  } as ActivityRecord;
}

const timedOut = (atMs: number) =>
  rec(atMs, {
    event: "start_refused",
    issue: "nas/silvio-und-maik/gitoodo#1060",
    reason: "the main host timed out delivering the branch (while pushing the branch)",
    cause: "delivery",
    host: "macbook-setup",
  });
const delivered = (atMs: number) =>
  rec(atMs, {
    event: "delivered",
    issue: "nas/silvio-und-maik/gitoodo#1060",
    host: "macbook-setup",
  });
const unreachable = (atMs: number, component = "dispatcher") =>
  rec(atMs, { event: "error", account: "nas", message: "timed out", cause: "network" }, component);
const poll = (atMs: number) =>
  rec(
    atMs,
    { event: "poll", repos: 1, classified: 0, unclassified: 0, labels_set: [] },
    "classifier",
  );

const SETUP = {
  cli: "/x/gitoodo",
  service: "installed",
  classifier: {
    version: "1.2.3",
    secret_backend: "keychain",
    errors: [],
    approvals_needed: [],
    polled: true,
  },
  active_repos: [],
  ready_label: "ready",
  dispatcher_supported: true,
  services_supported: true,
  dispatcher_service: "installed",
  dispatcher_running: true,
  installed_cli: "/x/gitoodo",
  app_version: "1.2.3",
  installed_cli_version: "1.2.3",
  version_state: "match",
  token_access: [{ account: "nas", access: "readable" }],
} as SetupStatus;

function input(over: Partial<HealthInput>): HealthInput {
  return {
    setup: SETUP,
    activity: { classifier: [], dispatcher: [] },
    workers: { state: "running", workers: [] },
    sync: { lastSuccessAt: 1_000, running: false, errors: [] },
    ...over,
  };
}

function part(over: Partial<HealthInput>, id: string) {
  const found = health(input(over)).components.find((c) => c.id === id);
  if (found === undefined) throw new Error(id);
  return found;
}

describe("self-healing first (#1491)", () => {
  it("a retried fault shows only at three failures or after ten minutes", () => {
    expect(lasts("network", { since: T0, failures: 1 }, T0 + 9 * MIN)).toBe(false);
    expect(lasts("network", { since: T0, failures: 2 }, T0 + 9 * MIN)).toBe(false);
    expect(lasts("network", { since: T0, failures: 3 }, T0 + 1 * MIN)).toBe(true);
    expect(lasts("network", { since: T0, failures: 1 }, T0 + 10 * MIN)).toBe(true);
    expect(lasts("delivery", { since: null, failures: 1 }, T0)).toBe(false);
  });

  it("a fault only the person can fix shows at once", () => {
    expect(lasts("token_rejected", { since: T0, failures: 1 }, T0)).toBe(true);
    expect(lasts("keychain_approval", { since: null, failures: 0 }, T0)).toBe(true);
    expect(lasts("disk_critical", { since: T0, failures: 1 }, T0)).toBe(true);
  });

  it("a missing agent shows after one retry", () => {
    expect(lasts("agent_missing", { since: T0, failures: 1 }, T0 + MIN)).toBe(false);
    expect(lasts("agent_missing", { since: T0, failures: 2 }, T0 + MIN)).toBe(true);
    expect(lasts("agent_login", { since: T0, failures: 1 }, T0 + 2 * MIN)).toBe(true);
  });

  it("a delivery that timed out once and then worked never shows", () => {
    const records = [timedOut(T0)];
    const pending = part(
      { activity: { classifier: [], dispatcher: records }, now: T0 + MIN },
      "dispatcher",
    );
    expect(pending.state).toBe("running");
    expect(pending.lastError).toBeNull();
    const healed = part(
      {
        activity: { classifier: [], dispatcher: [...records, delivered(T0 + 2 * MIN)] },
        now: T0 + 20 * MIN,
      },
      "dispatcher",
    );
    expect(healed.state).toBe("running");
    expect(healed.lastError).toBeNull();
  });

  it("a delivery that keeps failing names the machine and points there, not at a restart", () => {
    const records = [timedOut(T0), timedOut(T0 + 3 * MIN), timedOut(T0 + 6 * MIN)];
    const failing = part(
      { activity: { classifier: [], dispatcher: records }, now: T0 + 7 * MIN },
      "dispatcher",
    );
    expect(failing.lastError).toMatchObject({
      problem: "delivery",
      params: { host: "macbook-setup" },
      action: { kind: "open_hosts" },
    });
    expect(problemText("delivery", undefined, failing.lastError?.params)).toContain(
      "macbook-setup",
    );
  });

  it("flapping never adds up: a success in between starts the count anew", () => {
    const records = [
      unreachable(T0),
      unreachable(T0 + MIN),
      rec(T0 + 2 * MIN, { event: "worker_started", issue: "nas/o/r#1", worker: "claude" }),
      unreachable(T0 + 3 * MIN),
      unreachable(T0 + 4 * MIN),
    ];
    expect(recordStreak(records)).toEqual({ since: T0 + 3 * MIN, failures: 2 });
    const flapping = part(
      { activity: { classifier: [], dispatcher: records }, now: T0 + 5 * MIN },
      "dispatcher",
    );
    expect(flapping.lastError).toBeNull();
    const lasting = part(
      { activity: { classifier: [], dispatcher: records }, now: T0 + 14 * MIN },
      "dispatcher",
    );
    expect(lasting.lastError).toMatchObject({
      problem: "network",
      action: { kind: "open_settings" },
    });
  });

  it("a classifier poll that failed once heals with the next one; three in a row show", () => {
    const once = [poll(T0), unreachable(T0 + MIN, "classifier"), poll(T0 + MIN)];
    expect(classifierStreak(once)).toEqual({ since: T0 + MIN, failures: 1 });
    const healed = [...once, poll(T0 + 2 * MIN)];
    expect(classifierStreak(healed)).toEqual({ since: null, failures: 0 });
    const three = [
      unreachable(T0, "classifier"),
      poll(T0),
      unreachable(T0 + MIN, "classifier"),
      poll(T0 + MIN),
      unreachable(T0 + 2 * MIN, "classifier"),
      poll(T0 + 2 * MIN),
    ];
    expect(classifierStreak(three)).toEqual({ since: T0, failures: 3 });
  });

  it("a paused machine shows only once the pause lasts", () => {
    const fault = {
      host: "studio",
      local: true,
      kind: "start_failed" as const,
      reason: "spawn failed",
      since: T0 / 1000,
      failures: 1,
      retry_at: T0 / 1000 + 60,
    };
    const status = (failures: number) =>
      ({ machine_faults: [{ ...fault, failures }] }) as unknown as DispatcherStatus;
    const fresh = part({ dispatcher: status(1), now: T0 + MIN }, "workers");
    expect(fresh.lastError).toBeNull();
    const lasting = part({ dispatcher: status(3), now: T0 + 5 * MIN }, "workers");
    expect(lasting.lastError?.problem).toBe("start_failed");
  });

  it("a single transient app sync failure stays quiet; three in a row or user problems show", () => {
    const once = part(
      {
        sync: {
          lastSuccessAt: T0,
          running: false,
          errors: [
            { account: "nas", cause: { code: "unreachable" }, streak: { since: T0, failures: 1 } },
          ],
        },
        now: T0 + MIN,
      },
      "app_sync",
    );
    expect(once.state).toBe("running");
    expect(once.lastError).toBeNull();

    const thrice = part(
      {
        sync: {
          lastSuccessAt: T0,
          running: false,
          errors: [
            { account: "nas", cause: { code: "unreachable" }, streak: { since: T0, failures: 3 } },
          ],
        },
        now: T0 + 2 * MIN,
      },
      "app_sync",
    );
    expect(thrice.state).toBe("error");
    expect(thrice.lastError?.problem).toBe("network");

    const auth = part(
      {
        sync: {
          lastSuccessAt: T0,
          running: false,
          errors: [
            {
              account: "nas",
              cause: { code: "token_rejected" },
              streak: { since: T0, failures: 1 },
            },
          ],
        },
        now: T0,
      },
      "app_sync",
    );
    expect(auth.state).toBe("needs_you");
    expect(auth.lastError?.problem).toBe("token_rejected");
  });

  it("installed services still booting inside startup grace do not report stopped", () => {
    const bootingSetup: SetupStatus = {
      ...SETUP,
      classifier: null,
      dispatcher_running: false,
    };
    const booting = health(
      input({
        setup: bootingSetup,
        workers: { state: "offline", workers: [] },
        retryingServices: new Set(["classifier", "dispatcher"]),
      }),
    );
    expect(booting.failing).toEqual([]);
    expect(booting.components.find((c) => c.id === "classifier")?.state).toBe("stopped");
    expect(booting.components.find((c) => c.id === "dispatcher")?.state).toBe("stopped");

    // Even if dispatcher is already running while classifier is still booting, no classifier_down.
    const halfUp = health(
      input({
        setup: { ...SETUP, classifier: null, dispatcher_running: true },
        workers: { state: "running", workers: [] },
        retryingServices: new Set(["classifier"]),
      }),
    );
    expect(halfUp.failing).toEqual([]);
    expect(halfUp.components.find((c) => c.id === "classifier")?.lastError).toBeNull();

    // Once the startup grace ends and services still do not answer, they report service_stopped.
    const expired = health(
      input({
        setup: bootingSetup,
        workers: { state: "offline", workers: [] },
        retryingServices: new Set(),
      }),
    );
    expect(expired.failing).toEqual(["classifier", "dispatcher"]);
  });
});

/** A `const NAME: type = value;` of the dispatcher's fault rules, evaluated (`10 * 60`). */
function rustConst(source: string, name: string): number {
  const match = new RegExp(`const ${name}: \\w+ = ([\\d\\s*]+);`).exec(source);
  if (match?.[1] === undefined) throw new Error(name);
  return match[1].split("*").reduce((product, part) => product * Number(part.trim()), 1);
}

describe("the app and the dispatcher share one rule (#1491)", () => {
  const fault = readFileSync(
    fileURLToPath(
      new URL("../../../crates/core/src/orchestration/dispatch/fault.rs", import.meta.url),
    ),
    "utf8",
  );
  const cases = [
    ["start_failed", "NOTICE_AFTER_FAILURES", "NOTICE_AFTER_SECS"],
    ["agent_missing", "NOTICE_AFTER_FAILURES_USER", "NOTICE_AFTER_SECS_USER"],
  ] as const;
  for (const [problem, failuresName, secsName] of cases) {
    it(`${problem} shows where the dispatcher alerts`, () => {
      const failures = rustConst(fault, failuresName);
      const ageMs = rustConst(fault, secsName) * 1000;
      expect(lasts(problem, { since: T0, failures: failures - 1 }, T0)).toBe(false);
      expect(lasts(problem, { since: T0, failures }, T0)).toBe(true);
      expect(lasts(problem, { since: T0, failures: 1 }, T0 + ageMs - 1)).toBe(false);
      expect(lasts(problem, { since: T0, failures: 1 }, T0 + ageMs)).toBe(true);
    });
  }
});
