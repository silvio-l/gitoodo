import { describe, expect, it } from "vitest";
import type { RepoInfo } from "../../core/repoGroups";
import type { PullStatus, QuestionEntry, RepoCounts, SnapshotEvent } from "../../core/types";
import type { QuestionBlock } from "../../question/types";
import { buildOverview, failingChecks, groupAttention, type AttentionEntry } from "./overviewModel";

const NOW = Date.parse("2026-11-13T12:00:00Z");
const HOUR = 3_600_000;

const iso = (msAgo: number): string => new Date(NOW - msAgo).toISOString();

function q(repo: string, number: number, waiting: string, deadline?: string): QuestionEntry {
  return {
    repo,
    number,
    title: `q${String(number)}`,
    url: `https://f.test/${repo}/issues/${String(number)}`,
    last_commenter: "agent",
    waiting_since: waiting,
    blocks: deadline === undefined ? [] : [{ deadline } as unknown as QuestionBlock],
    kind: "issue",
    body: "",
    comments: [],
  };
}

const info = (account: string, full: string, activity: number | null): RepoInfo => ({
  key: `${account}/${full}`,
  account,
  forge: "f.test",
  kind: "gitea",
  owner: full.split("/")[0] ?? "",
  name: full.split("/")[1] ?? full,
  fullName: full,
  state: "active",
  activity,
});

const row = (full: string, statuses: string[], checks: string[] = []): RepoCounts => ({
  full_name: full,
  counts: [],
  pulls: checks.map((c, i) => ({
    number: 100 + i,
    title: `pr${String(i)}`,
    html_url: `https://f.test/${full}/pulls/${String(100 + i)}`,
    linked_issues: [],
    checks: c as "failure",
    mergeable: "unknown" as never,
  })),
  issues: statuses.map((s, i) => ({
    number: i + 1,
    title: `i${String(i)}`,
    html_url: "",
    status: { status: s as "open", source: "derived" },
    stale: false,
    last_movement: iso(HOUR),
  })),
});

const SNAP: SnapshotEvent = {
  account: "a",
  questions: [
    q("me/one", 1, iso(2 * HOUR)),
    q("me/one", 2, iso(30 * HOUR), "2026-11-12"),
    q("me/two", 3, iso(50 * HOUR), "2026-11-10"),
    q("me/two", 6, iso(70 * HOUR), "2026-11-13"),
    q("me/two", 4, "garbage"),
    q("me/hidden", 5, iso(99 * HOUR)),
  ],
  dashboard: [
    row("me/one", ["in_progress", "in_review", "open"], ["failure", "success"]),
    row("me/two", ["blocked", "needs_user"]),
    row("me/quiet", []),
  ],
  error: null,
  repos: null,
  synced: true,
};

const VISIBLE = [
  info("a", "me/one", 100),
  info("a", "me/two", 500),
  info("a", "me/quiet", null),
  info("a", "me/idle", null),
];

describe("buildOverview", () => {
  it("puts overdue questions first (oldest first), then questions, then failing checks", () => {
    const answered = (_: string, e: QuestionEntry): boolean => e.number === 1;
    const o = buildOverview([SNAP], answered, VISIBLE, NOW);
    expect(o.attention.map((e) => [e.kind, e.number])).toEqual([
      ["overdue", 3],
      ["overdue", 2],
      ["question", 5],
      ["question", 6],
      ["question", 4],
      ["checks", 100],
    ]);
  });

  it("leaves out failing pulls the orchestrator account opened (#709)", () => {
    const [mine, bots] = row("me/one", [], ["failure", "failure"]).pulls;
    if (mine === undefined || bots === undefined) throw new Error("fixture");
    const snap: SnapshotEvent = {
      ...SNAP,
      questions: [],
      dashboard: [
        {
          ...row("me/one", []),
          pulls: [mine, { ...bots, author: "alice-bot", by_orchestrator: true }],
        },
      ],
    };
    const o = buildOverview([snap], () => false, VISIBLE, NOW);
    expect(o.attention.map((e) => [e.kind, e.number])).toEqual([["checks", 100]]);
    // Still counted as open work of the repo.
    expect(o.rest.find((r) => r.info.fullName === "me/one")?.pulls).toBe(2);
  });

  it("marks an item without a question block as a task, one with a card never", () => {
    const o = buildOverview([SNAP], () => false, VISIBLE, NOW);
    const task = (n: number) => o.attention.find((e) => e.number === n)?.task === true;
    // #1, #4 and #6 carry no block in the fixture; #2 and #3 have a card with a deadline.
    expect([task(1), task(2), task(3), task(4)]).toEqual([true, false, false, true]);
  });

  it("calls a question overdue by its passed deadline, as the questions list does", () => {
    const o = buildOverview([SNAP], () => false, VISIBLE, NOW);
    const kind = (n: number) => o.attention.find((e) => e.number === n)?.kind;
    // Waiting 30 hours, deadline yesterday: overdue.
    expect(kind(2)).toBe("overdue");
    // Waiting 70 hours, deadline today: not yet overdue.
    expect(kind(6)).toBe("question");
    // No deadline, however long the wait: a plain question.
    expect(
      buildOverview(
        [{ ...SNAP, questions: [q("me/two", 7, iso(99 * HOUR))] }],
        () => false,
        VISIBLE,
        NOW,
      ).attention[0]?.kind,
    ).toBe("question");
  });

  it("lists other work by activity with status counts and the rest as quiet", () => {
    const o = buildOverview([SNAP], () => false, VISIBLE, NOW);
    expect(
      o.rest.map((r) => [r.info.fullName, r.inProgress, r.review, r.blocked, r.open, r.pulls]),
    ).toEqual([
      ["me/two", 0, 0, 1, 1, 0],
      ["me/one", 1, 1, 0, 1, 2],
    ]);
    expect(o.quiet.map((r) => r.fullName)).toEqual(["me/quiet", "me/idle"]);
  });

  it("follows the sidebar filters for repos and checks, never for what waits (#919)", () => {
    const o = buildOverview([SNAP], () => false, [info("a", "me/two", 1)], NOW);
    expect(o.attention.filter((e) => e.kind === "checks")).toEqual([]);
    // No filter changes the "needs you" count (docs/counters.md): every open question stays.
    expect(o.attention.map((e) => e.number).sort()).toEqual([1, 2, 3, 4, 5, 6]);
    expect(o.rest.map((r) => r.key)).toEqual(["a/me/two"]);
    expect(o.quiet).toEqual([]);
  });
});

describe("needs you in the overview (#919)", () => {
  it("counts only repos with the autopilot on, as the core does", () => {
    const snap: SnapshotEvent = { ...SNAP, autopilot: ["me/two"] };
    const waiting = buildOverview([snap], () => false, VISIBLE, NOW).attention.filter(
      (e) => e.kind !== "checks",
    );
    expect(waiting.map((e) => e.number).sort()).toEqual([3, 4, 6]);
  });

  it("counts every repo without an autopilot scope (direct mode, 'all repos')", () => {
    const o = buildOverview([{ ...SNAP, autopilot: null }], () => false, VISIBLE, NOW);
    expect(o.attention.filter((e) => e.kind !== "checks")).toHaveLength(6);
  });
});

describe("failingChecks", () => {
  const pull = (failed: PullStatus["failed_checks"], linked: number[] = []): PullStatus => ({
    number: 7,
    title: "pr",
    html_url: "https://f.test/me/one/pulls/7",
    linked_issues: linked,
    checks: "failure",
    ...(failed === undefined ? {} : { failed_checks: failed }),
    mergeable: "unknown",
  });
  const check = (name: string, url: string | null, description: string | null = null) => ({
    name,
    description,
    url,
  });

  it("names the first failed check, counts the rest and links its run", () => {
    const f = failingChecks(
      pull([
        check("ci/test", "https://ci.test/run/1", "Failing after 2m"),
        check("ci/lint", "https://ci.test/run/2"),
        check("ci/e2e", null),
      ]),
      false,
    );
    expect(f.first?.name).toBe("ci/test");
    expect(f.first?.description).toBe("Failing after 2m");
    expect(f.more).toBe(2);
    expect(f.runUrl).toBe("https://ci.test/run/1");
    expect(f.orchestrated).toBe(false);
  });

  it("falls back to the next check with a link, and to nothing", () => {
    expect(
      failingChecks(pull([check("a", null), check("b", "https://ci.test/b")]), false).runUrl,
    ).toBe("https://ci.test/b");
    const none = failingChecks(pull([check("a", null)]), false);
    expect(none.runUrl).toBeNull();
    expect(none.more).toBe(0);
  });

  it("copes with older data that names no check", () => {
    const f = failingChecks(pull(undefined), false);
    expect(f.first).toBeNull();
    expect(f.more).toBe(0);
    expect(f.runUrl).toBeNull();
  });

  it("marks a pull that closes an issue in an orchestrated repo", () => {
    expect(failingChecks(pull([], [3]), true).orchestrated).toBe(true);
    expect(failingChecks(pull([], []), true).orchestrated).toBe(false);
    expect(failingChecks(pull([], [3]), false).orchestrated).toBe(false);
  });

  it("is attached to failing-check entries only, with the repo's orchestrator state", () => {
    const failed = [check("ci/test", "https://ci.test/run/1")];
    const snap: SnapshotEvent = {
      ...SNAP,
      dashboard: [{ ...row("me/one", []), pulls: [pull(failed, [3])] }],
    };
    const active = buildOverview([snap], () => false, VISIBLE, NOW);
    expect(active.attention.find((e) => e.kind === "checks")?.failing).toEqual({
      first: failed[0],
      more: 0,
      runUrl: "https://ci.test/run/1",
      orchestrated: true,
    });
    expect(
      active.attention.filter((e) => e.kind !== "checks").every((e) => e.failing === null),
    ).toBe(true);
    const observed = buildOverview(
      [snap],
      () => false,
      [{ ...info("a", "me/one", 1), state: "observed" }],
      NOW,
    );
    expect(observed.attention.find((e) => e.kind === "checks")?.failing?.orchestrated).toBe(false);
  });
});

describe("groupAttention", () => {
  const entry = (id: string, kind: AttentionEntry["kind"]): AttentionEntry => ({
    id,
    kind,
    account: "a",
    repo: "o/r",
    number: 1,
    title: id,
    url: "u",
    since: 0,
    failing: null,
  });

  it("groups by kind, overdue before questions before checks, keeping the order inside", () => {
    const groups = groupAttention([
      entry("c1", "checks"),
      entry("q1", "question"),
      entry("o1", "overdue"),
      entry("q2", "question"),
    ]);
    expect(groups.map((g) => [g.kind, g.entries.map((e) => e.id)])).toEqual([
      ["overdue", ["o1"]],
      ["question", ["q1", "q2"]],
      ["checks", ["c1"]],
    ]);
  });

  it("leaves out kinds without entries", () => {
    expect(groupAttention([entry("q", "question")]).map((g) => g.kind)).toEqual(["question"]);
    expect(groupAttention([])).toEqual([]);
  });

  it("groups what buildOverview found for one repo", () => {
    const o = buildOverview([SNAP], () => false, null, NOW);
    const groups = groupAttention(o.attention);
    expect(groups.flatMap((g) => g.entries)).toEqual(o.attention);
  });
});
