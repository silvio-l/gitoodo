import { describe, expect, it } from "vitest";
import type { ActivityRecord, SetupStatus } from "../../core/api";
import type {
  DiskReport,
  DispatcherStatus,
  DispatcherWorkers,
  HygieneStatus,
} from "../../core/types";
import {
  activityStamp,
  desktopAccessProblem,
  health,
  hostFault,
  readableReason,
  type HealthInput,
} from "./model";
import { readableIssue } from "./hygiene";
import { lastErrorText, problemText } from "./partTexts";
import { noteText } from "./pageTexts";
import { setLanguage } from "../../i18n";

const CLASSIFIER = {
  version: "1.2.3",
  secret_backend: "keychain",
  errors: [],
  approvals_needed: [],
  polled: true,
};

const SETUP: SetupStatus = {
  cli: "/usr/local/bin/gitoodo",
  service: "installed",
  classifier: CLASSIFIER,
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
};

const RUNNING: DispatcherWorkers = {
  state: "running",
  workers: [{ issue: "nas/o/r#7", worker: "claude", host: "", restarts: 0 }],
};

function rec(at: string, component: "classifier" | "dispatcher", event: object): ActivityRecord {
  return { v: 1, at, component, version: "1.2.3", ...event } as ActivityRecord;
}

function input(over: Partial<HealthInput> = {}): HealthInput {
  return {
    setup: SETUP,
    activity: { classifier: [], dispatcher: [] },
    workers: RUNNING,
    sync: { lastSuccessAt: 1_000, running: false, errors: [] },
    ...over,
  };
}

function component(result: ReturnType<typeof health>, id: string) {
  const found = result.components.find((c) => c.id === id);
  if (found === undefined) throw new Error(id);
  return found;
}

describe("desktop permissions (#1451)", () => {
  it("asks for this computer's first missing permission before a worker machine's", () => {
    const result = health(
      input({
        desktopAccess: [
          { host: "mini", missing: ["screen_recording"] },
          { missing: ["accessibility", "screen_recording"], stale: ["accessibility"] },
        ],
      }),
    );
    const workers = component(result, "workers");
    expect(workers.state).toBe("needs_you");
    expect(workers.lastError?.params).toEqual({ permission: "accessibility", stale: true });
    expect(workers.lastError?.action).toEqual({
      kind: "request_desktop_permission",
      host: null,
      permission: "accessibility",
    });
  });

  it("names the worker machine and asks there", () => {
    const problem = desktopAccessProblem([{ host: "mini", missing: ["screen_recording"] }]);
    expect(problem?.params).toEqual({ host: "mini", permission: "screen_recording" });
    expect(problem?.action).toEqual({
      kind: "request_desktop_permission",
      host: "mini",
      permission: "screen_recording",
    });
  });

  it("stays quiet while nothing is missing, unknown or the workers are paused", () => {
    expect(desktopAccessProblem(null)).toBeNull();
    expect(desktopAccessProblem([])).toBeNull();
    expect(desktopAccessProblem([{ missing: [] }])).toBeNull();
    expect(component(health(input({ desktopAccess: null })), "workers").state).toBe("running");
    const paused = health(input({ paused: true, desktopAccess: [{ missing: ["accessibility"] }] }));
    expect(component(paused, "workers").lastError?.problem).not.toBe("desktop_permission");
  });

  it("shows a worker computer whose desktop session does not work while workers run", () => {
    const down = health(input({ desktopAccess: [{ host: "hpbox", missing: ["session_stuck"] }] }));
    expect(component(down, "workers").state).toBe("needs_you");
    expect(component(down, "workers").lastError?.problem).toBe("desktop_session");
    // Once the check there passes the overview names it no more, and the card goes.
    const back = health(input({ desktopAccess: [] }));
    expect(component(back, "workers").lastError).toBeNull();
  });
});

describe("health", () => {
  it("reports every part healthy when nothing failed", () => {
    const result = health(input());
    expect(result.failing).toEqual([]);
    expect(result.components.map((c) => [c.id, c.state])).toEqual([
      ["app_sync", "running"],
      ["classifier", "running"],
      ["dispatcher", "running"],
      ["workers", "running"],
      ["keychain", "running"],
    ]);
    expect(component(result, "classifier").version).toBe("1.2.3");
  });

  it("turns an account waiting for keychain approval into a grant action", () => {
    const setup = {
      ...SETUP,
      classifier: { ...CLASSIFIER, errors: ["nas: approval"], approvals_needed: ["nas"] },
      token_access: [{ account: "nas", access: "needsPrompt" as const }],
    };
    const result = health(input({ setup }));
    expect(result.failing).toEqual(["classifier", "keychain"]);
    expect(component(result, "classifier").lastError?.action).toEqual({
      kind: "grant_keychain",
      account: "nas",
    });
    expect(component(result, "keychain").lastError?.action).toEqual({
      kind: "grant_keychain",
      account: "nas",
    });
  });

  it("asks to restart a service that is installed but does not answer", () => {
    const result = health(
      input({
        setup: { ...SETUP, classifier: null, dispatcher_running: false },
        workers: { state: "offline", workers: [] },
      }),
    );
    expect(result.failing).toEqual(["classifier", "dispatcher"]);
    expect(component(result, "classifier").lastError?.action).toEqual({
      kind: "restart_service",
      service: "classifier",
    });
    expect(component(result, "dispatcher").lastError?.problem).toBe("service_stopped");
    expect(component(result, "workers").state).toBe("stopped");
  });

  it("a classifier that does not answer is the services' problem; the dispatcher only waits (#924)", () => {
    // The dispatcher logs "classifier unreachable, retrying": it runs, but nothing moves.
    const result = health(input({ setup: { ...SETUP, classifier: null } }));
    const d = component(result, "dispatcher");
    expect(d.state).toBe("running");
    expect(d.lastError).toBeNull();
    expect(d.note).toEqual({ kind: "services_wait" });
    const c = component(result, "classifier");
    expect(c.state).toBe("error");
    expect(c.lastError?.problem).toBe("service_stopped");
    expect(result.failing).toEqual(["classifier"]);
    // Not registered at all: the classifier line carries the install step.
    const missing = health(input({ setup: { ...SETUP, classifier: null, service: "missing" } }));
    expect(component(missing, "classifier").lastError).toMatchObject({
      problem: "classifier_down",
      action: { kind: "install_service", service: "classifier" },
    });
    expect(component(missing, "dispatcher").state).toBe("running");
    // Answering, or switched off on purpose: nothing to wait for.
    expect(component(health(input()), "dispatcher").note).toBeNull();
    const off = health(input({ setup: { ...SETUP, classifier: null, service_off: true } }));
    expect(component(off, "dispatcher").note).toBeNull();
    expect(component(off, "classifier").state).toBe("stopped");
  });

  it("services held back by Login Items need you, with the step that opens them (#594, #924)", () => {
    const result = health(
      input({
        setup: {
          ...SETUP,
          classifier: null,
          dispatcher_running: false,
          login_items_approval: true,
        },
        workers: { state: "offline", workers: [] },
      }),
    );
    const c = component(result, "classifier");
    expect(c.state).toBe("needs_you");
    expect(c.lastError).toMatchObject({
      problem: "login_items_approval",
      action: { kind: "open_login_items" },
    });
    const d = component(result, "dispatcher");
    expect(d.state).toBe("stopped");
    expect(d.note).toEqual({ kind: "services_wait" });
    expect(result.failing).toEqual(["classifier"]);
  });

  it("services the user switched off are stopped on purpose, not failing (#737)", () => {
    const result = health(
      input({
        setup: {
          ...SETUP,
          classifier: null,
          dispatcher_running: false,
          service_off: true,
          dispatcher_service_off: true,
        },
        workers: { state: "offline", workers: [] },
        activity: {
          classifier: [rec("2026-11-16T07:00:00Z", "classifier", { event: "poll_failed" })],
          dispatcher: [],
        },
      }),
    );
    expect(result.failing).toEqual([]);
    expect(component(result, "classifier").state).toBe("stopped");
    expect(component(result, "classifier").lastError).toBeNull();
    expect(component(result, "dispatcher").state).toBe("stopped");
    expect(component(result, "dispatcher").lastError).toBeNull();
  });

  it("maps app sync causes to sign-in and keychain actions", () => {
    const result = health(
      input({
        sync: {
          lastSuccessAt: null,
          running: false,
          errors: [{ account: "gh", cause: { code: "token_rejected" } }],
        },
      }),
    );
    const sync = component(result, "app_sync");
    // A rejected token is the user's to fix: it needs them rather than failed (#735).
    expect(sync.state).toBe("needs_you");
    expect(sync.lastError).toMatchObject({ problem: "token_rejected", subject: "gh" });
    expect(sync.lastError?.action).toEqual({ kind: "sign_in", account: "gh" });
  });

  it("keeps a recorded dispatcher error current until a worker starts again", () => {
    const refused = rec("2026-11-13T10:00:00Z", "dispatcher", {
      event: "start_refused",
      issue: "nas/o/r#3",
      reason: "claude is not signed in",
      cause: "agent_login",
    });
    const failing = health(input({ activity: { classifier: [], dispatcher: [refused] } }));
    expect(component(failing, "dispatcher").state).toBe("needs_you");
    expect(component(failing, "dispatcher").lastError?.action).toEqual({ kind: "claude_login" });

    const started = rec("2026-11-13T10:05:00Z", "dispatcher", {
      event: "worker_started",
      issue: "nas/o/r#3",
      worker: "claude",
    });
    const recovered = health(
      input({ activity: { classifier: [], dispatcher: [refused, started] } }),
    );
    expect(component(recovered, "dispatcher").state).toBe("running");
    // A solved error is gone, not shown as history in the present tense (#735).
    expect(component(recovered, "dispatcher").lastError).toBeNull();
    expect(component(recovered, "workers").lastActivity).toBe(Date.parse("2026-11-13T10:05:00Z"));
  });

  it("a normal refused start is no dispatcher fault", () => {
    const dispatcher = Array.from({ length: 7 }, (_, i) =>
      rec(`2026-11-13T10:0${String(i)}:00Z`, "dispatcher", {
        event: "start_refused",
        issue: `nas/o/r#${String(i)}`,
        reason: "no capacity",
        cause: "other",
      }),
    );
    const result = health(input({ activity: { classifier: [], dispatcher } }));
    // "other" is a normal refusal (capacity, throttle), not a dispatcher fault.
    expect(component(result, "dispatcher").state).toBe("running");
  });

  it("the classifier's last poll is its last activity", () => {
    const classifier = [
      rec("2026-11-13T09:00:00Z", "classifier", {
        event: "poll",
        repos: 2,
        classified: 1,
        unclassified: 1,
        labels_set: [],
      }),
      rec("2026-11-13T09:05:00Z", "classifier", {
        event: "poll",
        repos: 3,
        classified: 5,
        unclassified: 2,
        labels_set: [],
      }),
    ];
    const result = health(input({ activity: { classifier, dispatcher: [] } }));
    expect(component(result, "classifier").lastActivity).toBe(Date.parse("2026-11-13T09:05:00Z"));
  });
});

describe("state changes show right away (#596)", () => {
  const waiting: SetupStatus = {
    ...SETUP,
    classifier: { ...CLASSIFIER, errors: ["nas: approval"], approvals_needed: ["nas"] },
    token_access: [{ account: "nas", access: "needsPrompt" }],
  };
  const read = Date.parse("2026-11-15T10:04:00Z");
  const poll = (at: string) =>
    rec(at, "classifier", {
      event: "poll",
      repos: 32,
      classified: 0,
      unclassified: 0,
      labels_set: [],
    });

  it("a poll logged after the setup checks clears their keychain error", () => {
    const result = health(
      input({
        setup: waiting,
        setupAt: read,
        activity: { classifier: [poll("2026-11-15T10:04:18Z")], dispatcher: [] },
      }),
    );
    const c = component(result, "classifier");
    expect(c.state).toBe("running");
    expect(c.lastError).toBeNull();
  });

  it("a poll from before the checks does not", () => {
    const result = health(
      input({
        setup: waiting,
        setupAt: read,
        activity: { classifier: [poll("2026-11-15T10:03:00Z")], dispatcher: [] },
      }),
    );
    expect(component(result, "classifier").state).toBe("needs_you");
  });

  it("an error logged after the checks stays an error", () => {
    const error = rec("2026-11-15T10:04:30Z", "classifier", {
      event: "error",
      account: "nas",
      message: "x",
      cause: "network",
    });
    const result = health(
      input({
        setupAt: read,
        activity: { classifier: [poll("2026-11-15T10:04:18Z"), error], dispatcher: [] },
      }),
    );
    expect(component(result, "classifier").lastError?.problem).toBe("network");
  });

  it("the activity stamp changes with every new record", () => {
    const one = { classifier: [poll("2026-11-15T10:04:18Z")], dispatcher: [] };
    const two = {
      classifier: [poll("2026-11-15T10:04:18Z"), poll("2026-11-15T10:05:18Z")],
      dispatcher: [],
    };
    expect(activityStamp(one)).toBe(activityStamp({ ...one }));
    expect(activityStamp(two)).not.toBe(activityStamp(one));
    expect(activityStamp({ classifier: [], dispatcher: [] })).toBe("-|-");
  });
});

describe("a granted keychain approval does not stay an error (#337)", () => {
  const ACC = "acc-18e8532efa43e428-0";
  const approval = (at: string) =>
    rec(at, "classifier", {
      event: "error",
      account: ACC,
      message: "keychain access needs approval",
      cause: "keychain_approval",
    });
  const poll = (at: string, repos = 35, classified = 2, labels: string[] = []) =>
    rec(at, "classifier", {
      event: "poll",
      repos,
      classified,
      unclassified: 690,
      labels_set: labels,
    });
  const started = (at: string) => rec(at, "classifier", { event: "started" });
  // The real activity file at the end of the observed sequence.
  const sequence = [
    approval("2026-11-16T06:57:21Z"),
    poll("2026-11-16T06:57:21.5Z"),
    approval("2026-11-16T06:58:21Z"),
    poll("2026-11-16T06:58:21.5Z"),
    started("2026-11-16T06:59:14Z"),
    approval("2026-11-16T06:59:15Z"),
    poll("2026-11-16T06:59:15.2Z"),
    started("2026-11-16T06:59:21Z"),
    poll("2026-11-16T06:59:56Z"),
    poll("2026-11-16T07:01:24Z"),
    poll("2026-11-16T07:02:52Z"),
    started("2026-11-16T07:05:42Z"),
  ];
  const readable = [{ account: ACC, access: "readable" as const }];
  const live = (over: Partial<NonNullable<SetupStatus["classifier"]>> = {}): SetupStatus => ({
    ...SETUP,
    token_access: readable,
    classifier: { ...CLASSIFIER, ...over },
  });
  const at = (iso: string) => Date.parse(iso);

  it("the classifier busy with its first poll after the restart is not failing", () => {
    const result = health(
      input({
        setup: live({ polled: false }),
        setupAt: at("2026-11-16T07:05:50Z"),
        activity: { classifier: sequence, dispatcher: [] },
      }),
    );
    expect(component(result, "classifier").state).toBe("running");
    expect(result.failing).not.toContain("classifier");
  });

  it("a classifier not answering during the restart is stopped, not waiting for the keychain", () => {
    const result = health(
      input({
        setup: { ...SETUP, token_access: readable, classifier: null },
        setupAt: at("2026-11-16T07:05:43Z"),
        activity: { classifier: sequence, dispatcher: [] },
      }),
    );
    const c = component(result, "classifier");
    expect(c.state).toBe("error");
    expect(c.lastError?.problem).toBe("service_stopped");
    expect(c.lastError?.action).toEqual({ kind: "restart_service", service: "classifier" });
  });

  it("an approval the services can now read is no longer asked for", () => {
    // The live answer still names the account, but `token-access` already says readable.
    const result = health(
      input({
        setup: live({
          errors: [`${ACC}: keychain access needs approval`],
          approvals_needed: [ACC],
        }),
        setupAt: at("2026-11-16T06:59:16Z"),
        activity: { classifier: sequence.slice(0, 7), dispatcher: [] },
      }),
    );
    const c = component(result, "classifier");
    expect(c.state).toBe("running");
    // Solved, so gone: no stale keychain message next to "running" (#735).
    expect(c.lastError).toBeNull();
  });

  it("the poll after the restart clears the error even with an older live answer", () => {
    const result = health(
      input({
        setup: live({
          errors: [`${ACC}: keychain access needs approval`],
          approvals_needed: [ACC],
        }),
        setupAt: at("2026-11-16T07:08:00Z"),
        activity: {
          classifier: [...sequence, poll("2026-11-16T07:08:32Z", 34, 416)],
          dispatcher: [],
        },
      }),
    );
    expect(component(result, "classifier").state).toBe("running");
    expect(result.failing).toEqual([]);
  });

  it("a poll that had the error itself does not clear it", () => {
    const waiting: SetupStatus = {
      ...SETUP,
      classifier: { ...CLASSIFIER, errors: [`${ACC}: approval`], approvals_needed: [ACC] },
      token_access: [{ account: ACC, access: "needsPrompt" }],
    };
    const result = health(
      input({
        setup: waiting,
        // Read just before the cycle that wrote the error and its poll.
        setupAt: at("2026-11-16T06:59:14.5Z"),
        activity: { classifier: sequence.slice(0, 7), dispatcher: [] },
      }),
    );
    const c = component(result, "classifier");
    expect(c.state).toBe("needs_you");
    expect(c.lastError?.action).toEqual({ kind: "grant_keychain", account: ACC });
    expect(c.lastError?.at).toBe(at("2026-11-16T06:59:15Z"));
  });

  it("an error of an earlier cycle is gone once a clean poll followed", () => {
    const result = health(
      input({
        setup: live(),
        setupAt: at("2026-11-16T07:04:00Z"),
        activity: { classifier: sequence.slice(0, 11), dispatcher: [] },
      }),
    );
    const c = component(result, "classifier");
    expect(c.state).toBe("running");
    expect(c.lastError).toBeNull();
  });
});

describe("one truthful state per part (#735)", () => {
  const idle: DispatcherWorkers = { state: "running", workers: [] };
  const status = (over: Partial<DispatcherStatus> = {}): DispatcherStatus => ({
    usage: { state: "unknown" } as unknown as DispatcherStatus["usage"],
    threshold_percent: 90,
    workers: 0,
    max_workers: 2,
    queued: 0,
    throttled: false,
    locked_until: null,
    ...over,
  });

  it("shows a calm wake note when a previous desktop check did not answer", () => {
    const workers = component(
      health(
        input({
          dispatcher: status({
            host_waits: 1,
            host_wait_reasons: { sleeping: 1 },
            host_wait_machines: { sleeping: { hpbox: 1 } },
            host_sleep: { hpbox: { sleeping: true, waking: true } },
          }),
          desktopAccess: [{ host: "hpbox", missing: ["session_stuck"] }],
        }),
      ),
      "workers",
    );
    expect(workers.lastError).toBeNull();
    expect(workers.note).toEqual({
      kind: "sleep_wait",
      waits: [{ host: "hpbox", state: "waking" }],
    });
  });

  it("keeps real missing desktop permissions visible on a sleeping machine while hiding session timeouts", () => {
    const workers = component(
      health(
        input({
          dispatcher: status({
            host_sleep: { macair: { sleeping: true, waking: false, wakeable: true } },
          }),
          desktopAccess: [{ host: "macair", missing: ["session_stuck", "accessibility"] }],
        }),
      ),
      "workers",
    );
    expect(workers.state).toBe("needs_you");
    expect(workers.lastError).toMatchObject({
      problem: "desktop_permission",
      params: { host: "macair", permission: "accessibility" },
      action: { kind: "request_desktop_permission", host: "macair", permission: "accessibility" },
    });
  });

  it("no worker because nothing is ready is ready, not stopped", () => {
    const result = health(input({ workers: idle, dispatcher: status(), paused: false }));
    const workers = component(result, "workers");
    expect(workers.state).toBe("idle");
    // Work that comes by itself needs no word (#924).
    expect(workers.note).toBeNull();
    expect(result.failing).toEqual([]);
  });

  it("ready issues waiting for a free slot start by themselves, without a note", () => {
    const result = health(
      input({ workers: idle, dispatcher: status({ queued: 3, host_waits: 1 }) }),
    );
    expect(component(result, "workers").state).toBe("idle");
    expect(component(result, "workers").note).toBeNull();
  });

  it("everything ready waiting for a missing host needs you with the hosts page", () => {
    const result = health(
      input({ workers: idle, dispatcher: status({ queued: 4, host_waits: 4 }), paused: false }),
    );
    const workers = component(result, "workers");
    expect(workers.state).toBe("needs_you");
    expect(workers.lastError).toMatchObject({ problem: "host_wait", count: 4 });
    expect(workers.lastError?.action).toEqual({ kind: "open_hosts" });
    expect(result.failing).toEqual(["workers"]);
  });

  it("a full build budget needs you with the Storage page, not the hosts page (#1804)", () => {
    const result = health(
      input({
        workers: idle,
        dispatcher: status({
          queued: 12,
          host_waits: 10,
          host_wait_reasons: { build_budget: 10 },
          host_wait_machines: { build_budget: { macstudio: 10 } },
        }),
        paused: false,
      }),
    );
    const workers = component(result, "workers");
    expect(workers.state).toBe("needs_you");
    expect(workers.lastError).toMatchObject({ problem: "host_wait", count: 10 });
    expect(workers.lastError?.action).toEqual({ kind: "open_storage" });
  });

  it("a build that waits is a calm note while Gitoodo cleans up for it (#1804)", () => {
    const result = health(
      input({
        workers: idle,
        dispatcher: status({
          queued: 4,
          host_waits: 3,
          host_wait_reasons: { build_budget: 3 },
          host_wait_machines: { build_budget: { macstudio: 3 } },
          disk: {
            cleanup: { running: true, done_for: "ok", at: 0, freed_bytes: 0, build_held: true },
          } as unknown as DiskReport,
        }),
        paused: false,
      }),
    );
    const workers = component(result, "workers");
    expect(workers.state).toBe("idle");
    expect(workers.lastError).toBeNull();
    expect(workers.note).toEqual({ kind: "build_cleaning", count: 3 });
    expect(result.failing).not.toContain("workers");
  });

  it("unknown host labels are asked per issue on Asked of me, not counted by the workers part (#919)", () => {
    const running: DispatcherWorkers = { state: "running", workers: [{} as never] };
    const result = health(
      input({
        workers: running,
        dispatcher: status({
          queued: 100,
          host_waits: 99,
          host_wait_reasons: { unknown_host: 99 },
          unknown_hosts: { lab: 50, studio: 39, nas: 10 },
        }),
        paused: false,
      }),
    );
    const workers = component(result, "workers");
    expect(workers.state).toBe("running");
    expect(workers.lastError).toBeNull();
    expect(result.failing).not.toContain("workers");
  });

  it("issues for a system nobody connected yet never need you", () => {
    const result = health(
      input({
        workers: idle,
        dispatcher: status({
          queued: 54,
          host_waits: 54,
          host_wait_reasons: { no_platform: 54 },
          missing_platforms: { windows: 12, linux: 42 },
        }),
        paused: false,
      }),
    );
    expect(component(result, "workers").state).toBe("idle");
    // Not "nothing ready": the page says what they wait for (#871).
    expect(component(result, "workers").note).toEqual({ kind: "machine_wait", count: 54 });
    expect(result.failing).toEqual([]);
  });

  it("an idle dispatcher's heartbeat is its last activity, not its last worker start", () => {
    const result = health(
      input({
        activity: {
          classifier: [],
          dispatcher: [
            {
              v: 1,
              at: "2026-11-17T07:08:38Z",
              component: "dispatcher",
              version: "0.1.0",
              event: "worker_started",
              issue: "a/o/r#1",
              worker: "w",
            } as never,
          ],
        },
        workers: idle,
        dispatcher: status({ last_round: Date.parse("2026-11-17T08:05:00Z") / 1000 }),
      }),
    );
    expect(component(result, "dispatcher").lastActivity).toBe(Date.parse("2026-11-17T08:05:00Z"));
  });

  it("waits that end by themselves never need you", () => {
    const result = health(
      input({
        workers: idle,
        dispatcher: status({
          queued: 3,
          host_waits: 3,
          host_wait_reasons: { at_capacity: 2, usage_gate: 1 },
        }),
        paused: false,
      }),
    );
    const workers = component(result, "workers");
    expect(workers.state).toBe("idle");
    expect(result.failing).toEqual([]);
  });

  it("a usage limit holds workers back with its end", () => {
    const result = health(
      input({
        workers: idle,
        dispatcher: status({ throttled: true, locked_until: 1_800_000_000 }),
      }),
    );
    expect(component(result, "workers").note).toEqual({
      kind: "usage_limit",
      until: 1_800_000_000_000,
    });
  });

  it("a paused orchestrator is stopped on purpose, whatever waits", () => {
    const result = health(
      input({ workers: idle, dispatcher: status({ queued: 2, host_waits: 2 }), paused: true }),
    );
    const workers = component(result, "workers");
    expect(workers.state).toBe("stopped");
    expect(workers.note).toEqual({ kind: "paused" });
    expect(result.failing).toEqual([]);
  });

  it("a low disk holds new workers back and opens Storage (#771, #970)", () => {
    const result = health(
      input({ workers: idle, dispatcher: status({ queued: 2, disk_low: true }), paused: false }),
    );
    const workers = component(result, "workers");
    expect(workers.state).toBe("needs_you");
    expect(workers.lastError).toMatchObject({ problem: "disk_low" });
    expect(workers.lastError?.action).toEqual({ kind: "open_storage" });
    expect(result.failing).toEqual(["workers"]);
  });

  it("a low disk whose automatic clean-up copes is a note, never needs you", () => {
    const copes = status({
      queued: 2,
      disk_low: true,
      disk: { level: "low", volumes: [], paused: 0, attention: "info" },
    });
    const idleWorkers = component(health(input({ workers: idle, dispatcher: copes })), "workers");
    expect(idleWorkers.state).toBe("idle");
    expect(idleWorkers.note).toEqual({ kind: "disk_low", cleaning: true });
    expect(idleWorkers.lastError).toBeNull();
    // Stuck after the clean-up did all it may: needs you again.
    const stuck = status({
      queued: 2,
      disk_low: true,
      disk: { level: "low", volumes: [], paused: 0, attention: "warn" },
    });
    expect(component(health(input({ workers: idle, dispatcher: stuck })), "workers").state).toBe(
      "needs_you",
    );
  });

  it("workers paused on a full disk need you even while they run (#970)", () => {
    const busy: DispatcherWorkers = {
      state: "running",
      workers: [{ issue: "a/o/r#1", worker: "claude", host: "", disk_paused: true }],
    } as unknown as DispatcherWorkers;
    const disk = {
      level: "critical" as const,
      volumes: [],
      paused: 1,
    };
    const workers = component(
      health(input({ workers: busy, dispatcher: status({ disk_low: true, disk }) })),
      "workers",
    );
    expect(workers.state).toBe("needs_you");
    expect(workers.lastError).toMatchObject({
      problem: "disk_critical",
      action: { kind: "open_storage" },
    });
    // Switched off on purpose: the pause is no news.
    const off = health(
      input({ workers: busy, dispatcher: status({ disk_low: true, disk }), paused: true }),
    );
    expect(component(off, "workers").lastError).toBeNull();
  });

  it("a machine that cannot start workers needs you, even while others run (#982)", () => {
    const fault = {
      host: "studio",
      local: true,
      kind: "agent_missing" as const,
      reason: "claude was not found",
      since: 1_800_000_000,
      // One retry for a missing agent (#1491).
      failures: 2,
      retry_at: 1_800_000_060,
    };
    const busy: DispatcherWorkers = {
      state: "running",
      workers: [{ issue: "a/o/r#1", worker: "claude", host: "mini" }],
    } as unknown as DispatcherWorkers;
    const missing = component(
      health(input({ workers: busy, dispatcher: status({ machine_faults: [fault] }) })),
      "workers",
    );
    expect(missing.state).toBe("needs_you");
    expect(missing.lastError).toMatchObject({
      problem: "agent_missing",
      subject: null,
      at: 1_800_000_000_000,
      action: { kind: "open_settings" },
    });
    const remote = {
      ...fault,
      host: "mini",
      local: false,
      kind: "start_failed" as const,
      failures: 1,
    };
    // A first failed start there is retried quietly; only a repeated one needs you (#1466).
    expect(
      component(
        health(input({ workers: idle, dispatcher: status({ machine_faults: [remote] }) })),
        "workers",
      ).lastError,
    ).toBeNull();
    // One start confirmation is a passing race, also an hour later without a start there (#1703).
    const prompt = {
      ...remote,
      cause: "start_confirmation",
      since: Date.now() / 1000 - 3600,
    };
    const workersOf = (f: typeof prompt) =>
      component(
        health(input({ workers: idle, dispatcher: status({ machine_faults: [f] }) })),
        "workers",
      ).lastError;
    expect(workersOf(prompt)).toBeNull();
    expect(workersOf({ ...prompt, failures: 3 })).toMatchObject({ params: { host: "mini" } });
    const repeated = { ...remote, failures: 3 };
    const other = component(
      health(input({ workers: idle, dispatcher: status({ machine_faults: [repeated] }) })),
      "workers",
    );
    // A worker machine is named in the text, never "this computer", and fixed there (#965).
    expect(other.lastError).toMatchObject({
      problem: "start_failed",
      subject: null,
      params: { host: "mini", reason: "claude was not found" },
      action: { kind: "open_hosts" },
    });
    const copy = component(
      health(
        input({
          workers: idle,
          dispatcher: status({
            machine_faults: [
              {
                ...repeated,
                kind: "no_checkout" as const,
                agent: "codex" as const,
                repo: "o/r",
                reason:
                  "cannot start on mini: satellite: checkout: could not create the copy of r: fatal: could not read Username",
              },
            ],
          }),
        }),
      ),
      "workers",
    );
    expect(copy.state).toBe("needs_you");
    expect(copy.lastError).toMatchObject({
      problem: "no_checkout",
      params: {
        host: "mini",
        agent: "Codex",
        repo: "o/r",
        reason: "could not create the copy of r: fatal: could not read Username",
      },
      action: { kind: "open_hosts" },
    });
    // The copy failed here first, as git on this computer cannot reach the forge (#2068): retried
    // quietly like any copy fault, then said with the fix on this computer.
    const offline = {
      ...remote,
      kind: "no_checkout" as const,
      repo: "o/r",
      cause: "local_git_network",
      reason: "cannot start on mini: this computer cannot reach the forge with git …",
    };
    const workersFor = (f: typeof offline) =>
      component(
        health(input({ workers: idle, dispatcher: status({ machine_faults: [f] }) })),
        "workers",
      ).lastError;
    expect(workersFor(offline)).toBeNull();
    expect(workersFor({ ...offline, failures: 3 })).toMatchObject({
      problem: "no_checkout",
      params: { host: "mini", repo: "o/r", cause: "local_git_network" },
      action: { kind: "restart_service", service: "dispatcher" },
    });
    // Another build there is updated by Gitoodo: no notice while that runs (#1466), also for
    // the raw restart error of an older dispatcher.
    const outdated = {
      ...remote,
      kind: "outdated" as const,
      reason:
        "cannot start on mini: satellite: outdated build: mini runs another build of gitoodo 0.1.0",
    };
    const legacy = {
      ...repeated,
      reason:
        'cannot restart on mini: Err("satellite: outdated build: mini runs another build of gitoodo 0.1.0 … update Gitoodo there in Settings → Worker and test machines")',
    };
    for (const phase of [undefined, "updating", "waiting", "retrying"] as const) {
      const quiet = component(
        health(
          input({
            workers: idle,
            dispatcher: status({
              machine_faults: [outdated, legacy],
              ...(phase === undefined ? {} : { machine_updates: [{ host: "mini", phase }] }),
            }),
          }),
        ),
        "workers",
      );
      expect(quiet.lastError, phase).toBeNull();
    }
    expect(hostFault(status({ machine_faults: [legacy] }), "mini")).toBeNull();
    // Only an update that is stuck is one notice with the way to the machine list.
    const stale = component(
      health(
        input({
          workers: idle,
          dispatcher: status({
            machine_faults: [outdated],
            machine_updates: [{ host: "mini", phase: "failed", reason: "no_toolchain" }],
          }),
        }),
      ),
      "workers",
    );
    expect(stale.state).toBe("needs_you");
    expect(stale.lastError).toMatchObject({
      problem: "outdated_build",
      params: { host: "mini" },
      action: { kind: "open_hosts" },
    });
    // Its card in Settings shows the same fault instead of "set up" (#965).
    const card = status({ machine_faults: [fault, { ...remote, kind: "no_checkout" as const }] });
    expect(hostFault(card, "mini")?.kind).toBe("no_checkout");
    expect(hostFault(card, "studio")).toBeNull();
    expect(hostFault(card, "box")).toBeNull();
    // A worker machine that does not answer stays quiet: it is retried by itself and Settings
    // shows it offline; this computer's own fault still shows.
    const gone = { ...remote, kind: "unreachable" as const };
    expect(hostFault(status({ machine_faults: [gone] }), "mini")).toBeNull();
    expect(
      component(
        health(input({ workers: idle, dispatcher: status({ machine_faults: [gone] }) })),
        "workers",
      ).lastError,
    ).toBeNull();
    // Signing in to Claude only fixes a Claude Code login on this computer (#963).
    const login = (reason: string, local = true) =>
      component(
        health(
          input({
            workers: idle,
            dispatcher: status({
              machine_faults: [{ ...fault, kind: "agent_login" as const, reason, local }],
            }),
          }),
        ),
        "workers",
      ).lastError?.action;
    expect(login("Claude Code is not logged in")).toEqual({ kind: "claude_login" });
    expect(login("Codex is not logged in; run `codex login`")).toEqual({ kind: "open_settings" });
    expect(login("Gemini CLI is not logged in")).toEqual({ kind: "open_settings" });
    // A worker machine is fixed there, from its row under Settings › Worker machines (#965).
    expect(login("Claude Code is not logged in", false)).toEqual({ kind: "open_hosts" });
    // Switched off on purpose: nothing starts anyway.
    const paused = health(
      input({ workers: idle, dispatcher: status({ machine_faults: [fault] }), paused: true }),
    );
    expect(component(paused, "workers").state).toBe("stopped");
  });

  it("a fault's reason reads without its transport prefix or debug form (#1466)", () => {
    expect(
      readableReason('cannot restart on mbs: Err("satellite: outdated build: mbs runs \\"x\\"")'),
    ).toBe('mbs runs "x"');
    expect(readableReason("cannot start on mbs: checkout: denied")).toBe("denied");
  });

  it("a worker machine left without any signed-in agent is said with the way to fix it", () => {
    // #1259: before a start fails there, with the transfer and sign-in actions one click away.
    const stranded = component(
      health(input({ workers: idle, dispatcher: status({ stranded: ["hpbox"] }) })),
      "workers",
    ).lastError;
    expect(stranded?.problem).toBe("host_signed_out");
    expect(stranded?.params).toEqual({ host: "hpbox" });
    expect(stranded?.action).toEqual({ kind: "open_hosts" });
    expect(problemText("host_signed_out", undefined, { host: "hpbox" })).toContain("hpbox");
  });

  it.each([
    ["local", undefined, "backupd"],
    ["mini", "acc/example/whispaste-api#189", "mysqld"],
  ] as const)("explains deleted files in the status overview for %s", (host, issue, process) => {
    setLanguage("en");
    const disk: DiskReport = {
      level: "critical",
      volumes: [],
      paused: 1,
      cleanup: { running: false, done_for: "critical", at: 1, freed_bytes: 0 },
    };
    const dispatcher = status(host === "local" ? { disk } : { disk_hosts: { mini: disk } });
    const hygiene = {
      checked_at: 1,
      removed: 0,
      remote_deleted: 0,
      leftovers: [],
      disk: null,
      errors: [],
      unlinked_files: {
        [host]: [{ pid: 1234, process, bytes: 230_000_000_000, ...(issue ? { issue } : {}) }],
      },
    };
    const error = component(health(input({ dispatcher, hygiene })), "workers").lastError;
    expect(error?.action).toEqual({ kind: "open_storage" });
    if (error === null) throw new Error("no disk warning");
    const text = lastErrorText(error).replace(/\u00a0/g, " ");
    expect(text).toContain("230 GB in deleted files");
    expect(text).toContain(`${process} (PID 1234)`);
    if (issue) expect(text).toContain("mini: disk almost full");
    expect(text).toContain(issue ? "Stop worker example/whispaste-api #189" : "Stop the process");
  });

  it("running workers keep running on a low disk, with a note that new ones wait", () => {
    const busy: DispatcherWorkers = {
      state: "running",
      workers: [{ issue: "a/o/r#1", worker: "claude", host: "" }],
    } as unknown as DispatcherWorkers;
    const workers = component(
      health(input({ workers: busy, dispatcher: status({ disk_low: true }) })),
      "workers",
    );
    expect(workers.state).toBe("running");
    expect(workers.note).toEqual({ kind: "disk_low" });
  });

  it("the cleanup round's disk reading stands in for an older dispatcher", () => {
    const hygiene: HygieneStatus = {
      checked_at: 1_800_000_000,
      removed: 0,
      remote_deleted: 0,
      leftovers: [],
      disk: { free_bytes: 1, total_bytes: 100, min_free_bytes: 10, low: true },
      errors: [],
    };
    const result = health(input({ workers: idle, dispatcher: status(), hygiene }));
    expect(component(result, "workers").lastError?.problem).toBe("disk_low");
    // The dispatcher's live answer wins over the last round's reading.
    const live = health(input({ workers: idle, dispatcher: status({ disk_low: false }), hygiene }));
    expect(component(live, "workers").state).toBe("idle");
  });

  it("a readable keychain runs and says nothing more (#924)", () => {
    const keychain = component(health(input()), "keychain");
    expect(keychain.state).toBe("running");
    expect(keychain.note ?? null).toBeNull();
  });

  it("issue keys are shown without the account id", () => {
    expect(readableIssue("acc-18e87ce7139178c8-0/alex/garden#62")).toBe("alex/garden #62");
    expect(readableIssue("free text")).toBe("free text");
  });
});

// The machine wait note says the dispatcher removes the label after an hour (#2520, #2530).
describe("machine wait note", () => {
  const HOUR_WORD = {
    de: "Stunde",
    en: "hour",
    es: "hora",
    ar: "ساعة",
    "zh-Hans": "小时",
    hi: "घंटे",
  } as const;

  it("names removing the host: or os: labels after an hour, for one and many issues", () => {
    try {
      for (const [lang, word] of Object.entries(HOUR_WORD)) {
        setLanguage(lang as keyof typeof HOUR_WORD);
        for (const count of [1, 2, 3, 11, 54]) {
          const text = noteText({ kind: "machine_wait", count });
          expect(text, `${lang} ${count}`).toContain(word);
          expect(text, `${lang} ${count}`).toContain("host:");
          expect(text, `${lang} ${count}`).toContain("os:");
        }
      }
    } finally {
      setLanguage("de");
    }
  });
});
