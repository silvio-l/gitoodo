// What "Asked of me" offers for issues only the user can move on (#919): the reason of each
// stall, the recommended way out, and the questions of machine waits with their actions.

import { describe, expect, it } from "vitest";
import type { HostWait, IssueModel, RepoModel, Stall, StallCause } from "../../core/types";
import { setLanguage, t } from "../../i18n";
import { activityOf, deriveActivity, emptyTrack, repoNeeds } from "../sidebar/repoActivity";
import { say } from "./needActions";
import {
  hostQuestion,
  issueOf,
  loginHere,
  retryAllOf,
  retryWhy,
  solveState,
  resolverDone,
  resolverReason,
  stallAction,
  stallReason,
  stallWays,
  TRUST_PROMPT_FIXED,
  type HostQuestion,
} from "./needsModel";

const stall = (cause: StallCause, extra: Partial<Stall> = {}): Stall => ({
  cause,
  at: 1_794_900_000,
  transient: cause === "lease_refused" || cause === "base_moving",
  ...extra,
});

const waiting = (wait: HostWait, labels: readonly string[] = ["ready"]): IssueModel =>
  ({ number: 7, title: "T", readiness: "ready", labels, host_wait: wait }) as unknown as IssueModel;

describe("stalled issues (#919)", () => {
  it("say why in a few words, for each cause and without a record", () => {
    expect(stallReason(stall("hung"))).toEqual({ key: "needs.stallHung" });
    expect(stallReason(stall("no_result"))).toEqual({ key: "needs.stallNoResult" });
    expect(stallReason(stall("no_result", { runs: 3 }))).toEqual({
      plural: "needs.stallNoResultRuns",
      count: 3,
    });
    // A run without a result says why where the record knows it (improvement 5).
    expect(stallReason(stall("no_result", { runs: 1, reason: "delivery_refused" }))).toEqual({
      key: "needs.stallDeliveryRefused",
    });
    expect(stallReason(stall("no_result", { reason: "wait_killed" }))).toEqual({
      key: "needs.stallWaitKilled",
    });
    expect(stallReason(stall("no_result", { reason: "asked_in_text" }))).toEqual({
      key: "needs.stallAskedInText",
    });
    expect(stallReason(stall("checks_failing"))).toEqual({ key: "needs.stallChecks" });
    expect(stallReason(stall("merge_failed"))).toEqual({ key: "needs.stallMerge" });
    expect(stallReason(stall("lease_refused"))).toEqual({ key: "needs.stallLease" });
    expect(stallReason(stall("trust_prompt"))).toEqual({ key: "needs.stallTrust" });
    expect(stallReason(stall("login_prompt"))).toEqual({ key: "needs.stallLogin" });
    expect(stallReason(stall("conflict"))).toEqual({ key: "needs.stallConflict" });
    expect(stallReason(stall("update_failed"))).toEqual({ key: "needs.stallUpdate" });
    expect(stallReason(stall("base_moving"))).toEqual({ key: "needs.stallBaseMoving" });
    expect(stallReason(stall("checks_missing"))).toEqual({ key: "needs.stallChecksMissing" });
    expect(stallReason(stall("checks_missing", { checks: [] }))).toEqual({
      key: "needs.stallChecksMissing",
    });
    setLanguage("en");
    const named = stallReason(stall("checks_missing", { checks: ["gate/nas", "ci"] }));
    expect(named).toEqual({
      key: "needs.stallChecksMissingNamed",
      values: { checks: "gate/nas and ci" },
    });
    expect("key" in named && t(named.key, named.values)).toBe(
      "A required check (gate/nas and ci) was never reported for this state",
    );
    expect(stallReason(undefined)).toEqual({ key: "needs.stallUnknown" });
    // Recorded afterwards for an issue stuck before the records: said the same general way.
    expect(stallReason(stall("unknown"))).toEqual({ key: "needs.stallUnknown" });
  });

  it("say only why, never a way out of their own beside the offered ones", () => {
    // A reason that told the person to resolve it in the pull request contradicted the
    // recommended "Solve with an agent" (and there may be no pull request at all).
    setLanguage("en");
    for (const key of ["needs.stallConflict", "needs.stallUpdate"] as const) {
      expect(t(key)).not.toMatch(/pull request/i);
    }
    setLanguage("de");
    expect(t("needs.stallConflict")).toBe("Konflikt mit dem Basis-Branch");
  });

  it("offer per cause only what can go differently, the recommended way first", () => {
    const built = new Date(TRUST_PROMPT_FIXED + 86_400_000);
    // Causes that repeat: another run only spends tokens, so no retry; solving comes first.
    for (const cause of [
      "hung",
      "no_result",
      "checks_failing",
      "merge_failed",
      "conflict",
      "update_failed",
      "checks_missing",
    ] as const) {
      expect(stallWays(stall(cause), built), cause).toEqual({
        ways: ["solve", "open", "pause"],
        retry: null,
      });
    }
    expect(stallWays(undefined, built)).toEqual({ ways: ["solve", "open", "pause"], retry: null });
    // Passing causes: trying again first, and why.
    for (const cause of ["lease_refused", "base_moving"] as const) {
      expect(stallWays(stall(cause), built), cause).toEqual({
        ways: ["retry", "solve", "open", "pause"],
        retry: "passing",
      });
    }
    // A sign-in the person makes first.
    expect(stallWays(stall("login_prompt"), built).retry).toBe("signed_in");
    // An old record of a hang says `transient`; the cause decides, not the flag.
    expect(stallWays(stall("hung", { transient: true }), built).retry).toBeNull();
  });

  it("offer trying again for a waiting confirmation only when an update since fixed it", () => {
    const before = TRUST_PROMPT_FIXED / 1000 - 3600;
    const after = TRUST_PROMPT_FIXED / 1000 + 3600;
    const newer = new Date(TRUST_PROMPT_FIXED + 86_400_000);
    const older = new Date(TRUST_PROMPT_FIXED - 60_000);
    expect(retryWhy(stall("trust_prompt", { at: before }), newer)).toBe("fixed");
    // The app is older than the fix: it would wait again.
    expect(retryWhy(stall("trust_prompt", { at: before }), older)).toBeNull();
    // It stalled with the fix in place: something else holds it.
    expect(retryWhy(stall("trust_prompt", { at: after }), newer)).toBeNull();
    expect(retryWhy(stall("trust_prompt", { at: before }), null)).toBeNull();
    expect(stallWays(stall("trust_prompt", { at: before }), newer).ways[0]).toBe("retry");
    expect(stallWays(stall("trust_prompt", { at: after }), newer).ways[0]).toBe("solve");
  });

  it("try all again only the stalls with a reason to", () => {
    const built = new Date(TRUST_PROMPT_FIXED + 86_400_000);
    const rows = [
      { ref: 1, stall: stall("lease_refused") },
      { ref: 2, stall: stall("checks_failing") },
      { ref: 3, stall: undefined },
      { ref: 4, stall: stall("base_moving") },
    ];
    expect(retryAllOf(rows, built)).toEqual([1, 4]);
    expect(retryAllOf([{ ref: 2, stall: stall("hung") }], built)).toEqual([]);
  });

  it("know whether the person works on the issue or worked on it since it stalled", () => {
    const at = stall("checks_failing");
    const ms = at.at * 1000;
    expect(solveState(at, [], null)).toBe("none");
    expect(solveState(at, [{ ended: false, started_at: ms + 1 }], null)).toBe("running");
    expect(solveState(at, [{ ended: true, started_at: ms + 1 }], null)).toBe("worked");
    // The session was closed: its start, remembered on this machine, still counts.
    expect(solveState(at, [], ms + 1000)).toBe("worked");
    // A session before this stall does not: the issue stalled again after it.
    expect(solveState(at, [], ms - 1000)).toBe("none");
    // While a session runs nothing is offered; after it, handing back comes first.
    expect(stallWays(at, null, "running").ways).toEqual([]);
    expect(stallWays(at, null, "worked").ways).toEqual(["hand_back", "solve", "open", "pause"]);
  });

  it("leave a stuck issue to the resolver while its attempt waits or runs", () => {
    const at = stall("checks_failing");
    const queued = { state: "queued", since: at.at } as const;
    const running = { state: "running", since: at.at, agent: "codex" } as const;
    expect(solveState(at, [], null, queued)).toBe("resolver");
    expect(solveState(at, [], null, running)).toBe("resolver");
    // The person's own session wins: they are on it themselves.
    expect(solveState(at, [{ ended: false, started_at: 1 }], null, running)).toBe("running");
    // Nothing to do while the resolver works: no ways out, no "Try again".
    expect(stallWays(at, null, "resolver")).toEqual({ ways: [], retry: null });
    setLanguage("en");
    const say = (text: ReturnType<typeof resolverReason>) =>
      "key" in text ? t(text.key, text.values) : "";
    expect(say(resolverReason(running, "the checks failed"))).toBe(
      "The resolver is on it with Codex – the checks failed",
    );
    expect(say(resolverReason(queued, "the checks failed"))).toBe(
      "The resolver takes it next – the checks failed",
    );
    // A stall from before (the backlog) waits for a free slot, not "next".
    const backlog = { ...queued, backlog: true } as const;
    expect(solveState(at, [], null, backlog)).toBe("resolver");
    expect(say(resolverReason(backlog, "the checks failed"))).toBe(
      "The resolver takes it as soon as a slot is free – the checks failed",
    );
    // Its last run stopped at the usage limit: it waits calmly for usage, with the reset when known.
    const usage = { ...backlog, usage: {} } as const;
    expect(say(resolverReason(usage, "the checks failed"))).toBe(
      "The resolver waits for usage to free up – the checks failed",
    );
    const now = Date.UTC(2026, 10, 20, 9);
    const until = { ...backlog, usage: { until: now / 1000 + 4 * 86_400 } } as const;
    expect(say(resolverReason(until, "the checks failed", now))).toMatch(
      /^The resolver waits for usage until \S+.* – the checks failed$/,
    );
    // A reset an older worker machine left without a zone was read in the main host's time: the
    // status names it (#1539).
    const hostTime = { ...backlog, usage: { until: now / 1000 + 3600, host_time: true } } as const;
    const keyOf = (text: ReturnType<typeof resolverReason>) => ("key" in text ? text.key : "");
    expect(keyOf(resolverReason(hostTime, "the checks failed", now))).toBe(
      "needs.resolverUsageUntilHostTime",
    );
    expect(keyOf(resolverReason(until, "the checks failed", now))).toBe("needs.resolverUsageUntil");
    // A run whose agent is not recorded still works on it, never "as soon as a slot is free".
    const unnamed = { state: "running", since: at.at } as const;
    expect(say(resolverReason(unnamed, "the checks failed"))).toBe(
      "The resolver is on it – the checks failed",
    );
  });

  it("the issue's resolver line says what it solved and when (#1493)", () => {
    setLanguage("de");
    const say = (text: ReturnType<typeof resolverDone>) =>
      "key" in text ? t(text.key, text.values) : "";
    const cause = say(stallReason({ cause: "conflict" }));
    expect(say(resolverDone({ cause: "conflict", at: 1 }, cause, "09:48"))).toBe(
      "Gelöst: Konflikt mit dem Basis-Branch · 09:48",
    );
    expect(say(resolverDone({ cause: "conflict", at: 1, requeued: true }, cause, "09:48"))).toBe(
      "Hindernis war weg: Konflikt mit dem Basis-Branch · 09:48",
    );
    setLanguage("en");
  });

  it("each way out is one label change in the core, or none", () => {
    expect(stallAction("retry")).toEqual({ kind: "retry" });
    expect(stallAction("hand_back")).toEqual({ kind: "retry" });
    expect(stallAction("pause")).toEqual({ kind: "put_back" });
    expect(stallAction("open")).toBeNull();
    expect(stallAction("solve")).toBeNull();
  });
});

describe("machine waits only a person can resolve (#919)", () => {
  const ids = (q: HostQuestion | null) => q?.ways.map((w) => w.id);

  it("an unknown host: its label goes first, then each fitting machine, its setup and the rest", () => {
    const q = hostQuestion(
      waiting(
        {
          since: 1,
          reason: "unknown_host",
          host: "lab",
          machines: ["Mac mini", "Studio", "Laptop", "Spare"],
        },
        ["ready", "host:lab"],
      ),
    );
    expect(q?.kind).toBe("unknown_host");
    expect(q?.why).toEqual({ key: "needs.whyUnknownHost", values: { host: "lab" } });
    expect(ids(q)).toEqual([
      "remove:host:lab",
      "use_host:Mac mini",
      "use_host:Studio",
      "use_host:Laptop",
      "setup",
      "open",
      "solve",
      "put_back",
    ]);
    expect(q?.ways[0]).toMatchObject({
      label: { key: "needs.removeLabel", values: { label: "host:lab" } },
      why: { key: "needs.removeHostWhy" },
      does: { kind: "labels", action: { kind: "remove_label", label: "host:lab" } },
    });
    expect(q?.ways[1]).toMatchObject({
      label: { key: "needs.runOn", values: { name: "Mac mini" } },
      why: { key: "needs.useHostWhy", values: { label: "host:Mac mini" } },
      does: { kind: "labels", action: { kind: "use_host", name: "Mac mini" } },
    });
    expect(q?.ways[4]?.does).toEqual({ kind: "setup", name: "lab" });
    expect(q?.ways.at(-1)?.does).toEqual({ kind: "labels", action: { kind: "put_back" } });
  });

  it("a wrong system: set up such a machine first, then each machine label by name", () => {
    const q = hostQuestion(
      waiting({ since: 1, reason: "os_mismatch", host: "mini", os: "windows" }, [
        "ready",
        "host:mini",
        "os:windows",
      ]),
    );
    expect(q?.kind).toBe("os_mismatch");
    expect(q?.why).toEqual({ key: "needs.whyOs", values: { host: "mini", system: "Windows" } });
    expect(ids(q)).toEqual([
      "setup",
      "remove:os:windows",
      "remove:host:mini",
      "any_machine",
      "open",
      "solve",
      "put_back",
    ]);
    expect(q?.ways[0]?.does).toEqual({ kind: "setup", os: "windows" });
    expect(q?.ways[1]?.why).toEqual({
      key: "needs.anyMachineWarning",
      values: { system: "Windows" },
    });
    expect(q?.ways[2]?.why).toEqual({
      key: "needs.removeHostOsWhy",
      values: { system: "Windows" },
    });
    // With only the `os:` label, removing it is all "any machine" would do.
    const plain = hostQuestion(
      waiting({ since: 1, reason: "os_mismatch", os: "windows" }, ["ready", "os:windows"]),
    );
    expect(ids(plain)).toEqual(["setup", "remove:os:windows", "open", "solve", "put_back"]);
  });

  it("an expired login: another machine first when one fits, else signing in again", () => {
    const login = { host: "Mac mini", local: false, agent: "codex" as const };
    const elsewhere = hostQuestion(
      waiting({ since: 1, reason: "login_expired", login, machines: ["Studio"] }),
    );
    expect(elsewhere?.why).toEqual({
      key: "needs.whyLogin",
      values: { host: "Mac mini", agent: "Codex" },
    });
    expect(ids(elsewhere)).toEqual([
      "any_host",
      "login",
      "recheck_login",
      "open",
      "solve",
      "put_back",
    ]);
    const alone = hostQuestion(waiting({ since: 1, reason: "login_expired", login }));
    expect(ids(alone)?.[0]).toBe("login");
    expect(alone?.ways[0]?.does).toEqual({
      kind: "login",
      host: "Mac mini",
      local: false,
      agent: "codex",
      command: "codex login",
    });
    expect(alone?.ways[1]?.does).toEqual({ kind: "recheck_login", agent: "codex" });
    // Expired here: an agent session on this machine would hit the same sign-in.
    const here = hostQuestion(
      waiting({ since: 1, reason: "login_expired", login: { ...login, local: true } }),
    );
    expect(ids(here)).toEqual(["login", "recheck_login", "open", "put_back"]);
  });

  it("signs in here only on this machine for the agent the app can start", () => {
    expect(loginHere({ local: true, agent: "claude_code" })).toBe(true);
    expect(loginHere({ local: false, agent: "claude_code" })).toBe(false);
    expect(loginHere({ local: true, agent: "codex" })).toBe(false);
  });

  it("an expired login of an older dispatcher points to the machine settings", () => {
    const q = hostQuestion(waiting({ since: 1, reason: "login_expired" }));
    expect(q?.why).toEqual({ key: "needs.whyLoginSomewhere" });
    expect(q?.ways.map((w) => w.does.kind)).toEqual(["setup", "open", "labels"]);
  });

  it("a missing command: check again first, run on a machine, each tool label, then the rest", () => {
    const q = hostQuestion(
      waiting({ since: 1, reason: "tool_missing", tools: ["pod"], machines: ["studio"] }, [
        "ready",
        "tool:flutter",
        "tool:pod",
      ]),
    );
    expect(q?.kind).toBe("tool_missing");
    expect(q?.why).toEqual({ key: "needs.whyTool", values: { tools: "pod" } });
    expect(q?.detail).toBeNull();
    expect(ids(q)).toEqual([
      "recheck_tools",
      "run_on:studio",
      "remove:tool:flutter",
      "remove:tool:pod",
      "any_tool",
      "open",
      "solve",
      "put_back",
    ]);
    expect(q?.ways[0]?.does).toEqual({ kind: "recheck_tools" });
    expect(q?.ways[1]).toMatchObject({
      label: { key: "needs.runOn", values: { name: "studio" } },
      why: { key: "needs.runOnWhy", values: { label: "host:studio" } },
      does: { kind: "labels", action: { kind: "run_on", name: "studio" } },
    });
    expect(q?.ways[3]).toMatchObject({
      why: { key: "needs.anyToolWarning", values: { tools: "pod" } },
      does: { kind: "labels", action: { kind: "remove_label", label: "tool:pod" } },
    });
    expect(q?.ways[4]?.label).toEqual({ key: "needs.anyTool", values: { tools: "flutter, pod" } });
    // One tool label: removing it is all "run without" would do.
    const one = hostQuestion(
      waiting({ since: 1, reason: "tool_missing", tools: ["labctl"] }, ["ready", "tool:labctl"]),
    );
    expect(ids(one)).toEqual(["recheck_tools", "remove:tool:labctl", "open", "solve", "put_back"]);
    setLanguage("en");
    expect(t("needs.whyTool", { tools: "labctl" })).toContain("labctl");
  });

  it("a command that only fetches access files asks for checkout files, not an install", () => {
    const q = hostQuestion(
      waiting({ since: 1, reason: "tool_missing", tools: ["checkout-secrets"], machines: ["m"] }, [
        "ready",
        "tool:checkout-secrets",
      ]),
    );
    expect(q?.kind).toBe("checkout_files");
    expect(q?.why).toEqual({ key: "needs.whyCheckout", values: { tools: "checkout-secrets" } });
    expect(ids(q)).toEqual(["checkout_files", "remove:tool:checkout-secrets", "recheck_tools"]);
    expect(q?.ways[0]).toMatchObject({
      label: { key: "needs.setupCheckout" },
      does: { kind: "checkout_files" },
    });
    setLanguage("de");
    expect(t("needs.setupCheckout")).toBe("Checkout-Dateien einrichten");
    expect(t("needs.whyCheckout", { tools: "checkout-secrets" })).not.toContain("Installiere");
    // A real missing command among them keeps the install question.
    const mixed = hostQuestion(
      waiting({ since: 1, reason: "tool_missing", tools: ["Load-Dotenv", "flutter"] }),
    );
    expect(mixed?.kind).toBe("tool_missing");
    expect(mixed?.why).toEqual({ key: "needs.whyTool", values: { tools: "Load-Dotenv, flutter" } });
  });

  it("a command that is installed but failed is said so, and solving it comes first", () => {
    const broken = hostQuestion(
      waiting({ since: 1, reason: "tool_missing", tools: ["pod"], unusable: ["pod"] }, [
        "ready",
        "tool:pod",
      ]),
    );
    expect(broken?.why).toEqual({ key: "needs.whyToolBroken", values: { tools: "pod" } });
    expect(broken?.detail).toBeNull();
    expect(ids(broken)).toEqual(["solve", "recheck_tools", "remove:tool:pod", "open", "put_back"]);
    // Partly missing, partly broken: the missing first, the broken one as its own sentence.
    const both = hostQuestion(
      waiting({ since: 1, reason: "tool_missing", tools: ["flutter", "pod"], unusable: ["pod"] }),
    );
    expect(both?.why).toEqual({ key: "needs.whyTool", values: { tools: "flutter" } });
    expect(both?.detail).toEqual({ key: "needs.whyToolBroken", values: { tools: "pod" } });
    setLanguage("de");
    expect(t("needs.whyToolBroken", { tools: "pod" })).toContain("installiert");
  });

  it("a label is removed by the name it has on the forge", () => {
    const q = hostQuestion(
      waiting({ since: 1, reason: "unknown_host", host: "lab" }, ["ready", "Host:Lab"]),
    );
    expect(q?.ways[0]?.does).toEqual({
      kind: "labels",
      action: { kind: "remove_label", label: "Host:Lab" },
    });
  });

  it("waits that end by themselves or by design ask nothing; they resolve themselves", () => {
    for (const reason of ["offline", "no_platform", "agent_missing", "host_limit"] as const) {
      expect(hostQuestion(waiting({ since: 1, reason }))).toBeNull();
    }
    // The login works again: the dispatcher drops the wait, the question is gone.
    const issue = waiting({ since: 1, reason: "login_expired" });
    expect(hostQuestion({ ...issue, host_wait: undefined } as unknown as IssueModel)).toBeNull();
  });
});

describe("lasting blockades (#2532)", () => {
  const repo = (waits: readonly HostWait[]): RepoModel => ({
    account_id: "a1",
    full_name: "me/app",
    state: "active",
    issues: waits.map((wait, i) => ({
      number: i + 1,
      title: `Issue ${String(i + 1)}`,
      html_url: "",
      labels: ["ready", "host:studio"],
      readiness: "ready",
      dependencies: [],
      cycle: false,
      score: 0,
      host_wait: wait,
    })),
  });

  it("an escalated wait is listed in “Asked of me” with its reason and machine", () => {
    setLanguage("en");
    const model = [
      repo([
        { since: 1, host: "studio", reason: "offline", held_by: ["studio"], escalated: true },
        // The same wait, still young: it ends by itself, nobody is asked.
        { since: 1, host: "studio", reason: "offline", held_by: ["studio"] },
      ]),
    ];
    const activity = deriveActivity({
      snapshots: [],
      readModel: model,
      track: emptyTrack(),
      now: 0,
    });
    const needs = repoNeeds(activity);
    expect(needs.hosts.map((n) => n.number)).toEqual([1]);
    expect(activityOf(activity, "a1/me/app").counts).toMatchObject({ stuck: 1, blocked: 1 });
    const ref = needs.hosts[0];
    const issue = ref === undefined ? undefined : issueOf(model, ref);
    const q = issue === undefined ? null : hostQuestion(issue);
    expect(q?.kind).toBe("escalated");
    expect(q === null ? "" : say(q.why)).toBe(
      "studio has not answered for hours, and until it does this issue does not start. Start the machine or let the issue run on another one.",
    );
    expect(q?.ways.map((w) => w.id)).toEqual(["setup", "any_host", "open", "solve", "put_back"]);
  });

  it("each reason that escalates has a question, a full disk leads to storage", () => {
    setLanguage("en");
    const at = (wait: HostWait, labels: readonly string[] = ["ready"]) =>
      hostQuestion(waiting({ ...wait, escalated: true }, labels));
    for (const reason of [
      "offline",
      "machine_paused",
      "disk_low",
      "build_budget",
      "agent_missing",
      "no_platform",
      "unknown_host",
      "os_mismatch",
      "tool_missing",
      "login_expired",
      "test_machine",
    ] as const) {
      expect(at({ since: 1, reason }), reason).not.toBeNull();
    }
    expect(at({ since: 1, reason: "disk_low", held_by: ["hpbox"] })?.ways[0]?.does).toEqual({
      kind: "storage",
    });
    const platform = at({ since: 1, reason: "no_platform", host: "ubu", os: "linux" }, [
      "ready",
      "host:ubu",
    ]);
    expect(platform?.ways.map((w) => w.id).slice(0, 2)).toEqual(["setup", "remove:host:ubu"]);
    expect(platform === null ? "" : say(platform.why)).toContain(
      "None of your machines runs Linux",
    );
    // A test machine named by `host:`: run it elsewhere first, else switch the machine's role.
    const lab = at({ since: 1, reason: "test_machine", host: "lab1" }, ["ready", "host:lab1"]);
    expect(lab?.ways.map((w) => w.id).slice(0, 2)).toEqual(["any_host", "setup"]);
    expect(lab === null ? "" : say(lab.why)).toContain("lab1 is a test machine");
  });
});
