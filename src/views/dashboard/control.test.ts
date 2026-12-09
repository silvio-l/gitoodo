import { describe, expect, it } from "vitest";

import type { ForgeWrite, RepoModel } from "../../core/types";
import {
  approvalHintKey,
  approvalWait,
  desktopWaitMessage,
  desktopWaitNote,
  filterWrites,
  gatedPulls,
  gateOf,
  itemUrl,
  parsePullKey,
  parsePullNumber,
  pullKey,
  hostWaitTarget,
  hostKnown,
  hostWaitSummary,
  calmPlatforms,
  needsUser,
  pauseReason,
  reasonKey,
  onlyBuildBudget,
  buildCleaningCount,
  statusWaitCount,
  userWaitCount,
  rowMerge,
  runStateOf,
  waitNeedsUser,
  waitMessage,
  waitReasonKey,
  writeRepos,
  emergencyStopLine,
} from "./control";
import { setLanguage, t } from "../../i18n";
import type { DiskReport, DispatcherStatus, HostWaitReasonKind } from "../../core/types";

const counters = (over: Partial<DispatcherStatus> = {}): DispatcherStatus => ({
  usage: { state: "unknown" } as unknown as DispatcherStatus["usage"],
  threshold_percent: 90,
  workers: 0,
  max_workers: 4,
  queued: 0,
  throttled: false,
  locked_until: null,
  ...over,
});

describe("hostWaitSummary (#750)", () => {
  it("keeps a sleeping wait out of the intervention count", () => {
    const status = counters({
      host_waits: 1,
      host_wait_reasons: { sleeping: 1 },
      host_wait_machines: { sleeping: { lab: 1 } },
      host_sleep: { lab: { sleeping: true, waking: true } },
    });
    const summary = hostWaitSummary(status);
    expect(summary?.sleepWaits).toEqual([{ host: "lab", state: "waking" }]);
    expect(needsUser(summary)).toBe(false);
  });

  it("reclassifies an offline wait count once live fleet sleep marks that machine asleep", () => {
    const status = counters({
      host_waits: 2,
      host_wait_reasons: { offline: 2 },
      host_wait_machines: { offline: { lab: 2 } },
      host_wait_offline_causes: { lab: "no_answer" },
      host_sleep: { lab: { sleeping: true, waking: false, wakeable: true } },
    });
    const summary = hostWaitSummary(status);
    expect(summary).toMatchObject({
      offline: 0,
      offlineMachines: [],
      offlineCauses: {},
      sleepWaits: [{ host: "lab", state: "sleeping" }],
    });
    expect(needsUser(summary)).toBe(false);
    expect(summary === null ? -1 : statusWaitCount(summary)).toBe(0);
  });

  it("groups unknown host labels, the largest first", () => {
    const summary = hostWaitSummary(
      counters({
        queued: 120,
        host_waits: 99,
        host_wait_reasons: { unknown_host: 99 },
        unknown_hosts: { studio: 39, lab: 50, nas: 10 },
      }),
    );
    expect(summary?.unknown).toEqual([
      { host: "lab", count: 50 },
      { host: "studio", count: 39 },
      { host: "nas", count: 10 },
    ]);
    expect(summary === null ? 0 : userWaitCount(summary)).toBe(99);
  });

  // The user's screen: host:mac runs on this Mac by now, host:win and host:ubu wait for a
  // Windows and a Linux machine. That is no problem, so the card stays calm.
  it("keeps issues for a system nobody connected out of the user's waits", () => {
    const status = counters({
      queued: 60,
      host_waits: 54,
      host_wait_reasons: { no_platform: 54 },
      missing_platforms: { windows: 12, linux: 42 },
    });
    const summary = hostWaitSummary(status);
    expect(summary?.platforms).toEqual([
      { platform: "linux", count: 42 },
      { platform: "windows", count: 12 },
    ]);
    expect(summary === null ? -1 : userWaitCount(summary)).toBe(0);
    expect(needsUser(summary)).toBe(false);
    expect(pauseReason(status)).toBeNull();
    expect(calmPlatforms(status)?.platforms).toHaveLength(2);
  });

  it("names the platform waits beside a wait the user must end", () => {
    const status = counters({
      queued: 60,
      host_waits: 15,
      host_wait_reasons: { no_platform: 12, unknown_host: 3 },
      unknown_hosts: { studio2: 3 },
      missing_platforms: { windows: 12 },
    });
    const reason = pauseReason(status);
    expect(reason?.kind).toBe("host_wait");
    if (reason?.kind !== "host_wait") return;
    expect(reason.summary.unknown).toEqual([{ host: "studio2", count: 3 }]);
    expect(reason.summary.platforms).toEqual([{ platform: "windows", count: 12 }]);
    expect(userWaitCount(reason.summary)).toBe(3);
    expect(calmPlatforms(status)).toBeNull();
  });

  // #2532: a lasting blockade is the user's, listed per issue on "Asked of me", so the status
  // part does not count it again; a missing system whose labels came back turns the card too.
  it("leaves lasting blockades to the per-issue list and counts escalated calm waits", () => {
    const status = counters({
      queued: 10,
      host_waits: 6,
      host_wait_reasons: { offline: 3, no_platform: 3 },
      host_wait_escalated: { offline: 2, no_platform: 1 },
      missing_platforms: { linux: 3 },
    });
    const summary = hostWaitSummary(status);
    expect(summary).toMatchObject({ offline: 3, escalated: 2, escalatedCalm: 1 });
    if (summary === null) return;
    expect(statusWaitCount(summary)).toBe(1);
    expect(userWaitCount(summary)).toBe(4);
    const calm = hostWaitSummary(
      counters({
        queued: 3,
        host_waits: 3,
        host_wait_reasons: { no_platform: 3 },
        host_wait_escalated: { no_platform: 1 },
        missing_platforms: { linux: 3 },
      }),
    );
    expect(needsUser(calm)).toBe(true);
  });

  it("is null when every wait ends by itself", () => {
    const status = counters({
      queued: 5,
      host_waits: 5,
      host_wait_reasons: { at_capacity: 3, usage_gate: 1, global_limit: 1 },
    });
    expect(hostWaitSummary(status)).toBeNull();
    expect(pauseReason(status)).toBeNull();
  });

  it("counts offline, system and agent waits apart", () => {
    const summary = hostWaitSummary(
      counters({
        queued: 6,
        host_waits: 6,
        host_wait_reasons: { offline: 1, os_mismatch: 2, agent_missing: 3 },
      }),
    );
    expect(summary).toMatchObject({ offline: 1, osMismatch: 2, agentMissing: 3, unknown: [] });
  });

  // #1643: a nearly full machine is its own wait, named, and no "offline" one; a paused machine
  // retries by itself and needs nobody.
  it("counts a full disk apart from offline and names the machines", () => {
    const summary = hostWaitSummary(
      counters({
        queued: 4,
        host_waits: 4,
        host_wait_reasons: { disk_low: 2, offline: 1, machine_paused: 1 },
        host_wait_machines: {
          disk_low: { hpbox: 1, winpc: 2 },
          offline: { ubu: 1 },
          machine_paused: { mini: 1 },
        },
      }),
    );
    expect(summary).toMatchObject({
      offline: 1,
      offlineMachines: ["ubu"],
      diskLow: 2,
      diskMachines: ["winpc", "hpbox"],
    });
    if (summary === null) return;
    expect(statusWaitCount(summary)).toBe(3);
    expect(userWaitCount(summary)).toBe(3);
    expect(onlyBuildBudget(summary)).toBe(false);
    // #1804: a full build budget counts apart from a full disk, with its machine.
    const budget = hostWaitSummary(
      counters({
        queued: 12,
        host_waits: 10,
        host_wait_reasons: { build_budget: 10 },
        host_wait_machines: { build_budget: { macstudio: 10 } },
      }),
    );
    expect(budget).toMatchObject({ diskLow: 0, buildBudget: 10, buildMachines: ["macstudio"] });
    if (budget === null) return;
    expect(statusWaitCount(budget)).toBe(10);
    expect(onlyBuildBudget(budget)).toBe(true);
    expect(
      hostWaitSummary(
        counters({ queued: 1, host_waits: 1, host_wait_reasons: { machine_paused: 1 } }),
      ),
    ).toBeNull();
  });

  it("announces a build that waits only after the clean-up for it ran (#1804)", () => {
    const cleanup = (over: Record<string, unknown>) =>
      counters({
        queued: 4,
        host_waits: 3,
        host_wait_reasons: { build_budget: 3 },
        host_wait_machines: { build_budget: { macstudio: 3 } },
        disk: {
          cleanup: { running: false, done_for: "ok", at: 0, freed_bytes: 0, ...over },
        } as unknown as DiskReport,
      });
    // Owed or running: not the user's yet, Gitoodo frees space first.
    for (const pending of [{ build_held: true }, { build_held: true, running: true }]) {
      expect(hostWaitSummary(cleanup(pending)), JSON.stringify(pending)).toBeNull();
      expect(buildCleaningCount(cleanup(pending))).toBe(3);
    }
    // Ran, and the build still does not fit: now the card.
    const after = cleanup({ build_held: true, build_done: true, at: 100, freed_bytes: 9 });
    expect(hostWaitSummary(after)).toMatchObject({ buildBudget: 3, buildMachines: ["macstudio"] });
    expect(buildCleaningCount(after)).toBe(0);
    // An older dispatcher without the fields: as before.
    expect(hostWaitSummary(cleanup({}))).toMatchObject({ buildBudget: 3 });
    expect(buildCleaningCount(cleanup({}))).toBe(0);
  });

  it("counts an expired login apart, asked per issue, not in the status part (#994, #919)", () => {
    const status = counters({
      queued: 2,
      host_waits: 2,
      host_wait_reasons: { login_expired: 1, usage_gate: 1 },
    });
    const summary = hostWaitSummary(status);
    expect(summary).toMatchObject({ agentMissing: 0, loginExpired: 1 });
    expect(summary === null ? -1 : userWaitCount(summary)).toBe(1);
    expect(summary === null ? -1 : statusWaitCount(summary)).toBe(0);
    expect(waitMessage({ host: "winpc", os: "windows", reason: "login_expired" })).toEqual({
      key: "waitLoginExpired",
      values: { target: "winpc / windows" },
    });
  });

  it("falls back to the total for an older dispatcher only when everything waits", () => {
    expect(hostWaitSummary(counters({ queued: 4, host_waits: 4 }))?.unexplained).toBe(4);
    expect(hostWaitSummary(counters({ queued: 4, host_waits: 1 }))).toBeNull();
  });
});

describe("hostKnown (#750)", () => {
  it("knows this machine by name and alias without case", () => {
    expect(hostKnown({ host: "Mac" }, ["ubu", "mac"])).toBe(true);
    expect(hostKnown({ host: "local" }, [])).toBe(true);
    expect(hostKnown({ host: "win" }, ["ubu", "mac"])).toBe(false);
    expect(hostKnown({ host: "win" }, null)).toBeNull();
  });
});

const repo = (account: string, name: string, url?: string): RepoModel => ({
  account_id: account,
  full_name: name,
  state: "active",
  issues:
    url === undefined
      ? []
      : [
          {
            number: 3,
            title: "t",
            html_url: url,
            labels: [],
            readiness: "ready",
            dependencies: [],
            cycle: false,
            score: 0,
          },
        ],
});

const write = (repoName: string, at: string): ForgeWrite => ({
  v: 1,
  at,
  repo: repoName,
  action: "label",
  reason: "r",
  ok: true,
});

describe("human control", () => {
  it("derives the row merge controls from the gate and forge auto-merge", () => {
    const pull = { number: 7, html_url: "https://f/o/r/pulls/7", auto_merge: false };
    const state = { paused: false, held: ["nas/o/r#7"], vetoed: ["nas/o/r#8"] };
    expect(rowMerge(state, "nas", "o/r", pull)).toEqual({
      key: "nas/o/r#7",
      gate: "held",
      actions: ["release"],
      forgeMerges: false,
    });
    expect(rowMerge(state, "nas", "o/r", { ...pull, number: 8 })).toMatchObject({
      gate: "vetoed",
      actions: ["release"],
    });
    expect(rowMerge(state, "nas", "o/r", { ...pull, number: 9 }).actions).toEqual(["hold", "veto"]);
    const auto = rowMerge(state, "nas", "o/r", { ...pull, number: 9, auto_merge: true });
    expect(auto).toMatchObject({ gate: "open", actions: [], forgeMerges: true });
    expect(rowMerge(state, "nas", "o/r", { ...pull, auto_merge: true }).actions).toEqual([
      "release",
    ]);
  });

  it("builds and parses the pull key of the core", () => {
    expect(pullKey("nas", "o/r", 7)).toBe("nas/o/r#7");
    const repos = [repo("lab/nas", "o/r")];
    expect(parsePullKey("lab/nas/o/r#7", repos)).toEqual({
      key: "lab/nas/o/r#7",
      account: "lab/nas",
      repo: "o/r",
      number: 7,
    });
    expect(parsePullKey("nas/o/r#2", [])).toMatchObject({ account: "nas", repo: "o/r", number: 2 });
    expect(parsePullKey("nas/o/r#x", [])).toBeNull();
    expect(parsePullKey("nas#3", [])).toBeNull();
  });

  it("lists gated pulls sorted and lets a veto win", () => {
    const state = { paused: false, held: ["a/o/z#2", "a/o/a#9"], vetoed: ["a/o/a#1", "bad"] };
    expect(gatedPulls(state, []).map((p) => `${p.gate} ${p.repo}#${String(p.number)}`)).toEqual([
      "vetoed o/a#1",
      "held o/a#9",
      "held o/z#2",
    ]);
    expect(gateOf({ paused: false, held: ["k"], vetoed: ["k"] }, "k")).toBe("vetoed");
    expect(gateOf(state, "a/o/z#2")).toBe("held");
    expect(gateOf(state, "a/o/z#3")).toBe("open");
  });

  it("accepts typed pull numbers and refuses the rest", () => {
    expect(parsePullNumber(" #12 ")).toBe(12);
    expect(parsePullNumber("!4")).toBe(4);
    for (const bad of ["", "0", "-1", "1.5", "12a"]) expect(parsePullNumber(bad)).toBeNull();
  });

  it("filters the activity log by repo and derives item links", () => {
    const log = [write("o/b", "2"), write("o/a", "1"), write("o/b", "0")];
    expect(writeRepos(log)).toEqual(["o/a", "o/b"]);
    expect(filterWrites(log, "o/b").map((r) => r.at)).toEqual(["2", "0"]);
    expect(filterWrites(log, null)).toHaveLength(3);
    const repos = [repo("a", "o/r", "https://h/o/r/issues/3"), repo("a", "o/s")];
    expect(itemUrl(repos, "o/r", 41)).toBe("https://h/o/r/issues/41");
    expect(itemUrl(repos, "o/s", 41)).toBeNull();
    expect(itemUrl(repos, "o/r", null)).toBeNull();
  });

  it("maps every intake reason to a text", () => {
    expect(reasonKey("trusted_author")).toBe("reasonTrusted");
    expect(reasonKey("approved")).toBe("reasonApproved");
    expect(reasonKey("untrusted_author")).toBe("reasonUntrusted");
    expect(reasonKey("follow_up")).toBe("reasonFollowUp");
    expect(reasonKey("backlog")).toBe("reasonBacklog");
    expect(reasonKey("incomplete")).toBe("reasonIncomplete");
    expect(reasonKey(undefined)).toBeNull();
  });

  it("says whose approval an issue waits for and where it is given (#1677)", () => {
    const key = (wait: ReturnType<typeof approvalWait>) => {
      if (wait === null) throw new Error("no approval wait");
      return approvalHintKey(wait);
    };
    expect(approvalWait({ reason: "approved", readiness: "ready" })).toBeNull();
    expect(approvalWait({ readiness: "held" })).toBeNull();
    // Not asked on the issue yet: the sheet approves it at once.
    const named = approvalWait({
      reason: "untrusted_author",
      readiness: "needs-approval",
      author: "mallory",
    });
    expect(named).toEqual({ kind: "author", author: "mallory", deleted: false, asked: false });
    expect(key(named)).toBe("reasonUntrustedHintNamed");
    expect(t("control.reasonUntrustedHintNamed", { author: "mallory" })).toContain("mallory");
    // Asked: answered in the approvals.
    const ghost = approvalWait({
      reason: "untrusted_author",
      readiness: "needs-human",
      author: "Ghost",
    });
    expect(ghost).toMatchObject({ deleted: true, asked: true });
    expect(key(ghost)).toBe("reasonUntrustedHintDeleted");
    // An older core names nobody.
    const anonymous = approvalWait({ reason: "untrusted_author", readiness: "needs-approval" });
    expect(key(anonymous)).toBe("reasonUntrustedHint");
    const followUp = approvalWait({ reason: "follow_up", readiness: "needs-approval" });
    expect(followUp).toMatchObject({ kind: "followUp", deleted: false, asked: false });
    expect(key(followUp)).toBe("reasonFollowUpHint");
  });

  it("names what a host-waiting issue waits for", () => {
    expect(hostWaitTarget({ host: "win", os: "windows" })).toBe("win / windows");
    expect(hostWaitTarget({ os: "linux" })).toBe("linux");
  });

  it("words every wait reason the dispatcher gives and marks the ones only the user ends (#750)", () => {
    const cases: [HostWaitReasonKind, boolean][] = [
      ["unknown_host", true],
      ["no_platform", false],
      ["os_mismatch", true],
      ["test_machine", true],
      ["offline", true],
      ["sleeping", false],
      ["machine_paused", false],
      ["disk_low", true],
      ["build_budget", true],
      ["agent_missing", true],
      ["usage_gate", false],
      ["login_expired", true],
      ["low_memory", false],
      ["at_capacity", false],
      ["host_limit", false],
      ["global_limit", false],
      ["repo_share", false],
    ];
    const texts = new Set<string>();
    for (const [reason, yours] of cases) {
      const key = waitReasonKey(reason);
      expect(key, reason).not.toBeNull();
      if (key === null) continue;
      const text = t(`control.${key}`, { target: "mac", max: 2 });
      expect(text, reason).not.toBe(`control.${key}`);
      texts.add(text);
      expect(waitNeedsUser(reason), reason).toBe(yours);
    }
    expect(texts.size).toBe(cases.length);
    expect(waitReasonKey(undefined)).toBeNull();
    expect(waitNeedsUser(undefined)).toBeNull();
  });

  it("names the machine at its own worker maximum and the number (#967)", () => {
    const message = waitMessage({
      host: "mac",
      reason: "host_limit",
      limit: { host: "studio", max: 2 },
    });
    expect(message).toEqual({ key: "waitHostLimit", values: { target: "studio", max: 2 } });
    if (message === null) return;
    const text = t(`control.${message.key}`, message.values);
    expect(text).toContain("studio");
    expect(text).toContain("2");
    // A file without the number reads like any full machine, never "()".
    expect(waitMessage({ host: "mac", reason: "host_limit" })).toEqual({
      key: "waitAtCapacity",
      values: { target: "mac" },
    });
    expect(waitMessage({ host: "mac", reason: "offline" })?.values).toEqual({ target: "mac" });
    expect(waitMessage({ host: "mac", reason: "sleeping" })).toEqual({
      key: "waitSleeping",
      values: { target: "mac" },
    });
    // The machine itself, not the label, when the dispatcher names it (#1643).
    expect(waitMessage({ os: "windows", reason: "disk_low", held_by: ["hpbox"] })).toEqual({
      key: "waitDiskLow",
      values: { target: "hpbox" },
    });
    // A full build budget names the machine and its own text, not the full disk's (#1804).
    expect(waitMessage({ reason: "build_budget", held_by: ["macstudio"] })).toEqual({
      key: "waitBuildBudget",
      values: { target: "macstudio" },
    });
    // An offline machine with a known cause names the step for it (#2538); one without keeps
    // the general text.
    expect(waitMessage({ reason: "offline", held_by: ["ubu"], cause: "no_answer" })).toEqual({
      key: "waitOfflineAsleep",
      values: { target: "ubu" },
    });
    expect(
      waitMessage({ reason: "offline", held_by: ["ubu"], cause: "satellite_failed" })?.key,
    ).toBe("waitOfflineSatellite");
    expect(waitMessage({ reason: "offline", held_by: ["ubu"], cause: "unknown" })?.key).toBe(
      "waitOffline",
    );
    expect(waitMessage({ reason: "disk_low", held_by: ["ubu"], cause: "no_answer" })?.key).toBe(
      "waitDiskLow",
    );
    expect(waitMessage({ host: "mac" })).toBeNull();
    // The share held for a release due soon names the release and its date (#1850).
    const release = waitMessage({
      reason: "repo_share",
      release: { repo: "silvio/whispaste", title: "v1.5.5", due: "2026-11-23" },
    });
    expect(release?.key).toBe("waitRepoShareRelease");
    expect(release?.values).toMatchObject({ title: "v1.5.5", repo: "silvio/whispaste" });
    expect(release?.values.due).not.toBe("2026-11-23");
    if (release !== null) {
      const text = t(`control.${release.key}`, release.values);
      expect(text).toContain("v1.5.5");
      expect(text).toContain("silvio/whispaste");
      expect(text).toContain(release.values.due ?? "");
    }
    expect(waitMessage({ reason: "repo_share" })?.key).toBe("waitRepoShare");
    // A repository of a higher weight takes the slot (#2363): the text names it.
    const favored = waitMessage({ reason: "repo_share", favored: "owner/app" });
    expect(favored).toEqual({
      key: "waitRepoShareFavored",
      values: { target: "", repo: "owner/app" },
    });
    if (favored !== null) {
      expect(t(`control.${favored.key}`, favored.values)).toContain("owner/app");
    }
    // A release behind its date is the stronger reason and wins.
    expect(
      waitMessage({
        reason: "repo_share",
        favored: "owner/app",
        release: { repo: "owner/web", title: "v2.0", due: "2026-11-23" },
      })?.key,
    ).toBe("waitRepoShareRelease");
    expect(waitMessage({ reason: "tool_missing", tools: ["labctl", "gh"] })).toEqual({
      key: "waitToolMissing",
      values: { target: "", tools: "labctl, gh" },
    });
  });
});

describe("desktopWaitMessage (#986, #995)", () => {
  it("names the desktop, this computer and a person at the desktop", () => {
    const remote = desktopWaitMessage({ target: "winpc", reason: "busy" });
    expect(remote).toEqual({ key: "waitDesktop", values: { target: "winpc" } });
    expect(t(`control.${remote.key}`, remote.values)).toContain("winpc");
    expect(desktopWaitMessage({ target: "local", reason: "busy" })).toEqual({
      key: "waitDesktopHere",
      values: { target: "local" },
    });
    expect(desktopWaitMessage({ target: "winpc", reason: "person" }).key).toBe("waitDesktopPerson");
    expect(desktopWaitMessage({ target: "local", reason: "person" }).key).toBe(
      "waitDesktopPersonHere",
    );
  });

  it("names a missing permission calmly, here and on a worker machine (#1451)", () => {
    const remote = desktopWaitMessage({ target: "mini", reason: "permission" });
    expect(remote.key).toBe("waitDesktopPermission");
    expect(t(`control.${remote.key}`, remote.values)).toContain("mini");
    expect(desktopWaitMessage({ target: "", reason: "permission" }).key).toBe(
      "waitDesktopPermissionHere",
    );
  });
});

describe("desktopWaitNote", () => {
  it("says so only when no other machine can take the desktop tests", () => {
    expect(desktopWaitNote({})).toBeNull();
    expect(desktopWaitNote({ no_other: false })).toBeNull();
    expect(desktopWaitNote({ no_other: true })).toBe("waitDesktopNoOther");
    expect(t("control.waitDesktopNoOther").toLowerCase()).toContain("desktop");
    expect(t("control.desktopMoved", { target: "laptop" })).toContain("laptop");
  });
});

describe("runStateOf (#735, #740)", () => {
  it("is paused when the switch is off, offline when the dispatcher does not answer", () => {
    const run = (
      paused: boolean,
      dispatcher: "running" | "offline" | "unsupported" | null,
      modelError = false,
    ) => runStateOf({ paused, dispatcher, modelError });
    expect(run(true, "offline")).toBe("paused");
    expect(run(false, "offline")).toBe("offline");
    expect(run(false, "running", true)).toBe("offline");
    expect(run(false, "running")).toBe("running");
    // No socket on this platform, or no answer yet: nothing says it is down.
    expect(run(false, "unsupported")).toBe("running");
    expect(run(false, null)).toBe("running");
  });
});

describe("pauseReason (#735, #771)", () => {
  const status = (over: Partial<DispatcherStatus> = {}): DispatcherStatus => ({
    usage: { state: "unknown" } as unknown as DispatcherStatus["usage"],
    threshold_percent: 90,
    throttled: false,
    locked_until: null,
    workers: 0,
    max_workers: 2,
    queued: 0,
    ...over,
  });

  it("names nothing while work can start", () => {
    expect(pauseReason(null)).toBeNull();
    expect(pauseReason(status({ disk_low: false }))).toBeNull();
  });

  it("a low disk comes first: nothing starts here until space is free", () => {
    expect(
      pauseReason(status({ disk_low: true, queued: 2, host_waits: 2, throttled: true })),
    ).toEqual({ kind: "disk_low" });
  });

  it("this computer's failed start holds new work back until a retry works (#982)", () => {
    const fault = {
      host: "studio",
      local: true,
      kind: "agent_missing" as const,
      reason: "claude was not found",
      since: 1_800_000_000,
      failures: 1,
      retry_at: 1_800_000_060,
    };
    expect(pauseReason(status({ machine_faults: [fault], throttled: true }))).toEqual({
      kind: "machine_fault",
      fault: "agent_missing",
    });
    // A worker machine's fault is the status page's, not this card's.
    expect(pauseReason(status({ machine_faults: [{ ...fault, local: false }] }))).toBeNull();
  });

  it("without a low disk the usage limit still shows", () => {
    expect(pauseReason(status({ locked_until: 1_800_000_000 }))).toEqual({
      kind: "usage_limit",
      until: 1_800_000_000_000,
    });
  });
});

// After an hour without a matching machine the dispatcher removes the label (#2520, #2530): the
// calm line says so in every language, so nobody wonders why the label is gone.
describe("waitNoPlatform", () => {
  const HOUR_WORD = {
    de: "Stunde",
    en: "hour",
    es: "hora",
    ar: "ساعة",
    "zh-Hans": "小时",
    hi: "घंटे",
  } as const;

  it("names removing the host: or os: label after an hour", () => {
    try {
      for (const [lang, word] of Object.entries(HOUR_WORD)) {
        setLanguage(lang as keyof typeof HOUR_WORD);
        const text = t("control.waitNoPlatform", { target: "os:windows" });
        expect(text, lang).toContain(word);
        expect(text, lang).toContain("host:");
        expect(text, lang).toContain("os:");
        expect(text, lang).toContain("Gitoodo");
      }
    } finally {
      setLanguage("de");
    }
  });
});

describe("emergencyStopLine (#2997)", () => {
  it("says in every language which program Gitoodo ended and how much space is free", () => {
    try {
      for (const lang of ["de", "en", "zh-Hans", "hi", "es", "ar"] as const) {
        setLanguage(lang);
        const freed = emergencyStopLine({ program: "vite", freed: 65_000_000_000 });
        expect(freed, lang).toContain("vite");
        expect(freed, lang).toContain("Gitoodo");
        expect(freed, lang).not.toContain("{");
        expect(freed, lang).toMatch(/65/);
        const plain = emergencyStopLine({ program: "vite", freed: 0 });
        expect(plain, lang).toContain("vite");
        expect(plain, lang).not.toMatch(/65|\{/);
      }
      setLanguage("de");
      expect(
        emergencyStopLine({ program: "vite", freed: 65_000_000_000 }).replace(/\s/g, " "),
      ).toBe("Gitoodo hat „vite“ aus diesem Lauf beendet (zu viel Speicher belegt), 65 GB frei.");
    } finally {
      setLanguage("de");
    }
  });
});
