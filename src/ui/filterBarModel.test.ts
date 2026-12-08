import { describe, expect, it } from "vitest";
import {
  activeFilterCount,
  emptyFilter,
  type KnownSources,
  type ListFilter,
} from "../core/listFilter";
import {
  activeGroups,
  clearAll,
  clearGroup,
  closesOnFocusMove,
  filterCount,
  firstBadDate,
  headCount,
  readDateInput,
  repoOptions,
  searchRepos,
  tallyRepos,
  toggle,
  toggleRepo,
  uniqueRepos,
  visibleGroups,
} from "./filterBarModel";

const many = { repos: 3, accounts: 2, reasons: 2 };
const few = { repos: 1, accounts: 1, reasons: 0 };

function filter(patch: Partial<ListFilter>): ListFilter {
  return { ...emptyFilter(), ...patch };
}

describe("visibleGroups", () => {
  it("offers only the groups of the view", () => {
    expect(visibleGroups("questions", many, emptyFilter())).toEqual([
      "repos",
      "accounts",
      "period",
      "status",
      "questionKind",
      "deadline",
      "subject",
    ]);
    expect(visibleGroups("dashboard", many, emptyFilter())).toEqual(["repos", "accounts"]);
  });

  it("hides data groups without a real choice unless a value is set", () => {
    expect(visibleGroups("dashboard", few, emptyFilter())).toEqual([]);
    expect(visibleGroups("dashboard", few, filter({ accounts: ["a"] }))).toEqual(["accounts"]);
  });
});

describe("activeGroups", () => {
  it("lists the set groups the view offers, in menu order", () => {
    const f = filter({
      subject: ["pull"],
      period: { kind: "today" },
      questionKind: ["free"],
    });
    expect(activeGroups("questions", f)).toEqual(["period", "questionKind", "subject"]);
    expect(activeGroups("dashboard", f)).toEqual([]);
  });

  it("counts a custom period with both ends open as inactive (#1370)", () => {
    const open = filter({ period: { kind: "custom", from: null, to: null } });
    expect(activeGroups("questions", open)).toEqual([]);
    expect(activeFilterCount(open)).toBe(0);
    const from = filter({ period: { kind: "custom", from: "2026-11-01", to: null } });
    expect(activeGroups("questions", from)).toEqual(["period"]);
    expect(activeFilterCount(from)).toBe(1);
    const to = filter({ period: { kind: "custom", from: null, to: "2026-11-30" } });
    expect(activeGroups("questions", to)).toEqual(["period"]);
  });
});

describe("readDateInput (#1370)", () => {
  it("keeps a complete date", () => {
    expect(readDateInput({ value: "2026-11-23", validity: { badInput: false } })).toEqual({
      value: "2026-11-23",
      invalid: false,
    });
  });

  it("leaves an emptied field open without a mark", () => {
    expect(readDateInput({ value: "", validity: { badInput: false } })).toEqual({
      value: null,
      invalid: false,
    });
  });

  it("marks an incomplete or impossible date and leaves the end open", () => {
    expect(readDateInput({ value: "", validity: { badInput: true } })).toEqual({
      value: null,
      invalid: true,
    });
  });
});

describe("firstBadDate (#1370)", () => {
  it("names the first refused date field, none when every field is complete or empty", () => {
    const ok = { id: "from", validity: { badInput: false } };
    const bad = { id: "to", validity: { badInput: true } };
    expect(firstBadDate([ok, bad])).toBe(bad);
    expect(firstBadDate([ok])).toBeUndefined();
    expect(firstBadDate<typeof ok>([])).toBeUndefined();
  });
});

describe("clearGroup and clearAll", () => {
  it("resets one group and keeps the others", () => {
    const f = filter({ status: ["open"], period: { kind: "days", days: 7 } });
    expect(clearGroup(f, "period")).toEqual(filter({ status: ["open"] }));
    expect(clearGroup(f, "status")).toEqual(filter({ period: { kind: "days", days: 7 } }));
    expect(clearAll()).toEqual(emptyFilter());
  });
});

describe("toggle", () => {
  it("adds missing values and removes present ones", () => {
    expect(toggle(["open"], "answered")).toEqual(["open", "answered"]);
    expect(toggle(["open", "answered"], "open")).toEqual(["answered"]);
  });

  it("toggles repos by account and name", () => {
    const x = { account_id: "a", full_name: "o/x" };
    const xb = { account_id: "b", full_name: "o/x" };
    expect(toggleRepo([x], xb)).toEqual([x, xb]);
    expect(toggleRepo([x, xb], { ...x })).toEqual([xb]);
  });

  it("dedupes repos in first-seen order", () => {
    const x = { account_id: "a", full_name: "o/x" };
    const y = { account_id: "a", full_name: "o/y" };
    expect(uniqueRepos([y, x, { ...y }])).toEqual([y, x]);
  });
});

describe("filterCount", () => {
  it("shows shown of total only while a filter is active", () => {
    expect(filterCount(3, 10, 0)).toBeNull();
    expect(filterCount(3, 10, 2)).toEqual({ shown: 3, total: 10 });
    expect(filterCount(0, 10, 1)).toEqual({ shown: 0, total: 10 });
  });
});

describe("headCount", () => {
  const items = [
    { id: 1, open: true },
    { id: 2, open: true },
    { id: 3, open: false },
    { id: 4, open: true },
  ];
  const isOpen = (item: { open: boolean }) => item.open;
  const repoFilter = filter({ repos: [{ account_id: "a", full_name: "o/x" }] });

  it("is the plain total without a filter", () => {
    expect(headCount("questions", emptyFilter(), items, items, isOpen)).toEqual({
      kind: "total",
      total: 3,
    });
  });

  it("is shown of total while a filter is active, counting only what the head counts", () => {
    const shown = items.filter((i) => i.id !== 2);
    expect(headCount("questions", repoFilter, items, shown, isOpen)).toEqual({
      kind: "filtered",
      shown: 2,
      total: 3,
    });
    expect(headCount("questions", repoFilter, items, [])).toEqual({
      kind: "filtered",
      shown: 0,
      total: 4,
    });
  });

  it("goes back to the plain total once the filter is reset", () => {
    expect(headCount("questions", clearAll(), items, items, isOpen).kind).toBe("total");
    expect(headCount("questions", clearGroup(repoFilter, "repos"), items, items).kind).toBe(
      "total",
    );
  });

  it("ignores filter groups the view does not offer", () => {
    const statusOnly = filter({ status: ["open"] });
    expect(headCount("dashboard", statusOnly, items, items.slice(0, 1)).kind).toBe("total");
  });
});

describe("repo options (#134)", () => {
  const ref = (account_id: string, full_name: string) => ({ account_id, full_name });
  const known: KnownSources = {
    accounts: new Set(["a1", "a2"]),
    pending: new Set(),
    repos: [ref("a1", "o/zeta"), ref("a1", "o/Alpha"), ref("a2", "x/quiet"), ref("a1", "o/beta")],
  };

  it("offers every known repo, busy ones first with their count, quiet ones after", () => {
    const tallies = tallyRepos(["o/zeta", "o/beta", "o/zeta"], (name) => ref("a1", name));
    expect(repoOptions(known, tallies)).toEqual([
      { repo: ref("a1", "o/beta"), count: 1 },
      { repo: ref("a1", "o/zeta"), count: 2 },
      { repo: ref("a1", "o/Alpha"), count: 0 },
      { repo: ref("a2", "x/quiet"), count: 0 },
    ]);
  });

  it("does not depend on the current items", () => {
    expect(repoOptions(known, []).map((o) => o.repo)).toEqual([
      ref("a1", "o/Alpha"),
      ref("a1", "o/beta"),
      ref("a1", "o/zeta"),
      ref("a2", "x/quiet"),
    ]);
  });

  it("keeps a chosen repo of a known account, drops one of an unknown account", () => {
    const options = repoOptions(known, [], [ref("a2", "x/later"), ref("gone", "x/y")]);
    expect(options.map((o) => o.repo)).toContainEqual(ref("a2", "x/later"));
    expect(options.map((o) => o.repo)).not.toContainEqual(ref("gone", "x/y"));
  });

  it("sums weights per repo", () => {
    const rows = [
      { repo: "o/a", open: 3 },
      { repo: "o/a", open: 2 },
      { repo: "o/b", open: 0 },
    ];
    expect(
      tallyRepos(
        rows,
        (r) => ref("a1", r.repo),
        (r) => r.open,
      ),
    ).toEqual([
      { repo: ref("a1", "o/a"), count: 5 },
      { repo: ref("a1", "o/b"), count: 0 },
    ]);
  });

  it("searches labels case-insensitively and ignores blanks", () => {
    const options = repoOptions(known, []);
    const label = (r: { full_name: string }) => r.full_name;
    expect(searchRepos(options, "  ALP ", label).map((o) => o.repo)).toEqual([
      ref("a1", "o/Alpha"),
    ]);
    expect(searchRepos(options, "", label)).toHaveLength(4);
    expect(searchRepos(options, "nothing", label)).toEqual([]);
  });
});

describe("closesOnFocusMove (#1068)", () => {
  it("closes the menu when the focus leaves it for the chips or the list", () => {
    expect(closesOnFocusMove("elsewhere")).toBe(true);
  });

  it("keeps it open inside the menu, on its own toggle and for an unknown target", () => {
    expect(closesOnFocusMove("panel")).toBe(false);
    expect(closesOnFocusMove("toggle")).toBe(false);
    expect(closesOnFocusMove("unknown")).toBe(false);
  });
});
