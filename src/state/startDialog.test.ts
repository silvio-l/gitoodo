import { describe, expect, it } from "vitest";
import type { ActivityRecord, ServiceActivity, ServiceProcess } from "../core/api";
import type { DispatcherStatus, DispatcherStatusReply } from "../core/types";
import {
  DIALOG_DELAY_MS,
  MACHINE_GRACE_MS,
  RETRY_GRACE_MS,
  REVIEW_SLOW_MS,
  SERVICE_HANG_MS,
  closedDialog,
  dismissDialog,
  elapsedOf,
  failingSince,
  holds,
  runningSince,
  skipWith,
  startSteps,
  reopenDialog,
  stepDialog,
  stuck,
  type StartInput,
  type StartStep,
  type StartStepId,
} from "./startDialog";

const T0 = Date.parse("2026-11-20T06:38:36Z");
const iso = (ms: number) => new Date(ms).toISOString();

function record(
  component: "classifier" | "dispatcher",
  event: "started" | "poll",
  ms: number,
): ActivityRecord {
  const base = { v: 1, at: iso(ms), component, version: "1" };
  return event === "started"
    ? { ...base, event }
    : { ...base, event, repos: 33, classified: 0, unclassified: 0, labels_set: [] };
}

const running: readonly ServiceProcess[] = [
  { service: "classifier", state: "running", pid: 1 },
  { service: "dispatcher", state: "running", pid: 2 },
];

function input(over: Partial<StartInput> = {}): StartInput {
  return {
    now: T0 + 1_000,
    openedAt: T0,
    accounts: { total: 1, answered: 1, complete: true, failing: [] },
    repos: { total: 33, done: 33, step: { kind: "repos" }, complete: true },
    launch: { started_at: T0, done_at: T0 + 500, restarted_at: null },
    services: running,
    activity: { classifier: [], dispatcher: [] },
    dispatcher: null,
    paused: false,
    ...over,
  };
}

const reply = (status: Partial<DispatcherStatus>): DispatcherStatusReply => ({
  state: "running",
  status: status as DispatcherStatus,
});

const byId = (steps: readonly StartStep[]) =>
  Object.fromEntries(steps.map((s) => [s.id, s])) as Partial<Record<StartStepId, StartStep>>;

describe("start dialog steps (#1421)", () => {
  it("has only accounts and repositories without background services", () => {
    const steps = startSteps(input({ services: [] }));
    expect(steps.map((s) => s.id)).toEqual(["accounts", "repos"]);
    expect(steps.every((s) => s.state === "done")).toBe(true);
    // Switched off or not set up: not awaited either.
    expect(
      startSteps(
        input({
          services: [
            { service: "classifier", state: "off", pid: null },
            { service: "dispatcher", state: "not_installed", pid: null },
          ],
        }),
      ).map((s) => s.id),
    ).toEqual(["accounts", "repos"]);
  });

  it("waits for the service list before it knows the service steps", () => {
    const steps = byId(startSteps(input({ services: null })));
    expect(steps.services?.state).toBe("waiting");
    expect(steps.review).toBeUndefined();
  });

  it("counts accounts and repositories while they load", () => {
    const steps = byId(
      startSteps(
        input({
          services: [],
          accounts: { total: 3, answered: 1, complete: false, failing: [] },
          repos: { total: 33, done: 12, step: { kind: "repos" }, complete: false },
        }),
      ),
    );
    expect(steps.accounts).toMatchObject({
      state: "running",
      detail: { kind: "count", done: 1, total: 3 },
    });
    expect(steps.repos).toMatchObject({
      state: "running",
      detail: { kind: "count", done: 12, total: 33 },
    });
    // No account signed in yet: nothing loads, the step waits.
    const none = byId(
      startSteps(
        input({
          services: [],
          accounts: { total: 1, answered: 0, complete: false, failing: [] },
          repos: { total: null, done: 0, step: { kind: "accounts" }, complete: false },
        }),
      ),
    );
    expect(none.repos).toMatchObject({ state: "waiting", detail: null });
    // The total not known yet: the step names what loads.
    const open = byId(
      startSteps(
        input({
          services: [],
          accounts: { total: 2, answered: 1, complete: false, failing: [] },
          repos: { total: null, done: 0, step: { kind: "list", account: "B" }, complete: false },
        }),
      ),
    );
    expect(open.repos?.detail).toEqual({ kind: "load", step: { kind: "list", account: "B" } });
  });

  it("retries a failing account silently first, then says it failed", () => {
    const failing = [{ name: "Forgejo", since: T0 }];
    const early = byId(
      startSteps(
        input({ services: [], accounts: { total: 1, answered: 1, complete: true, failing } }),
      ),
    );
    expect(early.accounts).toMatchObject({
      state: "running",
      detail: { kind: "retry", name: "Forgejo" },
    });
    const late = byId(
      startSteps(
        input({
          services: [],
          now: T0 + RETRY_GRACE_MS,
          accounts: { total: 1, answered: 1, complete: true, failing },
        }),
      ),
    );
    expect(late.accounts).toMatchObject({ state: "error", detail: { kind: "failed" } });
    expect(late.accounts !== undefined && stuck(late.accounts)).toBe(true);
  });

  it("ignores the old run's activity after the app restarted the services", () => {
    const launch = { started_at: T0, done_at: T0 + 15_000, restarted_at: T0 };
    const old: ServiceActivity = {
      classifier: [
        record("classifier", "started", T0 - 3_600_000),
        record("classifier", "poll", T0 - 60_000),
      ],
      dispatcher: [record("dispatcher", "started", T0 - 3_600_000)],
    };
    const before = byId(startSteps(input({ launch, activity: old, now: T0 + 16_000 })));
    expect(before.services?.state).toBe("running");
    expect(before.review?.state).toBe("waiting");

    const fresh: ServiceActivity = {
      classifier: [...old.classifier, record("classifier", "started", T0 + 15_500)],
      dispatcher: [...old.dispatcher, record("dispatcher", "started", T0 + 15_600)],
    };
    const started = byId(startSteps(input({ launch, activity: fresh, now: T0 + 30_000 })));
    expect(started.services?.state).toBe("done");
    expect(started.review).toMatchObject({
      state: "running",
      detail: null,
      elapsedMs: 14_500,
      slow: false,
    });
    // The classifier's pass counts its repositories, and its end closes the step (#1422).
    const pass = {
      complete: false,
      done: 12,
      total: 31,
      finishing: false,
      read: new Set<string>(),
      polledAt: null,
    };
    const counted = byId(startSteps(input({ launch, activity: fresh, now: T0 + 30_000, pass })));
    expect(counted.review?.detail).toEqual({ kind: "count", done: 12, total: 31 });
    const end = T0 + 40_000;
    const through = byId(
      startSteps(
        input({
          launch,
          activity: fresh,
          now: T0 + 41_000,
          pass: { ...pass, complete: true, done: 31, polledAt: end },
        }),
      ),
    );
    expect(through.review?.state).toBe("done");
    const slow = byId(
      startSteps(input({ launch, activity: fresh, now: T0 + 15_500 + REVIEW_SLOW_MS })),
    );
    expect(slow.review?.slow).toBe(true);

    const polled: ServiceActivity = {
      ...fresh,
      classifier: [...fresh.classifier, record("classifier", "poll", T0 + 73_000)],
    };
    const done = byId(startSteps(input({ launch, activity: polled, now: T0 + 74_000 })));
    expect(done.review?.state).toBe("done");
    expect(done.plan?.state).toBe("running");
    const planned = byId(
      startSteps(
        input({
          launch,
          activity: polled,
          now: T0 + 78_000,
          dispatcher: reply({ last_round: (T0 + 77_000) / 1000 }),
        }),
      ),
    );
    expect(planned.plan?.state).toBe("done");
    // A round before the first look through the issues does not count.
    const early = byId(
      startSteps(
        input({
          launch,
          activity: polled,
          now: T0 + 78_000,
          dispatcher: reply({ last_round: (T0 + 60_000) / 1000 }),
        }),
      ),
    );
    expect(early.plan?.state).toBe("running");
  });

  it("says a service failed only after it did not come up for a while", () => {
    const services: readonly ServiceProcess[] = [
      { service: "classifier", state: "stopped", pid: null },
      { service: "dispatcher", state: "running", pid: 2 },
    ];
    const launch = { started_at: T0, done_at: T0 + 500, restarted_at: null };
    expect(byId(startSteps(input({ services, launch }))).services?.state).toBe("running");
    const late = byId(startSteps(input({ services, launch, now: T0 + 500 + SERVICE_HANG_MS })));
    expect(late.services).toMatchObject({ state: "error", detail: { kind: "service" } });
    // Still running its service step: nothing is late yet.
    const busy = byId(
      startSteps(input({ launch: { started_at: T0, done_at: null, restarted_at: null } })),
    );
    expect(busy.services?.state).toBe("running");
    // A service step that never ends does not hold the window forever either.
    const stuckLaunch = byId(
      startSteps(
        input({
          launch: { started_at: T0, done_at: null, restarted_at: null },
          now: T0 + 2 * SERVICE_HANG_MS,
        }),
      ),
    );
    expect(stuckLaunch.services?.state).toBe("error");
  });

  it("waits for the worker machines, then only notes the ones that do not answer", () => {
    const activity: ServiceActivity = {
      classifier: [record("classifier", "started", T0), record("classifier", "poll", T0 + 2_000)],
      dispatcher: [record("dispatcher", "started", T0)],
    };
    const machines = [
      { name: "mini", online: true },
      { name: "winpc", online: false },
    ];
    const early = byId(
      startSteps(input({ activity, now: T0 + 5_000, dispatcher: reply({ machines }) })),
    );
    expect(early.machines).toMatchObject({
      state: "running",
      detail: { kind: "count", done: 1, total: 2 },
    });
    const late = byId(
      startSteps(input({ activity, now: T0 + MACHINE_GRACE_MS, dispatcher: reply({ machines }) })),
    );
    expect(late.machines).toMatchObject({
      state: "warn",
      detail: { kind: "offline", names: ["winpc"] },
    });
    expect(late.machines !== undefined && holds(late.machines, new Set())).toBe(false);
    const none = byId(startSteps(input({ activity, dispatcher: reply({}) })));
    expect(none.machines).toBeUndefined();
  });

  it("leaves the dispatcher's steps out while the orchestrator is off", () => {
    const services: readonly ServiceProcess[] = [
      { service: "classifier", state: "running", pid: 1 },
      { service: "dispatcher", state: "stopped", pid: null },
    ];
    const ids = startSteps(input({ services, paused: true })).map((s) => s.id);
    expect(ids).toEqual(["accounts", "repos", "services", "review"]);
  });
});

describe("start dialog gate (#1421)", () => {
  it("shows after the delay, closes for good once nothing holds", () => {
    let gate = stepDialog(closedDialog, true, true, T0);
    expect(gate.shown).toBe(false);
    gate = stepDialog(gate, true, true, T0 + DIALOG_DELAY_MS);
    expect(gate.shown).toBe(true);
    gate = stepDialog(gate, false, true, T0 + 5_000);
    expect(gate).toEqual({ heldSince: null, shown: false, over: true, dismissed: false });
    expect(stepDialog(gate, true, true, T0 + 9_000)).toBe(gate);
  });

  it("closes at any time, keeps loading and opens again from the status bar", () => {
    let gate = stepDialog(closedDialog, true, true, T0);
    gate = stepDialog(gate, true, true, T0 + DIALOG_DELAY_MS);
    gate = dismissDialog(gate);
    expect(gate.shown).toBe(false);
    gate = stepDialog(gate, true, true, T0 + 5_000);
    expect(gate).toMatchObject({ shown: false, over: false, dismissed: true });
    gate = reopenDialog(gate);
    expect(stepDialog(gate, true, true, T0 + 6_000).shown).toBe(true);
    // Closed before it even showed, it stays closed; the end of the start ends the chip too.
    const early = stepDialog(
      dismissDialog(stepDialog(closedDialog, true, true, T0)),
      true,
      true,
      T0 + 9_000,
    );
    expect(early.shown).toBe(false);
    const done = stepDialog(early, false, true, T0 + 10_000);
    expect(done.over).toBe(true);
    expect(reopenDialog(done)).toBe(done);
  });

  it("goes on without the services' later steps too", () => {
    expect(skipWith("services")).toEqual(["services", "review", "machines", "plan"]);
    expect(skipWith("repos")).toEqual(["repos"]);
  });

  it("never shows a fast start and stays shut without accounts", () => {
    const fast = stepDialog(stepDialog(closedDialog, true, true, T0), false, true, T0 + 100);
    expect(fast.over).toBe(true);
    expect(fast.shown).toBe(false);
    expect(stepDialog(closedDialog, true, false, T0 + 9_000)).toBe(closedDialog);
  });

  it("keeps when an account began to fail", () => {
    const first = failingSince(new Map(), ["a"], 1);
    const second = failingSince(first, ["a", "b"], 5);
    expect([...second]).toEqual([
      ["a", 1],
      ["b", 5],
    ]);
    expect([...failingSince(second, ["b"], 9)]).toEqual([["b", 5]]);
  });

  it("lets a skipped or noted step go", () => {
    const step: StartStep = { id: "review", state: "running", detail: null, slow: true };
    expect(holds(step, new Set())).toBe(true);
    expect(holds(step, new Set<StartStepId>(["review"]))).toBe(false);
    expect(stuck(step)).toBe(true);
  });
});

describe("step times and counts (#1421)", () => {
  const step = (id: StartStepId, state: StartStep["state"]): StartStep => ({
    id,
    state,
    detail: null,
    slow: false,
  });

  it("keeps since when each step runs, and drops it once the step stops", () => {
    const first = runningSince(new Map(), [step("accounts", "running")], 1_000);
    expect(first.get("accounts")).toBe(1_000);
    const same = runningSince(first, [step("accounts", "running")], 5_000);
    expect(same).toBe(first);
    expect(elapsedOf(step("accounts", "running"), same, 5_000)).toBe(4_000);
    const next = runningSince(same, [step("accounts", "done"), step("repos", "running")], 6_000);
    expect([...next]).toEqual([["repos", 6_000]]);
    expect(elapsedOf(step("accounts", "done"), next, 6_000)).toBeNull();
    expect(elapsedOf({ ...step("review", "running"), elapsedMs: 31_000 }, next, 6_000)).toBe(
      31_000,
    );
  });
});

/** A small seeded generator, so a failing snapshot can be found again. */
function seeded(seed: number) {
  let state = seed;
  return () => {
    state = (state * 1_103_515_245 + 12_345) % 2_147_483_648;
    return state / 2_147_483_648;
  };
}

describe("step invariants over many snapshots (#1421)", () => {
  const ORDER: readonly StartStepId[] = [
    "accounts",
    "repos",
    "services",
    "review",
    "machines",
    "plan",
  ];
  /** What a step needs before it may run: the account before its load, the services first. */
  const NEEDS: Partial<Record<StartStepId, readonly StartStepId[]>> = {
    repos: ["accounts"],
    review: ["services"],
    machines: ["services"],
    plan: ["services", "review"],
  };

  function snapshot(random: () => number): StartInput {
    const pick = <T>(list: readonly T[]): T => list[Math.floor(random() * list.length)] as T;
    const now = T0 + Math.floor(random() * 200_000);
    const accountsTotal = 1 + Math.floor(random() * 3);
    const answered = Math.floor(random() * (accountsTotal + 1));
    const reposTotal = pick([null, 0, 3, 23, 33]);
    const reposDone = reposTotal === null ? 0 : Math.floor(random() * (reposTotal + 1));
    const passTotal = pick([0, 3, 23]);
    const passDone = Math.floor(random() * (passTotal + 1));
    const up = random() < 0.7;
    const restarted = T0 + 100;
    const classifier: ActivityRecord[] = up ? [record("classifier", "started", T0 + 200)] : [];
    if (up && random() < 0.3) classifier.push(record("classifier", "poll", T0 + 5_000));
    const dispatcher: ActivityRecord[] = up ? [record("dispatcher", "started", T0 + 200)] : [];
    const workers = Math.floor(random() * 3);
    const queued = Math.floor(random() * 3);
    return input({
      now,
      accounts: {
        total: accountsTotal,
        answered,
        complete: answered === accountsTotal,
        failing: [],
      },
      repos: {
        total: reposTotal,
        done: reposDone,
        step: { kind: "repos" },
        complete: answered === accountsTotal && random() < 0.5,
      },
      launch: { started_at: T0, done_at: up ? T0 + 500 : null, restarted_at: restarted },
      activity: { classifier, dispatcher },
      dispatcher: reply({
        max_workers: 3,
        workers,
        queued,
        last_round: random() < 0.3 ? Math.floor((T0 + 6_000) / 1000) : 0,
        machines: random() < 0.5 ? [{ name: "mac", online: random() < 0.5 }] : [],
      }),
      pass: pick([
        undefined,
        null,
        {
          complete: false,
          done: passDone,
          total: passTotal,
          finishing: passTotal > 0 && passDone >= passTotal && random() < 0.5,
          read: new Set<string>(),
          polledAt: null,
        },
      ]),
    });
  }

  it("state, count and bar agree; nothing at 100 % while it runs; no step ahead of its needs", () => {
    const random = seeded(1421);
    for (let run = 0; run < 2_000; run += 1) {
      const given = snapshot(random);
      const steps = startSteps(given);
      const label = JSON.stringify(steps);
      const at = byId(steps);
      for (const step of steps) {
        const { detail } = step;
        if (detail?.kind === "count") {
          expect(step.state, label).toBe("running");
          expect(detail.total, label).toBeGreaterThan(0);
          // A running step is never full: the rest is its finishing phase.
          expect(detail.done, label).toBeLessThan(detail.total);
        }
        if (step.state === "done") expect(detail, label).toBeNull();
        if (detail?.kind === "finishing") expect(step.state, label).toBe("running");
        if (step.state !== "running" && step.state !== "done") continue;
        for (const need of NEEDS[step.id] ?? []) {
          const before = at[need];
          if (before === undefined) continue;
          expect(ORDER.indexOf(need), label).toBeLessThan(ORDER.indexOf(step.id));
          // An earlier step this one needs is never still waiting or at zero.
          expect(before.state, `${step.id} needs ${need}: ${label}`).not.toBe("waiting");
          if (before.detail?.kind === "count") {
            expect(before.detail.done, `${step.id} needs ${need}: ${label}`).toBeGreaterThan(0);
          }
        }
      }
    }
  });

  it("a pass whose reads are through says it finishes, never 23 of 23", () => {
    const steps = byId(
      startSteps(
        input({
          launch: { started_at: T0, done_at: T0 + 500, restarted_at: T0 + 100 },
          activity: { classifier: [record("classifier", "started", T0 + 200)], dispatcher: [] },
          now: T0 + 78_000,
          pass: {
            complete: false,
            done: 23,
            total: 23,
            finishing: true,
            read: new Set<string>(),
            polledAt: null,
          },
        }),
      ),
    );
    expect(steps.review).toMatchObject({ state: "running", detail: { kind: "finishing" } });
  });
});
