import { describe, expect, it } from "vitest";
import type { RepoCounts, SnapshotEvent } from "../core/types";
import {
  applyProgress,
  emptyLoad,
  expectAccounts,
  freshnessByKey,
  loadProgress,
  pendingKeys,
  repoFreshness,
  takeSnapshot,
  rowsLoading,
  rowsLoadingFor,
  withEarlier,
  withRow,
  type LoadState,
} from "./loading";
import type { StartView } from "./startView";

const row = (full_name: string): RepoCounts => ({ full_name, counts: [] }) as unknown as RepoCounts;

function snap(account: string, over: Partial<SnapshotEvent> = {}): SnapshotEvent {
  return {
    account,
    questions: [],
    dashboard: [],
    error: null,
    repos: null,
    synced: false,
    ...over,
  };
}

const earlier: StartView = {
  version: 1,
  savedAt: 1_000,
  accounts: [
    { id: "a", kind: "gitea", label: "A", base_url: "https://a.example", login: "x" },
    { id: "b", kind: "github", label: "B", base_url: "https://b.example", login: "x" },
  ] as unknown as StartView["accounts"],
  snapshots: [
    snap("a", { repos: ["o/one", "o/two"], dashboard: [row("o/one")], synced: true }),
    snap("b", { repos: ["p/three"], synced: true }),
  ],
  readModel: [],
  counts: { questions: 4, total: 4, unseen: 0 },
  releases: null,
};

const fromEarlier = (load: LoadState = emptyLoad): LoadState => ({
  ...load,
  fromEarlier: new Set(["a", "b"]),
});

describe("loadProgress (#940)", () => {
  it("knows nothing before the core's first answer: not complete, total unknown", () => {
    const p = loadProgress(emptyLoad, null, []);
    expect(p.complete).toBe(false);
    expect(p.total).toBeNull();
    expect(p.unknownAccounts).toBeGreaterThan(0);
  });

  it("takes the total from earlier before the core answered, never 0", () => {
    const p = loadProgress(fromEarlier(), earlier, earlier.snapshots);
    expect(p).toMatchObject({ complete: false, total: 3, loaded: 0, fromEarlier: true });
  });

  it("keeps the total unknown while an account's repos are not listed", () => {
    const load = expectAccounts(emptyLoad, ["a", "c"]);
    const p = loadProgress(load, null, []);
    expect(p.total).toBeNull();
    expect(p.unknownAccounts).toBe(2);
    expect(p.complete).toBe(false);
  });

  it("counts repos as they arrive, and is complete only once every account answered", () => {
    let load = expectAccounts(emptyLoad, ["a", "b"]);
    load = applyProgress(load, { account: "a", listed: ["o/one", "o/two"], repo: null, row: null });
    load = applyProgress(load, { account: "b", listed: ["p/three"], repo: null, row: null });
    load = applyProgress(load, { account: "a", listed: null, repo: "o/one", row: null });
    expect(loadProgress(load, null, [])).toMatchObject({ total: 3, loaded: 1, complete: false });

    let shown: SnapshotEvent[] = [];
    ({ snapshots: shown, load } = takeSnapshot(
      shown,
      load,
      snap("a", { repos: ["o/one", "o/two"], synced: true }),
    ));
    expect(loadProgress(load, null, shown)).toMatchObject({ loaded: 2, complete: false });

    ({ snapshots: shown, load } = takeSnapshot(
      shown,
      load,
      snap("b", { repos: ["p/three"], synced: true }),
    ));
    expect(loadProgress(load, null, shown)).toMatchObject({ total: 3, loaded: 3, complete: true });
  });

  it("an account whose poll failed has answered: it does not block 'Synced' forever", () => {
    let load = expectAccounts(emptyLoad, ["a"]);
    ({ load } = takeSnapshot([], load, snap("a", { error: "timeout", synced: true })));
    expect(loadProgress(load, null, []).complete).toBe(true);
  });

  it("is complete at once without any account", () => {
    expect(loadProgress(expectAccounts(emptyLoad, []), null, []).complete).toBe(true);
  });
});

describe("takeSnapshot (#940)", () => {
  it("an unsynced snapshot never replaces the data from earlier", () => {
    const load = fromEarlier(expectAccounts(emptyLoad, ["a", "b"]));
    const out = takeSnapshot(earlier.snapshots, load, snap("a"));
    expect(out.snapshots.find((s) => s.account === "a")?.repos).toEqual(["o/one", "o/two"]);
    expect(out.load.fromEarlier.has("a")).toBe(true);
    expect(out.load.answered.has("a")).toBe(false);
  });

  it("a failed first poll keeps the data from earlier, still marked, with the error and cause", () => {
    const load = fromEarlier(expectAccounts(emptyLoad, ["a", "b"]));
    const out = takeSnapshot(
      earlier.snapshots,
      load,
      snap("a", {
        error: "the server is unreachable",
        cause: { code: "unreachable" },
        synced: true,
      }),
    );
    const a = out.snapshots.find((s) => s.account === "a");
    expect(a?.dashboard).toHaveLength(1);
    expect(a?.error).toBe("the server is unreachable");
    expect(a?.cause).toEqual({ code: "unreachable" });
    expect(out.load.answered.has("a")).toBe(true);
    expect(out.load.fromEarlier.has("a")).toBe(true);
  });

  it("a synced snapshot replaces the earlier one and makes it fresh", () => {
    const load = fromEarlier(expectAccounts(emptyLoad, ["a", "b"]));
    const out = takeSnapshot(
      earlier.snapshots,
      load,
      snap("a", { repos: ["o/one"], dashboard: [], synced: true }),
    );
    expect(out.snapshots.find((s) => s.account === "a")?.repos).toEqual(["o/one"]);
    expect(out.load.fromEarlier.has("a")).toBe(false);
  });

  it("rows that arrived repo by repo stay until the account's own snapshot carries rows", () => {
    const shown = withRow([snap("c")], "c", row("q/four"));
    const out = takeSnapshot(shown, emptyLoad, snap("c"));
    expect(out.snapshots[0]?.dashboard.map((d) => d.full_name)).toEqual(["q/four"]);
  });
});

describe("repoFreshness (#940)", () => {
  it("is pending (unknown), not empty, until the repo or its account answered", () => {
    const load = expectAccounts(emptyLoad, ["c"]);
    expect(repoFreshness(load, null, "c", "q/four")).toBe("pending");
    const done = applyProgress(load, { account: "c", listed: null, repo: "q/four", row: null });
    expect(repoFreshness(done, null, "c", "q/four")).toBe("fresh");
  });

  it("is 'earlier' for a repo the view from earlier knows, until its account answered", () => {
    const load = fromEarlier(expectAccounts(emptyLoad, ["a", "b"]));
    expect(repoFreshness(load, earlier, "a", "o/two")).toBe("earlier");
    const { load: next } = takeSnapshot(earlier.snapshots, load, snap("a", { synced: true }));
    expect(repoFreshness(next, earlier, "a", "o/two")).toBe("fresh");
  });

  it("an account the core does not poll has nothing to wait for", () => {
    const load = expectAccounts(emptyLoad, ["a"]);
    expect(repoFreshness(load, null, "worker", "w/x")).toBe("fresh");
  });

  it("pendingKeys names only the repos not known yet", () => {
    const load = fromEarlier(expectAccounts(emptyLoad, ["a", "b", "c"]));
    const map = freshnessByKey(load, earlier, [
      { key: "a/o/one", account: "a", fullName: "o/one" },
      { key: "c/q/four", account: "c", fullName: "q/four" },
    ]);
    expect([...pendingKeys(map)]).toEqual(["c/q/four"]);
  });
});

describe("withEarlier (#940)", () => {
  const none = {
    loaded: false,
    earlier: null as StartView | null,
    accounts: [] as StartView["accounts"],
    snapshots: [] as readonly SnapshotEvent[],
    load: emptyLoad,
  };

  it("shows the view from earlier although the core's empty first answer came first", () => {
    // The core answered before its first poll: accounts expected, nothing answered yet.
    const live = { ...none, loaded: true, load: expectAccounts(emptyLoad, ["a", "b"]) };
    const shown = withEarlier(live, earlier);
    expect(shown.snapshots.map((x) => x.account)).toEqual(["a", "b"]);
    expect([...shown.load.fromEarlier]).toEqual(["a", "b"]);
    expect(loadProgress(shown.load, shown.earlier, shown.snapshots).fromEarlier).toBe(true);
    expect(repoFreshness(shown.load, shown.earlier, "a", "o/one")).toBe("earlier");
  });

  it("replaces the core's unsynced, empty event with the data from earlier", () => {
    // `get_snapshots` names every account before its first poll, unsynced and empty.
    const live = {
      ...none,
      loaded: true,
      snapshots: [snap("a", { synced: false }), snap("b", { synced: false, repos: ["o/new"] })],
      load: expectAccounts(emptyLoad, ["a", "b"]),
    };
    const shown = withEarlier(live, earlier);
    expect(shown.snapshots.map((x) => x.account)).toEqual(["a", "b"]);
    expect(shown.snapshots[0]?.dashboard).toEqual(earlier.snapshots[0]?.dashboard);
    expect(shown.snapshots[1]?.repos).toEqual(["o/new"]);
    expect([...shown.load.fromEarlier]).toEqual(["a", "b"]);
  });

  it("keeps an account that already answered and drops one removed meanwhile", () => {
    const fresh = snap("a", { repos: ["o/one"], synced: true });
    const state = {
      ...none,
      loaded: true,
      accounts: earlier.accounts.slice(0, 1),
      snapshots: [fresh],
      load: { ...expectAccounts(emptyLoad, ["a"]), answered: new Set(["a"]) },
    };
    const shown = withEarlier(state, earlier);
    expect(shown.snapshots).toEqual([fresh]);
    expect(shown.load.fromEarlier.size).toBe(0);
  });
});

describe("rows that are not read yet (#1421)", () => {
  it("count as loading only while the account has no rows", () => {
    expect(rowsLoadingFor(snap("a", { synced: true, rows_pending: true }))).toBe(true);
    expect(rowsLoadingFor(snap("a", { rows_pending: true, dashboard: [row("o/one")] }))).toBe(
      false,
    );
    expect(rowsLoadingFor(snap("a", { synced: true }))).toBe(false);
    expect(rowsLoadingFor(undefined)).toBe(false);
    expect(rowsLoading([snap("a"), snap("b", { rows_pending: true })])).toBe(true);
  });

  it("keep the rows from earlier until the account's own rows arrive", () => {
    const load = fromEarlier(expectAccounts(emptyLoad, ["a", "b"]));
    const first = snap("a", { repos: ["o/one", "o/two"], synced: true, rows_pending: true });
    const taken = takeSnapshot(earlier.snapshots, load, first);
    const a = taken.snapshots.find((x) => x.account === "a");
    expect(a?.dashboard).toEqual([row("o/one")]);
    expect(taken.load.answered.has("a")).toBe(true);
    const rows = snap("a", { repos: ["o/one", "o/two"], synced: true, dashboard: [] });
    const later = takeSnapshot(taken.snapshots, taken.load, rows);
    expect(later.snapshots.find((x) => x.account === "a")?.dashboard).toEqual([]);
  });
});
