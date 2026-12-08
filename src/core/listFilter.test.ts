import { describe, expect, it } from "vitest";
import type { QuestionBlock } from "../question/types";
import {
  activeFilterCount,
  applyDashboard,
  applyQuestions,
  defaultPrefs,
  dropStale,
  emptyFilter,
  filterQuestions,
  knownSources,
  listPrefsFromSettings,
  parseListPrefs,
  isOverdue,
  questionDeadline,
  withListPrefs,
  VIEW_CAPS,
  type ListContext,
  type ListFilter,
} from "./listFilter";
import type { AccountConfig, QuestionEntry, Settings } from "./types";

const NOW = new Date(2026, 10, 10, 12, 0, 0).getTime();
const HOUR = 3_600_000;
const iso = (msAgo: number): string => new Date(NOW - msAgo).toISOString();

const ACCOUNTS: AccountConfig[] = [
  { id: "a1", kind: "gitea", label: "NAS", base_url: "http://nas", login: "silvio" },
  { id: "a2", kind: "github", label: "GH", base_url: "https://github.com", login: "sl" },
];
const CTX: ListContext = { now: NOW, accounts: ACCOUNTS };

function block(deadline?: string): QuestionBlock {
  return {
    version: 2,
    origin: "strict",
    id: "b",
    kind: "worker",
    mention: undefined,
    addressee: undefined,
    context: [],
    deadline,
    questions: [],
  };
}

function q(
  account: string,
  repo: string,
  number: number,
  agoH: number,
  over: Partial<QuestionEntry> = {},
): { account: string; entry: QuestionEntry } {
  return {
    account,
    entry: {
      repo,
      number,
      title: `t${String(number)}`,
      url: "",
      last_commenter: "bot",
      waiting_since: iso(agoH * HOUR),
      blocks: [],
      kind: "issue",
      body: "",
      comments: [],
      ...over,
    },
  };
}

const f = (over: Partial<ListFilter>): ListFilter => ({ ...emptyFilter(), ...over });
const numbers = (items: readonly { entry: { number: number | null } }[]): (number | null)[] =>
  items.map((i) => i.entry.number);

describe("questions filter", () => {
  const items = [
    q("a1", "o/alpha", 1, 1, { blocks: [block("2026-11-09")] }), // overdue
    q("a1", "o/beta", 2, 30, { blocks: [block("2026-11-14")], kind: "pull" }), // due in a week
    q("a2", "o/alpha", 3, 24 * 10, { blocks: [block("2026-12-30")] }), // far away
    q("a2", "o/gamma", 4, 3, { last_commenter: "SL" }), // free question, answered
  ];

  it("returns everything for the empty filter", () => {
    expect(filterQuestions(items, emptyFilter(), CTX)).toHaveLength(4);
  });

  it("filters repos per account, several at once, and by account", () => {
    const repos = [
      { account_id: "a1", full_name: "o/alpha" },
      { account_id: "a2", full_name: "o/gamma" },
    ];
    expect(numbers(filterQuestions(items, f({ repos }), CTX))).toEqual([1, 4]);
    expect(numbers(filterQuestions(items, f({ accounts: ["a2"] }), CTX))).toEqual([3, 4]);
  });

  it("filters by period: today, 7 days, 30 days, custom", () => {
    expect(numbers(filterQuestions(items, f({ period: { kind: "today" } }), CTX))).toEqual([1, 4]);
    expect(numbers(filterQuestions(items, f({ period: { kind: "days", days: 7 } }), CTX))).toEqual([
      1, 2, 4,
    ]);
    expect(numbers(filterQuestions(items, f({ period: { kind: "days", days: 30 } }), CTX))).toEqual(
      [1, 2, 3, 4],
    );
    const custom = f({ period: { kind: "custom", from: "2026-10-30", to: "2026-10-31" } });
    expect(numbers(filterQuestions(items, custom, CTX))).toEqual([3]);
  });

  it("filters by status, kind, deadline and subject", () => {
    expect(numbers(filterQuestions(items, f({ status: ["answered"] }), CTX))).toEqual([4]);
    expect(numbers(filterQuestions(items, f({ status: ["open"] }), CTX))).toEqual([1, 2, 3]);
    expect(numbers(filterQuestions(items, f({ questionKind: ["free"] }), CTX))).toEqual([4]);
    expect(numbers(filterQuestions(items, f({ deadline: ["overdue"] }), CTX))).toEqual([1]);
    expect(numbers(filterQuestions(items, f({ deadline: ["week"] }), CTX))).toEqual([2]);
    expect(numbers(filterQuestions(items, f({ deadline: ["none"] }), CTX))).toEqual([4]);
    expect(numbers(filterQuestions(items, f({ deadline: ["overdue", "none"] }), CTX))).toEqual([
      1, 4,
    ]);
    expect(numbers(filterQuestions(items, f({ subject: ["pull"] }), CTX))).toEqual([2]);
  });

  it("uses the earliest deadline of several blocks", () => {
    const entry = q("a1", "o/x", 9, 1, {
      blocks: [block("2026-12-01"), block("2026-11-20"), block()],
    }).entry;
    expect(questionDeadline(entry)).toBe("2026-11-20");
    expect(questionDeadline(q("a1", "o/x", 9, 1).entry)).toBeUndefined();
  });

  it("marks a question overdue only after its deadline day ended", () => {
    const now = new Date(2026, 10, 20, 12).getTime();
    const due = (day?: string) =>
      q("a1", "o/x", 9, 1, { blocks: day === undefined ? [] : [block(day)] }).entry;
    expect(isOverdue(due("2026-11-20"), now)).toBe(false);
    expect(isOverdue(due("2026-11-19"), now)).toBe(true);
    expect(isOverdue(due(), now)).toBe(false);
  });
});

describe("questions sort", () => {
  const items = [
    q("a1", "o/beta", 1, 5, { blocks: [block("2026-11-20")] }),
    q("a1", "o/alpha", 2, 1),
    q("a1", "o/alpha", 3, 50, { blocks: [block("2026-11-12")] }),
    q("a2", "o/alpha", 4, 1, { blocks: [block("2026-11-12")] }),
  ];
  const sorted = (sort: "newest" | "oldest" | "project" | "urgency"): (number | null)[] =>
    numbers(applyQuestions(items, { filter: emptyFilter(), sort }, CTX));

  it("sorts by date", () => {
    expect(sorted("newest")).toEqual([2, 4, 1, 3]); // tie 2 and 4 keeps input order
    expect(sorted("oldest")).toEqual([3, 1, 2, 4]);
  });

  it("sorts by project, then account, then newest", () => {
    expect(sorted("project")).toEqual([2, 3, 4, 1]);
  });

  it("sorts by urgency with undated questions last and ties stable", () => {
    expect(sorted("urgency")).toEqual([3, 4, 1, 2]);
  });
});

describe("dashboard", () => {
  const rows = [
    { account: "a2", repo: "o/b" },
    { account: "a1", repo: "o/b" },
    { account: "a1", repo: "o/a" },
  ];
  it("filters and sorts by project", () => {
    const prefs = { filter: f({ accounts: ["a1"] }), sort: "project" as const };
    expect(applyDashboard(rows, prefs, CTX)).toEqual([rows[2], rows[1]]);
    expect(applyDashboard(rows, defaultPrefs("dashboard"), CTX)).toEqual([
      rows[2],
      rows[1],
      rows[0],
    ]);
  });
});

describe("stale ids", () => {
  const items = [q("a1", "o/alpha", 1, 1), q("a1", "o/beta", 2, 1)];
  const known = knownSources(ACCOUNTS, [
    {
      account: "a1",
      questions: items.map((i) => i.entry),
      dashboard: [],
      error: null,
      repos: null,
      synced: true,
    },
  ]);

  it("ignores repos and accounts that are gone instead of hiding everything", () => {
    const stale = f({
      repos: [{ account_id: "a1", full_name: "o/deleted" }],
      accounts: ["removed"],
    });
    expect(dropStale(stale, known).repos).toEqual([]);
    expect(filterQuestions(items, stale, { ...CTX, known })).toHaveLength(2);
    const mixed = f({
      repos: [
        { account_id: "a1", full_name: "o/deleted" },
        { account_id: "a1", full_name: "o/beta" },
        { account_id: "removed", full_name: "o/beta" },
      ],
    });
    expect(numbers(filterQuestions(items, mixed, { ...CTX, known }))).toEqual([2]);
  });
});

describe("saving and loading", () => {
  const settings = { schema_version: 3, accounts: [], list_prefs: {} } as unknown as Settings;

  it("old files without the field give defaults", () => {
    const old = { schema_version: 3 } as unknown as Settings;
    expect(listPrefsFromSettings(old).questions).toEqual(defaultPrefs("questions"));
    expect(listPrefsFromSettings({ list_prefs: { questions: null } }).questions).toEqual(
      defaultPrefs("questions"),
    );
  });

  it("round-trips through the settings shape (including JSON) per view", () => {
    const prefs = {
      filter: f({
        repos: [{ account_id: "a1", full_name: "o/alpha" }],
        period: { kind: "custom", from: "2026-11-01", to: null },
        deadline: ["overdue"],
        status: ["open"],
      }),
      sort: "urgency" as const,
    };
    const saved = withListPrefs(settings, "questions", prefs);
    const disk = JSON.parse(JSON.stringify(saved)) as Settings;
    const loaded = listPrefsFromSettings(disk);
    expect(loaded.questions).toEqual(prefs);
    expect(loaded.dashboard).toEqual(defaultPrefs("dashboard"));
    expect(activeFilterCount(loaded.questions.filter)).toBe(4);
  });

  it("keeps other views when one is saved", () => {
    const a = withListPrefs(settings, "questions", {
      filter: f({ status: ["open"] }),
      sort: "oldest",
    });
    const b = withListPrefs(a, "dashboard", defaultPrefs("dashboard"));
    expect(listPrefsFromSettings(b).questions.sort).toBe("oldest");
  });

  it("repairs damaged or foreign content", () => {
    const parsed = parseListPrefs("questions", {
      filter: {
        repos: [{ account_id: 1 }, "x", { account_id: "a1", full_name: "o/r" }],
        status: ["answered", "read", "bogus"],
        deadline: ["overdue"],
        period: { kind: "custom", from: "2026-11-09", to: "2026-11-01" },
      },
      sort: "bogus",
    });
    expect(parsed.filter.repos).toEqual([{ account_id: "a1", full_name: "o/r" }]);
    expect(parsed.filter.status).toEqual(["answered"]);
    expect(parsed.filter.deadline).toEqual(["overdue"]);
    expect(parsed.filter.period).toEqual({ kind: "custom", from: "2026-11-01", to: "2026-11-09" });
    expect(parsed.sort).toBe("newest");
    expect(parseListPrefs("questions", 5)).toEqual(defaultPrefs("questions"));
  });

  it("reads the former longest-wait sort as oldest first (#1066)", () => {
    expect(parseListPrefs("questions", { sort: "waiting" }).sort).toBe("oldest");
    expect(VIEW_CAPS.questions.sorts).toEqual(["newest", "oldest", "project", "urgency"]);
  });
});

describe("known repos (#134)", () => {
  const snapshot = (account: string, repos: readonly string[] | null, synced = true) => ({
    account,
    questions: [q(account, "o/busy", 1, 1).entry],
    inbox: [],
    dashboard: [],
    error: null,
    repos,
    synced,
  });

  it("lists every repo of the account, also those without items", () => {
    const known = knownSources(ACCOUNTS, [snapshot("a1", ["o/busy", "o/quiet"])]);
    expect(known.repos).toEqual([
      { account_id: "a1", full_name: "o/busy" },
      { account_id: "a1", full_name: "o/quiet" },
    ]);
    const chosen = f({ repos: [{ account_id: "a1", full_name: "o/quiet" }] });
    expect(dropStale(chosen, known).repos).toEqual(chosen.repos);
  });

  it("drops repos the listing no longer contains (deleted, access lost)", () => {
    const known = knownSources(ACCOUNTS, [snapshot("a1", ["o/busy"])]);
    const chosen = f({ repos: [{ account_id: "a1", full_name: "o/gone" }] });
    expect(dropStale(chosen, known).repos).toEqual([]);
  });

  it("leaves out repos switched off in the settings", () => {
    const off = [{ account_id: "a1", full_name: "o/quiet" }];
    const known = knownSources(ACCOUNTS, [snapshot("a1", ["o/busy", "o/quiet"])], off);
    expect(known.repos).toEqual([{ account_id: "a1", full_name: "o/busy" }]);
    expect(dropStale(f({ repos: off }), known).repos).toEqual([]);
  });

  it("keeps the saved choice of an account still waiting for its first listing", () => {
    const known = knownSources(ACCOUNTS, [snapshot("a1", null, false)]);
    expect(known.pending.has("a1")).toBe(true);
    expect(known.pending.has("a2")).toBe(true);
    const saved = f({
      repos: [
        { account_id: "a1", full_name: "o/quiet" },
        { account_id: "a2", full_name: "x/y" },
      ],
    });
    expect(dropStale(saved, known).repos).toEqual(saved.repos);
  });
});
