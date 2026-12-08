import { describe, expect, it } from "vitest";
import type { DispatcherWorkers, IssueModel, RepoModel, SnapshotEvent } from "../../core/types";
import { setLanguage } from "../../i18n";
import { partitionQueue, repoQueue } from "../dashboard/workerGrid";
import {
  DONE_MS,
  activityOf,
  deriveActivity,
  emptyTrack,
  hasOpenWork,
  ownWorking,
  indicatorOf,
  needsTarget,
  repoNeeds,
  repoNeedsCount,
  resolverTakes,
  splitIssueKey,
  sumActivity,
  trackWorkers,
  workAnnouncement,
  type WorkerTrack,
} from "./repoActivity";

setLanguage("en");

const T0 = Date.parse("2026-11-16T10:00:00Z");
const MIN = 60_000;

const running = (...workers: DispatcherWorkers["workers"]): DispatcherWorkers => ({
  state: "running",
  workers,
});
const worker = (issue: string, startedMinAgo?: number): DispatcherWorkers["workers"][number] => ({
  issue,
  worker: "w",
  host: "mac",
  restarts: 0,
  agent: "codex",
  ...(startedMinAgo === undefined ? {} : { started_at: (T0 - startedMinAgo * MIN) / 1000 }),
});

const snapshot = (over: Partial<SnapshotEvent> = {}): SnapshotEvent => ({
  account: "a1",
  questions: [],
  dashboard: [],
  error: null,
  repos: null,
  synced: true,
  ...over,
});

const issueRow = (number: number, title: string, status: "open" | "needs_user" = "open") => ({
  number,
  title,
  html_url: "",
  status: { status, source: "derived" as const },
  stale: false,
  last_movement: "2026-11-16T09:00:00Z",
});

const pull = (number: number, checks: "pending" | "failure" | "success") => ({
  number,
  title: `PR ${String(number)}`,
  html_url: "",
  linked_issues: [],
  checks,
  mergeable: "unknown" as const,
});

const leased = (number: number, title: string, expires: string, active = true): RepoModel => ({
  account_id: "a1",
  full_name: "me/lease",
  state: "active",
  issues: [
    {
      number,
      title,
      html_url: "",
      labels: [],
      readiness: "ready",
      dependencies: [],
      cycle: false,
      score: 0,
      lease: { worker: "w2", host: "pc", expires_at: expires, active },
    },
  ],
});

const derive = (track: WorkerTrack, snapshots: SnapshotEvent[] = [], model: RepoModel[] = []) =>
  deriveActivity({ snapshots, readModel: model, track, now: T0 });

describe("splitIssueKey", () => {
  it("splits worker keys and refuses anything else", () => {
    expect(splitIssueKey("a1/me/app#12")).toEqual({ repo: "a1/me/app", number: 12 });
    expect(splitIssueKey("a1/me/app")).toBeNull();
    expect(splitIssueKey("#3")).toBeNull();
    expect(splitIssueKey("a/b/c#x")).toBeNull();
  });
});

describe("trackWorkers", () => {
  it("remembers running workers with their start and notices when they end", () => {
    const first = trackWorkers(emptyTrack(), running(worker("a1/me/app#12", 12)), T0);
    expect(first.polled).toBe(true);
    expect(first.seen.get("a1/me/app#12")).toMatchObject({
      repo: "a1/me/app",
      number: 12,
      agent: "codex",
      since: T0 - 12 * MIN,
    });
    // A quiet poll keeps the object, so nothing re-renders.
    expect(trackWorkers(first, running(worker("a1/me/app#12", 12)), T0 + MIN)).toBe(first);
    const ended = trackWorkers(first, running(), T0 + 2 * MIN);
    expect(ended.seen.size).toBe(0);
    expect(ended.finished).toEqual([
      { repo: "a1/me/app", number: 12, agent: "codex", at: T0 + 2 * MIN },
    ]);
    // Finished ones expire; one that runs again is no longer finished.
    expect(trackWorkers(ended, running(), T0 + 2 * MIN + DONE_MS).finished).toEqual([]);
    expect(trackWorkers(ended, running(worker("a1/me/app#12")), T0 + 3 * MIN).finished).toEqual([]);
  });

  it("uses the first sighting without a start time and finishes nothing while offline", () => {
    const seen = trackWorkers(emptyTrack(), running(worker("a1/me/app#3")), T0);
    expect(seen.seen.get("a1/me/app#3")?.since).toBe(T0);
    const offline = trackWorkers(seen, { state: "offline", workers: [] }, T0 + MIN);
    expect(offline.seen.size).toBe(0);
    expect(offline.finished).toEqual([]);
  });
});

const model = (issues: Partial<IssueModel>[]): RepoModel => ({
  account_id: "a1",
  full_name: "me/app",
  state: "active",
  issues: issues.map((over, i) => ({
    number: i + 1,
    title: `Issue ${String(i + 1)}`,
    html_url: "",
    labels: [],
    readiness: "ready",
    dependencies: [],
    cycle: false,
    score: 0,
    ...over,
  })),
});

const question = (number: number, title: string) => ({
  repo: "me/app",
  number,
  title,
  url: "",
  last_commenter: "bot",
  waiting_since: "2026-11-16T09:00:00Z",
  blocks: [],
  kind: "issue" as const,
  body: "",
  comments: [],
});

describe("deriveActivity and indicatorOf (#740)", () => {
  it("is idle without anything going on", () => {
    const map = derive(emptyTrack());
    expect(map.size).toBe(0);
    expect(indicatorOf(activityOf(map, "a1/me/app"))).toEqual({
      working: false,
      needs: 0,
      now: [],
      asks: [],
      queued: "",
      label: "",
      lines: [],
    });
    expect(needsTarget(activityOf(map, "a1/me/app"))).toBeNull();
  });

  it("shows a listed worker as the only working state, with title, agent and start", () => {
    const track = trackWorkers(emptyTrack(), running(worker("a1/me/app#12", 12)), T0);
    const snaps = [
      snapshot({
        dashboard: [
          { full_name: "me/app", counts: [], pulls: [], issues: [issueRow(12, "Fix login")] },
        ],
      }),
    ];
    const a = activityOf(derive(track, snaps), "a1/me/app");
    expect(a.lines).toEqual([
      {
        number: 12,
        title: "Fix login",
        agent: "codex",
        at: T0 - 12 * MIN,
        state: "working",
        reason: "",
      },
    ]);
    expect(indicatorOf(a)).toEqual({
      working: true,
      needs: 0,
      now: ["1 worker running"],
      asks: [],
      queued: "",
      label: "1 worker running",
      lines: ["1 worker running"],
    });
  });

  it("never spins for ready, queued, host waits or leases held elsewhere", () => {
    const repo = model([
      { readiness: "ready" },
      { readiness: "ready", host_wait: { host: "studio", since: T0 / 1000, reason: "offline" } },
      { readiness: "in-progress" },
      {
        readiness: "ready",
        lease: { worker: "w2", host: "pc", expires_at: "2026-11-16T11:00:00Z", active: true },
      },
    ]);
    const a = activityOf(derive(emptyTrack(), [], [repo]), "a1/me/app");
    expect(a.running).toBe(0);
    // The label "in progress" alone is orphaned (#337); the dispatcher requeues it by itself
    // (#868), so it reads as calm "ready", not as blocked.
    expect(a.counts).toMatchObject({ working: 0, ready: 2, blocked: 1, claimed: 1 });
    // Waiting for a machine resolves by itself: counted, no line of its own (#1436).
    expect(a.lines).toEqual([]);
    // A missing host resolves by itself: no mark, one quiet line with the queue, the blocked
    // issue named apart (#1183).
    expect(indicatorOf(a)).toMatchObject({
      needs: 0,
      queued: "2 queued",
      label: "1 on another machine, 2 queued, 1 blocked",
    });
    // An expired lease is nothing.
    const stale = derive(emptyTrack(), [], [leased(4, "Remote job", "2026-11-16T09:00:00Z")]);
    expect(activityOf(stale, "a1/me/lease").counts).toMatchObject({ claimed: 0, ready: 1 });
    expect(indicatorOf(activityOf(stale, "a1/me/lease")).label).toBe("1 queued");
    // Nor is one the core no longer counts (the issue was flagged after a failed start), even
    // before it expires.
    const left = derive(emptyTrack(), [], [leased(5, "Left", "2026-11-16T11:00:00Z", false)]);
    expect(activityOf(left, "a1/me/lease").counts).toMatchObject({ claimed: 0, ready: 1 });
  });

  it("keeps an issue waiting for its repository's fair share calm and ready (#959)", () => {
    const repo = model([
      { readiness: "ready", host_wait: { since: T0 / 1000, reason: "repo_share" } },
    ]);
    const a = activityOf(derive(emptyTrack(), [], [repo]), "a1/me/app");
    expect(a.counts).toMatchObject({ ready: 1, blocked: 0 });
    expect(indicatorOf(a)).toMatchObject({ needs: 0, label: "1 queued" });
  });

  it("shows an issue held for a busy resource as waiting until then, not as queued", () => {
    const until = T0 / 1000 + 3600;
    const repo = model([
      { readiness: "ready" },
      { readiness: "ready", resource_wait: { resource: "test machine", until } },
    ]);
    const a = activityOf(derive(emptyTrack(), [], [repo]), "a1/me/app");
    expect(a.counts).toMatchObject({ ready: 1, blocked: 1 });
    const queue = partitionQueue(repoQueue([repo], null));
    expect(queue.next).toHaveLength(a.counts.ready);
    expect(indicatorOf(a)).toMatchObject({ needs: 0, queued: "1 queued" });
  });

  it("counts only startable issues as queued, as the repository view's queue does (#1183)", () => {
    const repo = model([
      { readiness: "ready" },
      { readiness: "blocked", dependencies: ["#7"] },
      // A busy machine or a limit is a place in the queue, a missing machine is not.
      { readiness: "ready", host_wait: { since: T0 / 1000, reason: "host_limit" } },
      { readiness: "ready", host_wait: { since: T0 / 1000, reason: "no_platform", os: "linux" } },
    ]);
    const a = activityOf(derive(emptyTrack(), [], [repo]), "a1/me/app");
    expect(a.counts).toMatchObject({ ready: 2, blocked: 2 });
    const queue = partitionQueue(repoQueue([repo], null));
    expect(queue.next).toHaveLength(a.counts.ready);
    expect(indicatorOf(a)).toMatchObject({
      needs: 0,
      queued: "2 queued",
      lines: ["2 queued · 2 blocked"],
    });
    // One ready and one blocked: the queue says 1, the blocked one stands apart.
    const pair = model([{ readiness: "ready" }, { readiness: "blocked", dependencies: ["#7"] }]);
    const b = activityOf(derive(emptyTrack(), [], [pair]), "a1/me/app");
    expect(indicatorOf(b)).toMatchObject({ queued: "1 queued", label: "1 queued, 1 blocked" });
    setLanguage("de");
    expect(indicatorOf(b).lines).toEqual(["1 in der Warteschlange · 1 blockiert"]);
    setLanguage("en");
  });

  it("marks what waits only in repos with the autopilot on (#897)", () => {
    const waits = (autopilot: string[] | null) =>
      derive(emptyTrack(), [
        snapshot({
          questions: [question(4, "Ship?")],
          dashboard: [
            {
              full_name: "me/app",
              counts: [],
              pulls: [],
              issues: [issueRow(5, "Do", "needs_user")],
            },
          ],
          autopilot,
        }),
      ]).get("a1/me/app")?.counts.waiting ?? 0;
    // Only the open question counts; the row's "needs you" status alone does not (#921).
    expect(waits(null)).toBe(1);
    expect(waits(["me/app"])).toBe(1);
    expect(waits(["me/other"])).toBe(0);
  });

  it("marks no question mark from a waiting label alone: an answered question leaves it behind (#921)", () => {
    const labelled = model([{ readiness: "needs-human" }, { readiness: "needs-approval" }]);
    const a = activityOf(derive(emptyTrack(), [], [labelled]), "a1/me/app");
    expect(a.counts.waiting).toBe(0);
    expect(indicatorOf(a).needs).toBe(0);
  });

  it("names why an issue is blocked and keeps a stalled one apart as stuck", () => {
    const repo = model([
      { readiness: "blocked", dependencies: ["me/app#7", "#9"] },
      { readiness: "stalled" },
      { readiness: "needs-approval" },
      { readiness: "in-review" },
      { readiness: "held" },
    ]);
    const a = activityOf(derive(emptyTrack(), [], [repo]), "a1/me/app");
    expect(a.lines.map((l) => [l.number, l.state, l.reason])).toEqual([[2, "stuck", ""]]);
    expect(a.counts).toMatchObject({ waiting: 0, stuck: 1, blocked: 1, review: 1, ready: 0 });
    expect(a.needs).toEqual([{ account: "a1", repo: "me/app", number: 2, state: "stuck" }]);
  });

  it("counts a stalled issue only when the resolver could not solve it (#1493)", () => {
    const repo = model([
      // The resolver gave up (or is off): the user's.
      { readiness: "stalled" },
      // Its attempt waits or runs: the resolver's, on demand only.
      { readiness: "stalled", resolver: { state: "running", since: 1 } },
      // Moves again by itself (a working copy our own run held, an outcome on its way).
      { readiness: "stalled", passing: true },
      // Moves again: the resolver's outcome is only on the issue's detail.
      { readiness: "ready", resolved_by: { cause: "conflict", at: 1 } },
    ]);
    const a = activityOf(derive(emptyTrack(), [], [repo]), "a1/me/app");
    expect(a.needs).toEqual([{ account: "a1", repo: "me/app", number: 1, state: "stuck" }]);
    expect(a.counts).toMatchObject({ stuck: 1 });
  });

  it("shows a stalled issue with an open question only as the question (#1403)", () => {
    // The resolver asked and parked; the labels still say `stalled` until the next read.
    const repo = model([{ readiness: "stalled" }, { readiness: "stalled" }]);
    const snaps = [snapshot({ questions: [question(1, "Issue 1")] })];
    const a = activityOf(derive(emptyTrack(), snaps, [repo]), "a1/me/app");
    expect(a.needs.map((n) => [n.number, n.state])).toEqual([
      [1, "waiting"],
      [2, "stuck"],
    ]);
    expect(repoNeeds(new Map([["a1/me/app", a]])).stalled.map((n) => n.number)).toEqual([2]);
  });

  it("never offers Solve for an issue whose question is open, whoever asked (#1535)", () => {
    // The core reads `needs-human` before `stalled`: the resolver's parked run, a worker's and
    // triage's question all arrive as `needs-human`, even with a stall recorded beside it.
    const stall = { cause: "no_result" as const, runs: 3, at: 1, transient: false };
    const repo = model([
      { readiness: "needs-human", labels: ["stalled", "needs-human"], stall },
      { readiness: "needs-human", labels: ["needs-human"] },
      { readiness: "needs-clarification" },
    ]);
    const snaps = [
      snapshot({
        questions: [question(1, "Issue 1"), question(2, "Issue 2"), question(3, "Issue 3")],
      }),
    ];
    const map = derive(emptyTrack(), snaps, [repo]);
    const a = activityOf(map, "a1/me/app");
    expect(a.needs.map((n) => [n.number, n.state])).toEqual([
      [1, "waiting"],
      [2, "waiting"],
      [3, "waiting"],
    ]);
    expect(a.counts).toMatchObject({ waiting: 3, stuck: 0 });
    // "Asked of me" lists no stuck row (no Solve) and the counters count the questions once.
    const needs = repoNeeds(map);
    expect(needs.stalled).toEqual([]);
    expect(needs.hosts).toEqual([]);
    expect(repoNeedsCount(needs)).toBe(3);
    expect(resolverTakes([repo])).toEqual([]);
    // Answered in the app: waiting for nobody, and still not stuck.
    const none = deriveActivity({
      snapshots: snaps,
      readModel: [repo],
      track: emptyTrack(),
      now: T0,
      isAnswered: () => true,
    });
    expect(activityOf(none, "a1/me/app").counts).toMatchObject({ waiting: 0, stuck: 0 });
    expect(repoNeeds(none).stalled).toEqual([]);
  });

  it("gives one issue one state: a worker outranks what it fixes, a question outranks all", () => {
    const track = trackWorkers(
      emptyTrack(),
      running(worker("a1/me/app#1", 3), worker("a1/me/app#2", 2)),
      T0,
    );
    const snaps = [
      snapshot({
        questions: [question(2, "Which DB?")],
        dashboard: [
          {
            full_name: "me/app",
            counts: [],
            issues: [],
            pulls: [{ ...pull(20, "failure"), linked_issues: [1, 3] }],
          },
        ],
      }),
    ];
    const a = activityOf(derive(track, snaps), "a1/me/app");
    // Work going on now first (#867), so the line limit never hides a running worker.
    expect(a.lines.map((l) => [l.number, l.state])).toEqual([
      [1, "working"],
      [2, "waiting"],
      [3, "failing"],
    ]);
    expect(a.lines[2]?.reason).toBe("pull request #20");
    expect(a.counts).toMatchObject({ waiting: 1, failing: 1, working: 1 });
  });

  it("marks only what needs the user and words the rest with a number each", () => {
    const snaps = [
      snapshot({
        questions: [question(7, "Which DB?")],
        dashboard: [
          {
            full_name: "me/app",
            counts: [],
            // #7 is the question again: counted once; #8 has no open question and does not count.
            issues: [issueRow(7, "Which DB?", "needs_user"), issueRow(8, "Approve", "needs_user")],
            pulls: [pull(20, "failure"), pull(21, "pending"), pull(22, "success")],
          },
        ],
      }),
    ];
    const a = activityOf(derive(emptyTrack(), snaps), "a1/me/app");
    expect(a).toMatchObject({ waiting: 1, failing: 1, checks: 1, running: 0 });
    // Running checks add nothing; failing checks a worker fixes are words, never a mark.
    expect(indicatorOf(a)).toEqual({
      working: false,
      needs: 1,
      now: ["checks failing in 1 pull request"],
      asks: ["1 needs you: answer or approve"],
      queued: "",
      label: "checks failing in 1 pull request, 1 needs you: answer or approve",
      lines: ["checks failing in 1 pull request", "1 needs you: answer or approve"],
    });
    expect(needsTarget(a)).toEqual({
      kind: "question",
      ref: { account: "a1", repo: "me/app", number: 7, state: "waiting" },
    });
  });

  it("puts no mark for dependencies, missing hosts, failing checks, review, claimed or ready", () => {
    const idle = activityOf(new Map(), "a1/me/app");
    for (const state of ["blocked", "failing", "review", "claimed", "ready", "done"] as const) {
      const ind = indicatorOf({ ...idle, counts: { ...idle.counts, [state]: 3 } });
      expect(ind.needs, state).toBe(0);
      expect(ind.label, state).not.toBe("");
    }
    // Waiting and stuck do, and say what to do.
    const both = indicatorOf({ ...idle, counts: { ...idle.counts, waiting: 2, stuck: 1 } });
    expect(both).toMatchObject({
      needs: 3,
      asks: ["2 need you: answer or approve", "1 stuck: decide on “Asked of me”"],
    });
    // A running worker turns the spinner whatever else goes on (#867).
    expect(
      indicatorOf({ ...idle, counts: { ...idle.counts, working: 2, waiting: 1 } }),
    ).toMatchObject({ working: true, needs: 1 });
  });

  it("writes the tooltip as now, then what needs the user, then one quiet queue line", () => {
    const idle = activityOf(new Map(), "a1/me/app");
    const ind = indicatorOf({
      ...idle,
      checks: 1,
      counts: {
        ...idle.counts,
        blocked: 12,
        failing: 1,
        working: 4,
        review: 2,
        claimed: 2,
        ready: 52,
        stuck: 2,
      },
    });
    expect(ind.lines).toEqual([
      "4 workers running · 2 in review · 2 on other machines · checks failing in 1 pull request",
      "2 stuck: decide on “Asked of me”",
      "52 queued · 12 blocked",
    ]);
    expect(ind.label).toBe(
      "4 workers running, 2 in review, 2 on other machines, checks failing in 1 pull request, 2 stuck: decide on “Asked of me”, 52 queued, 12 blocked",
    );
  });

  it("says every count with its number, in every language", () => {
    const idle = activityOf(new Map(), "a1/me/app");
    const all = {
      ...idle,
      counts: {
        waiting: 1,
        stuck: 1,
        working: 1,
        blocked: 1,
        failing: 1,
        review: 1,
        claimed: 1,
        ready: 1,
        done: 1,
      },
    };
    for (const lang of ["de", "en", "es", "hi", "zh-Hans", "ar"] as const) {
      setLanguage(lang);
      for (const line of indicatorOf(all).lines) {
        for (const part of line.split(" · ")) expect(part, `${lang}: ${part}`).toMatch(/1/);
      }
    }
    setLanguage("de");
    expect(indicatorOf(all).lines).toEqual([
      "1 Worker arbeitet · 1 im Review · 1 auf einem anderen Rechner · Checks in 1 Pull Request fehlgeschlagen · 1 Worker gerade fertig",
      expect.stringMatching(/^1 braucht dich: beantworten /),
      "1 hängt fest: in „Fragen an mich“ entscheiden",
      "1 in der Warteschlange · 1 blockiert",
    ]);
    setLanguage("en");
  });

  it("shows just finished workers until they expire, even when the issue went to review", () => {
    const started = trackWorkers(emptyTrack(), running(worker("a1/me/app#1", 30)), T0 - 10 * MIN);
    const ended = trackWorkers(started, running(), T0 - 5 * MIN);
    const repo = model([{ readiness: "in-review" }]);
    const a = activityOf(derive(ended, [], [repo]), "a1/me/app");
    expect(a.lines).toEqual([
      { number: 1, title: "Issue 1", agent: "codex", at: T0 - 5 * MIN, state: "done", reason: "" },
    ]);
    // Nothing to do about it: words, no mark.
    expect(indicatorOf(a)).toMatchObject({
      needs: 0,
      label: "1 worker just finished",
      lines: ["1 worker just finished"],
    });
    const later = deriveActivity({ snapshots: [], readModel: [], track: ended, now: T0 + DONE_MS });
    expect(later.size).toBe(0);
    // One whose issue now waits for others reads "done" too; once that expires it has no line
    // (#1436).
    const waits = model([{ readiness: "blocked", dependencies: ["#9"] }]);
    expect(activityOf(derive(ended, [], [waits]), "a1/me/app").lines.map((l) => l.state)).toEqual([
      "done",
    ]);
    const after = deriveActivity({
      snapshots: [],
      readModel: [waits],
      track: ended,
      now: T0 + DONE_MS,
    });
    expect(activityOf(after, "a1/me/app").lines).toEqual([]);
    expect(activityOf(after, "a1/me/app").counts.blocked).toBe(1);
  });

  it("sums folded nodes", () => {
    const one = activityOf(
      derive(trackWorkers(emptyTrack(), running(worker("a1/me/app#1")), T0)),
      "a1/me/app",
    );
    const two = activityOf(
      derive(emptyTrack(), [snapshot({ questions: [question(3, "Q")] })]),
      "a1/me/app",
    );
    const stalled = activityOf(
      derive(emptyTrack(), [], [{ ...model([{ readiness: "stalled" }]), full_name: "me/web" }]),
      "a1/me/web",
    );
    const sum = sumActivity([one, two, one]);
    expect(sum.lines).toEqual([]);
    expect(indicatorOf(sum)).toMatchObject({
      working: true,
      needs: 1,
      label: "2 workers running, 1 needs you: answer or approve",
    });
    // A folded group leads to the one question of its repos, or to all of them.
    expect(needsTarget(sum)).toEqual({
      kind: "question",
      ref: { account: "a1", repo: "me/app", number: 3, state: "waiting" },
    });
    const mixed = sumActivity([one, two, stalled]);
    expect(indicatorOf(mixed)).toMatchObject({ needs: 2 });
    expect(needsTarget(mixed)).toEqual({ kind: "questions" });
    // Stalled issues are answered on "Asked of me" too, with their ways out (#919).
    expect(needsTarget(sumActivity([stalled]))).toEqual({ kind: "questions" });
    expect(needsTarget(sumActivity([stalled, stalled]))).toEqual({ kind: "questions" });
  });
});

describe("workAnnouncement", () => {
  const name = (k: string) => k.split("/").slice(1).join("/");

  it("stays silent on the first answer and on quiet polls", () => {
    const first = trackWorkers(emptyTrack(), running(worker("a1/me/app#1")), T0);
    expect(workAnnouncement(emptyTrack(), first, name)).toBe("");
    expect(workAnnouncement(first, first, name)).toBe("");
    // A second worker in a repo that already works is no news.
    const more = trackWorkers(first, running(worker("a1/me/app#1"), worker("a1/me/app#2")), T0);
    expect(workAnnouncement(first, more, name)).toBe("");
  });

  it("announces repos where work starts and where it ends", () => {
    const a = trackWorkers(emptyTrack(), running(worker("a1/me/app#1")), T0);
    const b = trackWorkers(a, running(worker("a1/me/web#9")), T0 + MIN);
    expect(workAnnouncement(a, b, name)).toBe("Work started: me/web. Work finished: me/app.");
  });
});

describe("hasOpenWork (#758)", () => {
  const idle = activityOf(new Map(), "a1/me/app");

  it("finds open questions, stuck issues and running or starting workers", () => {
    expect(hasOpenWork(idle)).toBe(false);
    expect(hasOpenWork({ ...idle, counts: { ...idle.counts, waiting: 1 } })).toBe(true);
    expect(hasOpenWork({ ...idle, counts: { ...idle.counts, stuck: 1 } })).toBe(true);
    expect(hasOpenWork({ ...idle, counts: { ...idle.counts, working: 1 }, running: 1 })).toBe(true);
    expect(hasOpenWork({ ...idle, counts: { ...idle.counts, claimed: 1 } })).toBe(true);
  });

  /** #948: issues that only wait (blocked, queued, in review) or are done are no open work. */
  it("leaves out repos whose issues only wait or are done", () => {
    for (const state of ["blocked", "ready", "review", "failing", "done"] as const) {
      expect(hasOpenWork({ ...idle, counts: { ...idle.counts, [state]: 3 } }), state).toBe(false);
    }
    expect(hasOpenWork({ ...idle, checks: 2 })).toBe(false);
  });
});

describe("direct mode (#1048)", () => {
  // The showcase seeds orchestration while the app stays in direct mode: the overview said
  // "Workers – direct mode" and the sidebar "2 workers running".
  const track = trackWorkers(
    emptyTrack(),
    running(worker("a1/me/app#12", 12), worker("a1/me/app#13", 3)),
    T0,
  );
  const snaps = [snapshot({ questions: [question(4, "Ship?")] })];
  const models = [
    model([{ readiness: "stalled" }]),
    leased(5, "Elsewhere", "2026-11-16T11:00:00Z"),
  ];

  it("claims no worker, lease or stuck issue, but keeps what waits for the user", () => {
    const at = (orchestrator = true) =>
      deriveActivity({ snapshots: snaps, readModel: models, track, now: T0, orchestrator });
    const on = indicatorOf(activityOf(at(), "a1/me/app"));
    expect(on.working).toBe(true);
    expect(on.now).toContain("2 workers running");
    expect(activityOf(at(), "a1/me/lease").counts.claimed).toBe(1);

    const direct = at(false);
    const a = indicatorOf(activityOf(direct, "a1/me/app"));
    expect(a.working).toBe(false);
    expect(a.now).toEqual([]);
    expect(a.needs).toBe(1);
    expect(a.label).not.toMatch(/worker/i);
    expect(activityOf(direct, "a1/me/app").counts.stuck).toBe(0);
    expect(direct.has("a1/me/lease")).toBe(false);
  });
});

describe("own sessions turn the ring while their agent works", () => {
  const own = (repo: string, state: "working" | "needs_you" | "done") => ({
    account: "a1",
    repo,
    state,
  });
  const at = (
    list: Parameters<typeof ownWorking>[0],
    track: WorkerTrack = emptyTrack(),
    orchestrator = true,
  ) =>
    deriveActivity({
      snapshots: [],
      readModel: [],
      track,
      now: T0,
      orchestrator,
      own: ownWorking(list),
    });

  it("spins for a busy own session, in either mode, and names it", () => {
    for (const orchestrator of [true, false]) {
      const a = activityOf(
        at([own("me/home", "working")], emptyTrack(), orchestrator),
        "a1/me/home",
      );
      expect(a.own).toBe(1);
      expect(a.lines).toEqual([]);
      expect(hasOpenWork(a)).toBe(true);
      expect(indicatorOf(a)).toEqual({
        working: true,
        needs: 0,
        now: ["Your session is working"],
        asks: [],
        queued: "",
        label: "Your session is working",
        lines: ["Your session is working"],
      });
    }
    setLanguage("de");
    const two = at([own("me/home", "working"), own("me/home", "working")]);
    expect(indicatorOf(activityOf(two, "a1/me/home")).label).toBe("2 deiner Sitzungen arbeiten");
    for (const lang of ["en", "es", "hi", "zh-Hans", "ar"] as const) {
      setLanguage(lang);
      expect(indicatorOf(activityOf(two, "a1/me/home")).label, lang).toMatch(/2/);
    }
    setLanguage("en");
  });

  it("spins whatever the autopilot does: on, paused or never switched on (#2279)", () => {
    for (const autopilot of [null, ["me/home"], ["me/other"], []]) {
      const map = deriveActivity({
        snapshots: [
          snapshot({
            questions: [],
            dashboard: [{ full_name: "me/home", counts: [], pulls: [], issues: [] }],
            autopilot,
          }),
        ],
        readModel: [],
        track: emptyTrack(),
        now: T0,
        own: ownWorking([own("me/home", "working")]),
      });
      expect(indicatorOf(activityOf(map, "a1/me/home")).working, String(autopilot)).toBe(true);
    }
  });

  it("stays still while an own session idles at its prompt or waits for the user", () => {
    const map = at([own("me/home", "done"), own("me/home", "needs_you")]);
    expect(map.has("a1/me/home")).toBe(false);
    const a = indicatorOf(activityOf(map, "a1/me/home"));
    expect(a.working).toBe(false);
    expect(a.needs).toBe(0);
    expect(a.label).toBe("");
  });

  it("leaves the workers as they were and names own sessions after them", () => {
    const track = trackWorkers(emptyTrack(), running(worker("a1/me/app#12", 12)), T0);
    const before = activityOf(at([], track), "a1/me/app");
    expect(before.own).toBe(0);
    expect(indicatorOf(before).now).toEqual(["1 worker running"]);
    expect(activityOf(at([own("me/other", "working")], track), "a1/me/app")).toEqual(before);

    const both = activityOf(at([own("me/app", "working")], track), "a1/me/app");
    expect(both.counts.working).toBe(1);
    expect(both.running).toBe(1);
    expect(indicatorOf(both).now).toEqual(["1 worker running", "Your session is working"]);
    expect(indicatorOf(both).lines).toEqual(["1 worker running · Your session is working"]);
  });

  it("adds up in folded groups", () => {
    const map = at([own("me/home", "working"), own("me/lab", "working"), own("me/lab", "done")]);
    const group = sumActivity([
      activityOf(map, "a1/me/home"),
      activityOf(map, "a1/me/lab"),
      activityOf(map, "a1/me/idle"),
    ]);
    expect(group.own).toBe(2);
    expect(indicatorOf(group).working).toBe(true);
    expect(indicatorOf(group).now).toEqual(["2 of your sessions working"]);
    expect(indicatorOf(sumActivity([activityOf(map, "a1/me/idle")])).working).toBe(false);
  });
});
