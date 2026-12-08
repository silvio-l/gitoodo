import { afterEach, beforeEach, describe, expect, it } from "vitest";

import type {
  DispatcherStatus,
  DispatcherStatusReply,
  DispatcherWorker,
  IssueModel,
  PullStatus,
  ReleaseItem,
  RepoModel,
  StepStatus,
} from "../../core/types";
import { setLanguage, t } from "../../i18n";
import { releaseBackground, releaseItemStatus, repoQueuePositions } from "./releaseActivity";

const NOW = Date.parse("2026-11-27T11:00:00Z");

function makeStatus(overrides: Partial<DispatcherStatus> = {}): DispatcherStatus {
  return {
    usage: {
      five_hour: null,
      seven_day: null,
      models: {},
      updated_at: null,
      stale: false,
      source: null,
    },
    threshold_percent: 90,
    throttled: false,
    locked_until: null,
    workers: 1,
    max_workers: 4,
    queued: 2,
    places: [{ name: "macstudio", local: true, online: true, running: 1, places: 4 }],
    ...overrides,
  };
}

function runningReply(overrides: Partial<DispatcherStatus> = {}): DispatcherStatusReply {
  return { state: "running", status: makeStatus(overrides) };
}

function makeIssue(overrides: Partial<IssueModel> = {}): IssueModel {
  return {
    number: 2302,
    title: "ChatGPT integration",
    html_url: "https://example.test/o/whispaste/issues/2302",
    labels: [],
    readiness: "ready",
    dependencies: [],
    cycle: false,
    score: 100,
    ...overrides,
  };
}

function makeItem(overrides: Partial<ReleaseItem> = {}): ReleaseItem {
  return {
    number: 2302,
    title: "ChatGPT integration",
    html_url: "https://example.test/o/whispaste/issues/2302",
    state: "open",
    reason: "milestone",
    ...overrides,
  };
}

beforeEach(() => {
  setLanguage("de");
});

afterEach(() => {
  setLanguage("en");
});

describe("releaseBackground", () => {
  it("returns null outside orchestrator mode or without any status", () => {
    expect(
      releaseBackground({
        orchestrator: false,
        dispatcher: runningReply(),
        workers: [],
        repoStates: new Map(),
        halted: false,
        triage: null,
        pass: null,
        now: NOW,
      }),
    ).toBeNull();
    expect(
      releaseBackground({
        orchestrator: true,
        dispatcher: null,
        workers: [],
        repoStates: new Map(),
        halted: false,
        triage: null,
        pass: null,
        now: NOW,
      }),
    ).toBeNull();
  });

  it("shows capacity, machines, active vs winding-down workers, usage gates, triage and resolver", () => {
    const workers: DispatcherWorker[] = [
      {
        issue: "acc/silvio/whispaste#2288",
        worker: "w1",
        host: "local",
        restarts: 0,
        agent: "claude_code",
      },
      {
        issue: "acc/silvio/gitoodo#2412",
        worker: "w2",
        host: "hpbox",
        restarts: 0,
        agent: "codex",
      },
    ];
    const triage: StepStatus = {
      on: true,
      last_issue: null,
      last_at: null,
      waiting: 1,
      fault: null,
      current: "acc/silvio/whispaste#2321",
      triage: {
        resets_at: Math.floor(NOW / 1000) + 3600,
        repos: [
          {
            repo: "acc/silvio/whispaste",
            used: 3,
            exhausted: false,
            waiting: 1,
            waiting_since: Math.floor(NOW / 1000) - 30,
          },
        ],
      },
    };
    const bg = releaseBackground({
      orchestrator: true,
      dispatcher: runningReply({
        workers: 2,
        max_workers: 4,
        throttled: true,
        queued: 3,
        places: [
          { name: "macstudio", local: true, online: true, running: 1, places: 2 },
          { name: "hpbox", online: false, running: 1, places: 2 },
        ],
        providers: [
          {
            agent: "claude_code",
            ready: true,
            blocked: true,
            locked_until: Math.floor(NOW / 1000) + 1800,
            wait: { kind: "limit", window: "five_hour", until: Math.floor(NOW / 1000) + 1800 },
            usage: {
              five_hour: { percent: 100, resets_at: Math.floor(NOW / 1000) + 1800 },
              seven_day: null,
              models: {},
              updated_at: Math.floor(NOW / 1000),
              stale: false,
              source: "oauth",
            },
          },
        ],
        resolver: {
          on: true,
          last_issue: null,
          last_at: null,
          waiting: 0,
          fault: null,
          current: "acc/silvio/whispaste#2302",
          current_host: "macstudio",
        },
      }),
      workers,
      repoStates: new Map([
        ["acc/silvio/whispaste", "active"],
        ["acc/silvio/gitoodo", "paused"],
      ]),
      halted: false,
      triage,
      pass: { running: true, read: 2, planned: 5 },
      now: NOW,
    });
    expect(bg).not.toBeNull();
    expect(bg?.headline).toContain("Worker: 1 von 2");
    expect(bg?.headline).toContain("1 frei");
    expect(bg?.machines).toHaveLength(2);
    expect(bg?.machines[1]?.tone).toBe("waiting");
    expect(bg?.items.find((i) => i.id === "workers-active")?.text).toContain("whispaste #2288");
    expect(bg?.items.find((i) => i.id === "workers-winding-down")?.text).toContain(
      "gitoodo #2412 (hpbox)",
    );
    expect(bg?.items.find((i) => i.id === "usage-gate")?.text).toContain("5-Stunden-Limit");
    expect(bg?.items.find((i) => i.id === "resolver")?.text).toContain("whispaste #2302");
    expect(bg?.items.find((i) => i.id === "triage")?.text).toContain("Triage:");
    expect(bg?.items.find((i) => i.id === "classifier-poll")?.text).toContain("2/5");
    expect(bg?.needsStatus).toBe(true);

    const fullBg = releaseBackground({
      orchestrator: true,
      dispatcher: runningReply({
        workers: 2,
        max_workers: 2,
        places: [{ name: "macstudio", local: true, online: true, running: 2, places: 2 }],
      }),
      workers,
      repoStates: new Map(),
      halted: false,
      triage: null,
      pass: null,
      now: NOW,
    });
    expect(fullBg?.headline).toContain(t("workerBar.full"));
  });

  it("reports global halt and offline dispatcher clearly", () => {
    const haltedBg = releaseBackground({
      orchestrator: true,
      dispatcher: runningReply({ workers: 1 }),
      workers: [],
      repoStates: new Map(),
      halted: true,
      triage: null,
      pass: null,
      now: NOW,
    });
    expect(haltedBg?.headline).toContain("angehalten");
    expect(haltedBg?.tone).toBe("waiting");

    const offlineBg = releaseBackground({
      orchestrator: true,
      dispatcher: { state: "offline", status: null },
      workers: [],
      repoStates: new Map(),
      halted: false,
      triage: null,
      pass: null,
      now: NOW,
    });
    expect(offlineBg?.headline).toContain("Dispatcher läuft nicht");
    expect(offlineBg?.needsStatus).toBe(true);
  });
});

describe("releaseItemStatus", () => {
  const base = {
    item: makeItem(),
    issue: makeIssue(),
    worker: undefined,
    pull: undefined,
    mergeGate: undefined,
    repoState: "active" as const,
    repoFocusTitle: "1.5.6",
    hasShownBlockers: false,
    queuePosition: 1,
    dispatcher: runningReply(),
    halted: false,
    triage: null,
    repoScope: { account: "acc", repo: "silvio/whispaste" },
    now: NOW,
  };

  it("explains a live running worker, including desktop wait and usage pause", () => {
    const active = releaseItemStatus({
      ...base,
      item: makeItem({ state: "in-progress" }),
      issue: makeIssue({ readiness: "in-progress" }),
      worker: {
        issue: "acc/silvio/whispaste#2302",
        worker: "w1",
        host: "local",
        restarts: 0,
        agent: "claude_code",
        started_at: Math.floor(NOW / 1000) - 600,
      },
    });
    expect(active?.tone).toBe("active");
    expect(active?.text).toContain("Claude Code läuft hier");
    expect(active?.text).toContain("10");

    const desktopWait = releaseItemStatus({
      ...base,
      item: makeItem({ state: "in-progress" }),
      issue: makeIssue({
        readiness: "in-progress",
        desktop_wait: {
          target: "local",
          reason: "busy",
          holder: "gitoodo #2412",
          since: 1,
          updated: 1,
        },
      }),
      worker: {
        issue: "acc/silvio/whispaste#2302",
        worker: "w1",
        host: "local",
        restarts: 0,
      },
    });
    expect(desktopWait?.text).toContain("Desktop dieses Computers");
    expect(desktopWait?.title).toContain("gitoodo #2412");
  });

  it("explains in-review pull request checks and merge gates", () => {
    const pull: PullStatus = {
      number: 2319,
      title: "Fix",
      html_url: "u",
      linked_issues: [2302],
      checks: "failure",
      mergeable: "yes",
    };
    const failing = releaseItemStatus({
      ...base,
      item: makeItem({ state: "in-progress" }),
      issue: makeIssue({
        readiness: "in-review",
        pull: { number: 2319, html_url: "u", auto_merge: false },
      }),
      pull,
    });
    expect(failing?.tone).toBe("danger");
    expect(failing?.text).toContain("PR #2319");
    expect(failing?.text).toContain("Checks fehlgeschlagen");

    const held = releaseItemStatus({
      ...base,
      item: makeItem({ state: "in-progress" }),
      issue: makeIssue({
        readiness: "in-review",
        pull: { number: 2319, html_url: "u", auto_merge: false },
      }),
      pull: { ...pull, checks: "success" },
      mergeGate: "held",
    });
    expect(held?.tone).toBe("waiting");
    expect(held?.text).toContain("Angehalten");
  });

  it("explains triage waits, approval waits, stalled/resolver, overlap waits and host waits", () => {
    const triaging = releaseItemStatus({
      ...base,
      issue: makeIssue({ readiness: "ready", triage_waiting: 0 }),
    });
    expect(triaging?.tone).toBe("triage");
    expect(triaging?.text).toContain("Wartet auf Triage");

    const approval = releaseItemStatus({
      ...base,
      issue: makeIssue({ readiness: "needs-approval", reason: "follow_up" }),
    });
    expect(approval?.tone).toBe("waiting");
    expect(approval?.text).toContain("Vorschlag eines Workers");

    const stalled = releaseItemStatus({
      ...base,
      issue: makeIssue({
        readiness: "stalled",
        stall: { cause: "checks_failing", at: 1, transient: false },
      }),
    });
    expect(stalled?.tone).toBe("waiting");
    expect(stalled?.text).toContain("Hängt");

    const resolving = releaseItemStatus({
      ...base,
      issue: makeIssue({
        readiness: "stalled",
        stall: { cause: "checks_failing", at: 1, transient: false },
        resolver: { state: "queued", since: 1 },
      }),
    });
    expect(resolving?.tone).toBe("resolver");

    const overlap = releaseItemStatus({
      ...base,
      issue: makeIssue({
        readiness: "ready",
        overlap_wait: { since: 1, other: 2288, files: ["src/auth.rs", "src/ui.tsx"] },
      }),
    });
    expect(overlap?.tone).toBe("muted");
    expect(overlap?.text).toContain("#2288");
    expect(overlap?.text).toContain("src/auth.rs");

    const hostWait = releaseItemStatus({
      ...base,
      issue: makeIssue({
        readiness: "ready",
        host_wait: { since: 1, reason: "build_budget", held_by: ["macstudio"] },
      }),
    });
    expect(hostWait?.tone).toBe("waiting");
    expect(hostWait?.text).toContain("macstudio");
  });

  it("explains full slots, usage limits, paused repos and ready queue positions", () => {
    const fullSlots = releaseItemStatus({
      ...base,
      queuePosition: 2,
      dispatcher: runningReply({
        workers: 2,
        max_workers: 2,
        places: [{ name: "macstudio", local: true, online: true, running: 2, places: 2 }],
      }),
    });
    expect(fullSlots?.text).toContain("Platz 2");
    expect(fullSlots?.text).toContain("2/2");

    const readyNext = releaseItemStatus({
      ...base,
      queuePosition: 1,
      dispatcher: runningReply({
        workers: 1,
        max_workers: 4,
        places: [{ name: "macstudio", local: true, online: true, running: 1, places: 4 }],
      }),
    });
    expect(readyNext?.text).toContain("Bereit");

    const pausedRepo = releaseItemStatus({ ...base, repoState: "paused" });
    expect(pausedRepo?.text).toContain("pausiert");

    // Do not duplicate when dependency blockers are already shown under the title.
    const alreadyBlocked = releaseItemStatus({
      ...base,
      issue: makeIssue({ readiness: "blocked", dependencies: ["silvio/whispaste#2288"] }),
      hasShownBlockers: true,
    });
    expect(alreadyBlocked).toBeNull();
  });

  it("computes per-repo worker queue positions in dispatcher order", () => {
    const repos: RepoModel[] = [
      {
        account_id: "acc",
        full_name: "silvio/whispaste",
        state: "active",
        issues: [
          makeIssue({ number: 10, score: 50 }),
          makeIssue({ number: 11, score: 200 }),
          makeIssue({ number: 12, score: 100, triage_waiting: 0 }),
          makeIssue({ number: 13, score: 500, outside_focus: true }),
        ],
      },
    ];
    const positions = repoQueuePositions(repos);
    expect(positions.get("acc/silvio/whispaste#11")).toBe(1);
    expect(positions.get("acc/silvio/whispaste#10")).toBe(2);
    expect(positions.has("acc/silvio/whispaste#12")).toBe(false);
    expect(positions.has("acc/silvio/whispaste#13")).toBe(false);
  });
});
