// One "needs you" (#919): the header's number, the badge on "Asked of me" and what that page lists
// on landing are the same set, in both modes: the questions, tasks and approvals of repos with the
// autopilot on (the core's total), the merges a repository setting refuses, and the parts of the
// status only the user can fix. What waits in repos without the autopilot is the page's quiet
// "N more" and feeds no number (docs/counters.md).

import { afterEach, describe, expect, it } from "vitest";
import { handlers } from "../../platform/browser";
import type { MergeBlockEntry } from "../../core/api";
import type { HostWait, IssueModel, RepoModel, Settings, SnapshotEvent } from "../../core/types";
import {
  deriveActivity,
  emptyTrack,
  indicatorOf,
  repoNeeds,
  repoNeedsCount,
  resolverTakes,
} from "../sidebar/repoActivity";
import { countedFailing, needsYouTotal, overallState } from "../shell/overall";
import { health, type ComponentHealth, type Health } from "../status/model";
import { landing, landingCount } from "../questions/landing";
import { waitingBlocks } from "../questions/mergeBlockModel";
import { isTask } from "../questions/tasks";

const NOW = Date.now();

interface Counts {
  readonly total: number;
  readonly approvals: number;
}

function call(name: string, args: Record<string, unknown> = {}): unknown {
  const handler = handlers[name];
  if (handler === undefined) throw new Error(`no demo handler ${name}`);
  return handler(args);
}

const ALL_RUNNING: Health = { components: [], failing: [], paused: false };

function part(id: ComponentHealth["id"], lastError: ComponentHealth["lastError"]): ComponentHealth {
  return { id, state: "needs_you", lastActivity: null, version: null, lastError };
}

/**
 * The machine notices of the user's report: a rejected sign-in, ready issues waiting for a
 * worker machine, and a disk running low (which has its own entry and never counts, #970).
 */
const NOTICES: Health = {
  components: [
    part("app_sync", {
      problem: "token_rejected",
      subject: "demo-forgejo",
      at: null,
      action: { kind: "sign_in", account: "demo-forgejo" },
    }),
    part("workers", {
      problem: "host_wait",
      count: 2,
      subject: null,
      at: null,
      action: { kind: "open_hosts" },
    }),
    part("dispatcher", {
      problem: "disk_low",
      subject: null,
      at: null,
      action: { kind: "open_storage" },
    }),
  ],
  failing: ["app_sync", "workers", "dispatcher"],
  paused: false,
};

/**
 * The demo's read model with the issues `stalled` names (`owner/name#n`) stalled: the autopilot
 * gave up on them (#919).
 */
function modelWith(
  stalled: readonly string[],
  waits: Readonly<Record<string, HostWait>> = {},
): readonly RepoModel[] {
  const model = call("orchestrator_read_model", {}) as { repos: readonly RepoModel[] };
  return model.repos.map((repo) => ({
    ...repo,
    issues: repo.issues.map((issue) => {
      const key = `${repo.full_name}#${String(issue.number)}`;
      if (stalled.includes(key)) return { ...issue, readiness: "stalled" as const };
      const wait = waits[key];
      return wait === undefined
        ? issue
        : { ...issue, readiness: "ready" as const, lease: null, host_wait: wait };
    }),
  }));
}

/**
 * The demo's read model with the issues `changes` names (`owner/name#n`) changed; one it does not
 * list joins its repository.
 */
function modelChanged(
  changes: Readonly<Record<string, Partial<IssueModel>>>,
): readonly RepoModel[] {
  const model = call("orchestrator_read_model", {}) as { repos: readonly RepoModel[] };
  return model.repos.map((repo) => {
    const key = (n: number) => `${repo.full_name}#${String(n)}`;
    const issues = repo.issues.map((issue) => {
      const change = changes[key(issue.number)];
      if (change === undefined) return issue;
      // The change says all of the resolver: without one, the issue has none.
      const rest: IssueModel = { ...issue };
      delete (rest as { resolver?: unknown }).resolver;
      return { ...rest, ...change };
    });
    const added = Object.entries(changes)
      .filter(([k]) => k.startsWith(`${repo.full_name}#`))
      .map(([k, change]) => ({ number: Number(k.slice(k.indexOf("#") + 1)), change }))
      .filter(({ number }) => !repo.issues.some((i) => i.number === number))
      .map(({ number, change }) => ({ ...repo.issues[0], number, title: "Asked", ...change }));
    return { ...repo, issues: [...issues, ...added] as IssueModel[] };
  });
}

/**
 * Every reading of "needs you", as the sidebar, the shell and "Asked of me" compute them: the
 * repos' marks, the header, the badge and the page's landing.
 */
function readings(
  status: Health = ALL_RUNNING,
  readModel: readonly RepoModel[] = [],
  isResolved: (key: string) => boolean = () => false,
) {
  const counts = call("get_counts") as Counts;
  const snaps = call("get_snapshots") as SnapshotEvent[];
  const blocks = waitingBlocks(call("merge_blocks") as MergeBlockEntry[]).length;
  const failing = countedFailing(status);
  const activity = deriveActivity({
    snapshots: snaps,
    readModel,
    track: emptyTrack(),
    now: NOW,
    isResolved,
  });
  // The sidebar: each repo's mark ("3 issues need you"), summed.
  const marks = [...activity.values()].reduce((sum, a) => sum + indicatorOf(a).needs, 0);
  const repo = repoNeeds(activity);
  const questions = repoNeedsCount(repo);
  const header = overallState({ halted: false, questions, failing, blocks });
  const badge = needsYouTotal(questions, blocks, failing);
  const view = landing(snaps, () => true);
  return {
    header,
    badge,
    // What the window reports to the app for the tray title, its tooltip and the Dock badge.
    tray: needsYouTotal(questions, blocks, failing),
    taken: resolverTakes(readModel),
    marks,
    page: landingCount(view, blocks + failing + repo.stalled.length + repo.hosts.length),
    view,
    counts,
    blocks,
    failing,
    stalled: repo.stalled,
    hosts: repo.hosts,
  };
}

const initial = call("get_settings") as Settings;

afterEach(() => {
  call("save_settings", { settings: initial });
});

describe("needs you is one set (#919)", { timeout: 20_000 }, () => {
  it("is the same in the header, the badge and the landing of 'Asked of me'", () => {
    const { header, badge, page, view, counts, blocks } = readings();
    // The demo mixes questions, tasks, approvals and a pull request whose merge a setting refuses.
    expect(view.questions.some((q) => !isTask(q.entry))).toBe(true);
    expect(view.questions.some((q) => isTask(q.entry))).toBe(true);
    expect(blocks).toBeGreaterThan(0);
    expect(view.approvals.length).toBe(counts.approvals);
    expect(badge).toBe(page);
    expect(header).toMatchObject({ kind: "needs", target: "questions" });
    expect(header?.label).toContain(String(badge));
  });

  it("the repos' marks add up to the header, the badge and the tray", () => {
    const { badge, marks, counts, blocks, failing } = readings(NOTICES);
    // The marks are the repo part; refused merges and machine notices have no repo mark.
    expect(badge).toBe(marks + blocks + failing);
    // The core's count (tray) is the same set of questions, tasks and approvals.
    expect(marks).toBe(counts.total);
  });

  it("stalled issues count once, everywhere, and only in repos with the autopilot on", () => {
    const snaps = call("get_snapshots") as SnapshotEvent[];
    const scope = new Map(snaps.map((s) => [s.account, s.autopilot ?? null]));
    const inScope = (r: RepoModel) => scope.get(r.account_id)?.includes(r.full_name) ?? true;
    const asked = new Set(
      snaps.flatMap((s) => s.questions.map((q) => `${q.repo}#${String(q.number)}`)),
    );
    const repos = modelWith([]);
    const name = (r: RepoModel, n: number) => `${r.full_name}#${String(n)}`;
    const quietIn = repos
      .filter(inScope)
      .flatMap((r) => r.issues.map((i) => name(r, i.number)))
      .filter((key) => !asked.has(key));
    const outside = repos
      .filter((r) => !inScope(r))
      .flatMap((r) => r.issues.map((i) => name(r, i.number)));
    const waitingIn = [...asked].find((key) =>
      repos.filter(inScope).some((r) => r.issues.some((i) => name(r, i.number) === key)),
    );
    expect(quietIn.length).toBeGreaterThan(1);
    expect(outside.length).toBeGreaterThan(0);
    const before = readings(NOTICES, repos);
    const stalled = [quietIn[0], quietIn[1], outside[0]].filter((k) => k !== undefined);
    const after = readings(NOTICES, modelWith([...stalled, ...(waitingIn ? [waitingIn] : [])]));
    // Two new in scope; the one outside and the one already waiting add nothing.
    expect(after.stalled).toHaveLength(before.stalled.length + 2);
    expect(after.badge).toBe((before.badge ?? 0) + 2);
    expect(after.marks).toBe(before.marks + 2);
    expect(after.page).toBe(after.badge);
    expect(after.badge).toBe(after.marks + after.blocks + after.failing);
    expect(after.header?.label).toContain(String(after.badge));
  });

  it("stuck issues the resolver still takes count nowhere; the rest once, everywhere", () => {
    const snaps = call("get_snapshots") as SnapshotEvent[];
    const scope = new Map(snaps.map((s) => [s.account, s.autopilot ?? null]));
    const inScope = (r: RepoModel) => scope.get(r.account_id)?.includes(r.full_name) ?? true;
    const asked = new Set(
      snaps.flatMap((s) => s.questions.map((q) => `${q.repo}#${String(q.number)}`)),
    );
    const repos = modelWith([]);
    const name = (r: RepoModel, n: number) => `${r.full_name}#${String(n)}`;
    const inside = repos.filter(inScope).flatMap((r) => r.issues.map((i) => name(r, i.number)));
    const quiet = inside.filter((key) => !asked.has(key));
    const [queued, working, pending, failed, outOfReach, off] = quiet;
    // The resolver asked about it: its question waits in a repo the read model lists.
    const listed = new Set(repos.filter(inScope).map((r) => r.full_name));
    const askedOne = [...asked].find((key) => listed.has(key.slice(0, key.indexOf("#"))));
    expect(off).toBeDefined();
    expect(askedOne).toBeDefined();
    const plain: Partial<IssueModel> = { readiness: "ready", lease: null };
    const stuck = (extra: Partial<IssueModel> = {}): Partial<IssueModel> => ({
      ...plain,
      readiness: "stalled",
      stall: { cause: "hung", at: 1, transient: false },
      ...extra,
    });
    const keys = [queued, working, pending, failed, outOfReach, off, askedOne];
    const calm = Object.fromEntries(keys.map((k) => [k ?? "", plain]));
    const mixed: Record<string, Partial<IssueModel>> = {
      // The resolver's: its attempt waits, runs, or the next sweep queues it (`resolver::takes`).
      [queued ?? ""]: stuck({ resolver: { state: "queued", since: 1 } }),
      [working ?? ""]: stuck({ resolver: { state: "running", since: 1, agent: "codex" } }),
      [pending ?? ""]: stuck({
        resolver: { state: "queued", backlog: true, pending: true, since: 1 },
      }),
      // The person's: its attempt failed, out of the resolver's reach, the resolver switched off
      // (the core sends no view for any of them), and one the resolver asked a question about.
      [failed ?? ""]: stuck(),
      [outOfReach ?? ""]: stuck({ stall: { cause: "login_prompt", at: 1, transient: false } }),
      [off ?? ""]: stuck(),
      [askedOne ?? ""]: stuck(),
    };
    const before = readings(NOTICES, modelChanged(calm));
    const after = readings(NOTICES, modelChanged(mixed));
    // Three more stuck issues need the person; the asked one counts once, as its question.
    expect(after.stalled).toHaveLength(before.stalled.length + 3);
    expect(after.stalled.map((n) => `${n.repo}#${String(n.number)}`)).toEqual(
      expect.arrayContaining([failed, outOfReach, off]),
    );
    expect(after.badge).toBe((before.badge ?? 0) + 3);
    expect(after.marks).toBe(before.marks + 3);
    // Header, badge, tray and the page say the same number; the marks add up to it.
    expect(after.tray).toBe(after.badge);
    expect(after.page).toBe(after.badge);
    expect(after.badge).toBe(after.marks + after.blocks + after.failing);
    expect(after.header?.label).toContain(String(after.badge));
    // The resolver's three wait behind the quiet line, not in the list.
    const taken = (r: typeof after) => r.taken.map((n) => `${n.repo}#${String(n.number)}`);
    expect(taken(after)).toEqual(expect.arrayContaining([queued, working, pending]));
    expect(after.taken).toHaveLength(before.taken.length + 3);
    for (const key of taken(after)) {
      expect(after.stalled.some((n) => `${n.repo}#${String(n.number)}` === key)).toBe(false);
    }
  });

  it("machine waits only a person can resolve count once per issue, and calm ones not at all", () => {
    const snaps = call("get_snapshots") as SnapshotEvent[];
    const scope = new Map(snaps.map((s) => [s.account, s.autopilot ?? null]));
    const inScope = (r: RepoModel) => scope.get(r.account_id)?.includes(r.full_name) ?? true;
    const asked = new Set(
      snaps.flatMap((s) => s.questions.map((q) => `${q.repo}#${String(q.number)}`)),
    );
    const repos = modelWith([]);
    const quiet = repos
      .filter(inScope)
      .flatMap((r) => r.issues.map((i) => `${r.full_name}#${String(i.number)}`))
      .filter((key) => !asked.has(key));
    const [unknown, os, login, platform, offline] = quiet;
    expect(offline).toBeDefined();
    const waits: Record<string, HostWait> = {
      [unknown ?? ""]: { since: 1, reason: "unknown_host", host: "lab", machines: ["Mac mini"] },
      [os ?? ""]: { since: 1, reason: "os_mismatch", host: "mini", os: "windows" },
      [login ?? ""]: {
        since: 1,
        reason: "login_expired",
        login: { host: "Mac mini", local: false, agent: "claude_code" },
      },
      // Wait by design or end by themselves: no question (#871).
      [platform ?? ""]: { since: 1, reason: "no_platform", os: "linux" },
      [offline ?? ""]: { since: 1, reason: "offline", host: "mini" },
    };
    const before = readings(NOTICES, repos);
    const after = readings(NOTICES, modelWith([], waits));
    expect(after.hosts).toHaveLength(before.hosts.length + 3);
    expect(after.badge).toBe((before.badge ?? 0) + 3);
    expect(after.marks).toBe(before.marks + 3);
    expect(after.page).toBe(after.badge);
    expect(after.badge).toBe(after.marks + after.blocks + after.failing);
    expect(after.header?.label).toContain(String(after.badge));
    // A way out taken: the issue leaves every count at once, before the read model shows it.
    const [first] = repos.filter(inScope);
    const account = first?.account_id ?? "";
    const done = readings(NOTICES, modelWith([], waits), (key) => key === `${account}/${unknown}`);
    expect(done.badge).toBe((after.badge ?? 0) - 1);
    expect(done.page).toBe(done.badge);
    // Self-resolution: the login works again, the dispatcher drops the wait, the question goes.
    const rest = Object.fromEntries(Object.entries(waits).filter(([key]) => key !== login));
    const healed = readings(NOTICES, modelWith([], rest));
    expect(healed.badge).toBe((after.badge ?? 0) - 1);
    expect(healed.marks).toBe(after.marks - 1);
  });

  it("counts machine notices the user must fix, listed on the page too, but not a low disk", () => {
    const quiet = readings();
    const { header, badge, page, failing } = readings(NOTICES);
    expect(failing).toBe(2);
    expect(badge).toBe((quiet.badge ?? 0) + 2);
    expect(page).toBe(badge);
    expect(header?.label).toContain(String(badge));
  });

  it("repos without the autopilot are a quiet 'more' that never feeds the number", () => {
    const { badge, page, view } = readings(NOTICES);
    expect(view.others).toBeGreaterThan(0);
    expect(page).toBe(badge);
    // Every repo counts once the setting says so: the "more" joins the number.
    call("save_settings", { settings: { ...initial, asked_all_repos: true } });
    const all = readings(NOTICES);
    expect(all.view.others).toBe(0);
    expect(all.badge).toBe((badge ?? 0) + view.others);
    expect(all.page).toBe(all.badge);
  });

  it("the user's report: no question in scope, two notices: two, listed, and the click lands there", () => {
    // Only the notices need the user: the header still goes to "Asked of me", which lists them.
    const header = overallState({ halted: false, questions: 0, failing: 2 });
    expect(header).toMatchObject({ kind: "needs", target: "questions" });
    expect(needsYouTotal(0, 0, countedFailing(NOTICES))).toBe(2);
  });

  it("a disk almost full stays out of the count (#970)", () => {
    const status = { disk_low: true, disk: { level: "critical", volumes: [], paused: 2 } };
    const result = health({
      setup: null,
      activity: { classifier: [], dispatcher: [] },
      workers: { state: "running", workers: [{ issue: "a/o/r#1", worker: "w", host: "" }] },
      dispatcher: status,
      paused: false,
      sync: { lastSuccessAt: NOW, running: false, errors: [] },
    } as unknown as Parameters<typeof health>[0]);
    // The status page has the problem; the header's number does not.
    expect(result.failing).toContain("workers");
    expect(countedFailing(result)).toBe(result.failing.length - 1);
  });

  it("matches when every repo counts (direct mode)", () => {
    call("save_settings", { settings: { ...initial, app_mode: "direct" } });
    const { header, badge, page, view } = readings(NOTICES);
    expect(view.others).toBe(0);
    expect(page).toBe(badge);
    expect(header?.label).toContain(String(badge));
  });
});
