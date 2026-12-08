import { describe, expect, it } from "vitest";
import type { ActiveRepo, SetupStatus, SkillCatalog, SkillPackageEntry } from "../../core/api";
import type { DispatcherStatusReply } from "../../core/types";
import {
  currentStep,
  deriveSteps,
  freeLabels,
  neighbours,
  blockedAfter,
  pickTarget,
  planLabels,
  readiness,
  shownStep,
  type SetupChecks,
  type SetupStep,
  type StepState,
  workerSeesSkill,
  labelWork,
  legacyRenames,
  workerSkillTarget,
} from "./setup";

const classifier = {
  version: "1",
  secret_backend: "keychain",
  errors: [],
  approvals_needed: [],
  polled: true,
};
const active: ActiveRepo = {
  account_id: "a1",
  full_name: "o/r",
  clone_path: "/c/r",
  copy_source: "clone_root",
  local_path: null,
  clone: { state: "ready" },
};
const status: SetupStatus = {
  cli: "/usr/local/bin/gitoodo",
  service: "installed",
  classifier,
  active_repos: [active],
  ready_label: "status:ready",
  dispatcher_supported: true,
  services_supported: true,
  dispatcher_service: "installed",
  dispatcher_running: true,
  installed_cli: "/Users/me/Library/Application Support/gitoodo/bin/gitoodo",
  app_version: "1",
  installed_cli_version: "1",
  version_state: "match",
  token_access: [],
};
const running = (workers: number): DispatcherStatusReply => ({
  state: "running",
  status: {
    usage: {} as never,
    threshold_percent: 80,
    throttled: false,
    locked_until: null,
    workers,
    max_workers: 2,
    queued: 0,
  },
});
const all: SetupChecks = {
  status,
  accounts: 1,
  needingToken: 0,
  disabled: [],
  target: { account: "a1", repo: "o/r" },
  missingLabels: 0,
  dispatcher: running(1),
  agentsMd: "current",
};

describe("setup assistant", () => {
  it("derives every step from the checks and resumes at the first open one", () => {
    const cases: [string, Partial<SetupChecks>, string, string][] = [
      ["all done", {}, "done done done done done done done", "success"],
      [
        "no service",
        { status: { ...status, service: "missing" } },
        "todo done done done done done blocked",
        "service",
      ],
      [
        "classifier silent",
        { status: { ...status, classifier: null } },
        "todo done done done done done blocked",
        "service",
      ],
      [
        "no account",
        { accounts: 0 },
        "done todo blocked blocked blocked blocked blocked",
        "account",
      ],
      [
        "token to renew",
        { needingToken: 1 },
        "done todo blocked blocked blocked blocked blocked",
        "account",
      ],
      [
        "labels missing",
        { missingLabels: 3 },
        "done done todo blocked blocked blocked blocked",
        "labels",
      ],
      [
        "labels unknown",
        { missingLabels: null },
        "done done todo blocked blocked blocked blocked",
        "labels",
      ],
      ["no repo yet", { target: null }, "done done todo blocked blocked blocked blocked", "labels"],
      [
        "repo not active",
        { status: { ...status, active_repos: [] } },
        "done done done todo blocked blocked blocked",
        "repo",
      ],
      ...(["missing", "no_origin", "not_repo"] as const).map(
        (state): [string, Partial<SetupChecks>, string, string] => [
          `clone ${state}`,
          { status: { ...status, active_repos: [{ ...active, clone: { state } }] } },
          "done done done done todo blocked blocked",
          "local",
        ],
      ),
      [
        "clone of another repo",
        {
          status: {
            ...status,
            active_repos: [{ ...active, clone: { state: "foreign", remote: "https://x/o/y" } }],
          },
        },
        "done done done done todo blocked blocked",
        "local",
      ],
      [
        "repo switched off",
        { disabled: [{ account_id: "a1", full_name: "o/r" }] },
        "done done done todo blocked blocked blocked",
        "repo",
      ],
      [
        "dispatcher off",
        { dispatcher: { state: "offline", status: null } },
        "done done done done done done todo",
        "worker",
      ],
      [
        "no worker yet",
        { dispatcher: running(0) },
        "done done done done done done waiting",
        "worker",
      ],
      [
        "copies of other adopted repos pending",
        { copiesPending: 2 },
        "done done done done todo blocked blocked",
        "local",
      ],
      ...(["missing", "outdated", null] as const).map(
        (agentsMd): [string, Partial<SetupChecks>, string, string] => [
          `agent instructions ${String(agentsMd)}`,
          { agentsMd },
          "done done done done done todo done",
          "agent",
        ],
      ),
    ];
    for (const [name, change, want, resume] of cases) {
      const steps = deriveSteps({ ...all, ...change });
      expect(Object.values(steps).join(" "), name).toBe(want);
      expect(currentStep(steps), name).toBe(resume);
    }
  });

  it("targets an active repo of a connected account, else the user's pick", () => {
    const pick = { account: "a2", repo: "o/x" };
    expect(pickTarget(status, [], ["a1", "a2"], pick)).toEqual({ account: "a1", repo: "o/r" });
    expect(pickTarget(status, [], ["a2"], pick)).toEqual(pick);
    expect(pickTarget(status, [], ["a3"], pick)).toBeNull();
    const off = [{ account_id: "a1", full_name: "o/r" }];
    expect(pickTarget(status, off, ["a1"], null)).toBeNull();
  });

  it("maps each existing label once and creates the rest", () => {
    const choices = { "status:ready": "ready", "status:blocked": "ready", "type:bug": "" };
    expect(planLabels(["status:ready", "status:blocked", "type:bug"], choices)).toEqual({
      mapping: { "status:ready": "ready" },
      create: ["status:blocked", "type:bug"],
    });
    expect(freeLabels(["ready", "bug"], { "status:ready": "ready" }, "type:bug")).toEqual(["bug"]);
    expect(freeLabels(["ready", "bug"], { "status:ready": "ready" }, "status:ready")).toEqual([
      "ready",
      "bug",
    ]);
  });
});

describe("wizard navigation (#589)", () => {
  const steps: Record<SetupStep, StepState> = {
    service: "done",
    account: "done",
    labels: "todo",
    repo: "blocked",
    local: "blocked",
    agent: "blocked",
    worker: "blocked",
  };

  it("shows the current step unless the user went elsewhere, and the last one when all are done", () => {
    expect(shownStep("labels", null)).toBe("labels");
    expect(shownStep("labels", "service")).toBe("service");
    expect(shownStep("success", null)).toBe("worker");
  });

  it("goes back and forward one step, never into a blocked one", () => {
    expect(neighbours(steps, "service")).toEqual({ back: null, next: "account" });
    expect(neighbours(steps, "account")).toEqual({ back: "service", next: "labels" });
    expect(neighbours(steps, "labels")).toEqual({ back: "account", next: null });
    expect(neighbours({ ...steps, worker: "done" }, "worker").next).toBeNull();
  });

  it("names the blocked step after the shown one, so Next can say why it is off", () => {
    expect(blockedAfter(steps, "labels")).toBe("repo");
    expect(blockedAfter(steps, "account")).toBeNull();
    expect(blockedAfter({ ...steps, worker: "done" }, "worker")).toBeNull();
  });
});

describe("final check (#601)", () => {
  const red = (c: Pick<SetupChecks, "status" | "target" | "dispatcher" | "agent">) =>
    readiness(c)
      .filter((i) => !i.ok)
      .map((i) => `${i.item}>${i.fix}`)
      .join(" ");

  it("is all green only when services, tokens, clone and dispatcher service are live", () => {
    expect(red(all)).toBe("");
  });

  it("names the one step that fixes each red item", () => {
    expect(
      red({
        ...all,
        status: {
          ...status,
          dispatcher_service: "missing",
          active_repos: [{ ...active, clone: { state: "missing" } }],
          token_access: [{ account: "a1", access: "needsPrompt" }],
        },
        dispatcher: null,
      }),
    ).toBe("tokens>service clone>local dispatcherService>worker dispatcherRunning>worker");
    expect(
      red({ ...all, status: { ...status, classifier: { ...classifier, errors: ["a1: 401"] } } }),
    ).toBe("polling>account");
  });

  it("keeps the service step open while a token needs a prompt, and the worker step without the dispatcher service", () => {
    const tokens = deriveSteps({
      ...all,
      status: { ...status, token_access: [{ account: "a1", access: "needsPrompt" }] },
    });
    expect(tokens.service).toBe("todo");
    const spawned = deriveSteps({ ...all, status: { ...status, dispatcher_service: "missing" } });
    expect(spawned.worker).toBe("todo");
    expect(currentStep(spawned)).toBe("worker");
    // The store build cannot install services: nothing to ask for there.
    const store = deriveSteps({
      ...all,
      status: { ...status, services_supported: false, dispatcher_service: "unsupported" },
    });
    expect(store.worker).toBe("done");
  });

  it("keeps the worker step open and the check red while the worker agent cannot start (#714)", () => {
    const missing = { state: "not_installed", kind: "claude_code", fix: "npm i -g x" } as const;
    const steps = deriveSteps({ ...all, agent: missing });
    expect(steps.worker).toBe("todo");
    expect(currentStep(steps)).toBe("worker");
    expect(red({ ...all, agent: missing })).toBe("agent>worker");
    expect(red({ ...all, agent: { state: "unknown", kind: "claude_code" } })).toBe("agent>worker");
    expect(red({ ...all, agent: { state: "ready", kind: "claude_code", version: "2" } })).toBe("");
    // An unconfirmed check does not hold the step, only the final check; unread or store: no row.
    expect(deriveSteps({ ...all, agent: { state: "unknown", kind: "claude_code" } }).worker).toBe(
      "done",
    );
    expect(red({ ...all, agent: { state: "store", kind: "claude_code" } })).toBe("");
  });
});

describe("worker skill (#603)", () => {
  const catalog = (state: SkillPackageEntry["state"]): SkillCatalog => ({
    target: "shared",
    skills_dir: "/home/u/.agents/skills",
    access_required: false,
    packages: [
      { id: "questions", name: "gitoodo-questions", path: "", state, managed: true, linked: false },
    ],
  });
  it("installs where the worker agent looks", () => {
    expect(workerSkillTarget("claude_code")).toBe("claude");
    expect(workerSkillTarget("codex")).toBe("shared");
    expect(workerSkillTarget("gemini")).toBe("shared");
  });
  it("counts any present copy and nothing else", () => {
    expect(workerSeesSkill(catalog("current"))).toBe(true);
    expect(workerSeesSkill(catalog("outdated"))).toBe(true);
    expect(workerSeesSkill(catalog("modified"))).toBe(true);
    expect(workerSeesSkill(catalog("missing"))).toBe(false);
    expect(workerSeesSkill(catalog(null))).toBe(false);
  });
});

describe("legacy labels in the label step (#591)", () => {
  const preview = {
    mapped: [
      { existing: "prio:1", catalog: "priority:p1", rename: true },
      { existing: "ready", catalog: "ready", rename: false },
    ],
    to_create: ["priority:p0"],
    untouched: [],
  };
  it("lists only the renames", () => {
    expect(legacyRenames(preview)).toEqual([{ existing: "prio:1", catalog: "priority:p1" }]);
  });
  it("keeps the step open while legacy names remain, even with nothing to create", () => {
    expect(labelWork(preview)).toBe(2);
    expect(labelWork({ ...preview, to_create: [] })).toBe(1);
    expect(labelWork({ mapped: [], to_create: [] })).toBe(0);
  });
});

describe("legacy name beside its catalog label (#591)", () => {
  const preview = {
    mapped: [
      { existing: "prio:1", catalog: "priority:p1", rename: true },
      { existing: "priority:p1", catalog: "priority:p1", rename: false },
    ],
    to_create: [],
    untouched: [],
  };
  it("is no rename: the core skips it, so the step does not stay open for it", () => {
    expect(legacyRenames(preview)).toEqual([]);
    expect(labelWork(preview)).toBe(0);
  });
});
