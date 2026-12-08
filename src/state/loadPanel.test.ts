import { describe, expect, it } from "vitest";
import type { AccountConfig, SnapshotEvent } from "../core/types";
import { applyProgress, emptyLoad, expectAccounts, loadProgress, takeSnapshot } from "./loading";
import type { LoadState } from "./loading";
import { SLOW_AFTER_MS, panelModel, shortName } from "./loadPanel";

const accounts = [
  { id: "a", kind: "gitea", label: "Forgejo", base_url: "https://a.example", login: "x" },
  { id: "b", kind: "github", label: "GitHub", base_url: "https://b.example", login: "x" },
] as unknown as AccountConfig[];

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

const listed = (account: string, names: string[]) => ({
  account,
  listed: names,
  repo: null,
  row: null,
});
const reading = (account: string, repo: string, pass: "questions" | "issues" = "issues") => ({
  account,
  listed: null,
  reading: repo,
  pass,
  repo: null,
  row: null,
});
const through = (account: string, repo: string, failed = false) => ({
  account,
  listed: null,
  repo,
  row: null,
  failed,
});

function model(load: LoadState, now = 0, snapshots: SnapshotEvent[] = []) {
  return panelModel({
    load,
    progress: loadProgress(load, null, snapshots),
    accounts,
    snapshots,
    now,
  });
}

describe("panelModel (#940)", () => {
  it("walks the phases: accounts, lists, repos, questions", () => {
    expect(model(emptyLoad).phase).toBe("accounts");
    expect(model(emptyLoad).step).toEqual({ kind: "accounts" });

    let load = expectAccounts(emptyLoad, ["a", "b"]);
    expect(model(load).phase).toBe("lists");
    expect(model(load).step).toEqual({ kind: "list", account: "Forgejo" });

    load = applyProgress(load, listed("a", ["o/one", "o/two"]), 0);
    load = applyProgress(load, listed("b", ["p/three"]), 0);
    load = applyProgress(load, reading("a", "o/one"), 0);
    const reads = model(load);
    expect(reads.phase).toBe("repos");
    expect(reads.step).toEqual({ kind: "read", repo: "o/one", pass: "issues", more: 0 });

    load = applyProgress(load, through("a", "o/one"), 10);
    load = applyProgress(load, through("a", "o/two"), 10);
    load = applyProgress(load, through("b", "p/three"), 10);
    expect(model(load).phase).toBe("questions");
    expect(model(load).step).toEqual({ kind: "questions" });
  });

  it("counts the repos through against the listed total", () => {
    let load = expectAccounts(emptyLoad, ["a", "b"]);
    load = applyProgress(load, listed("a", ["o/one", "o/two"]), 0);
    expect(model(load).total).toBeNull();
    load = applyProgress(load, listed("b", ["p/three", "p/four"]), 0);
    load = applyProgress(load, through("a", "o/one"), 0);
    const m = model(load);
    expect(m.total).toBe(4);
    expect(m.done).toBe(1);
  });

  it("stays in the lists phase while one account's list is open, naming the reads", () => {
    let load = expectAccounts(emptyLoad, ["a", "b"]);
    load = applyProgress(load, listed("a", ["o/one"]), 0);
    load = applyProgress(load, reading("a", "o/one"), 0);
    const m = model(load);
    expect(m.phase).toBe("lists");
    expect(m.total).toBeNull();
    expect(m.step).toMatchObject({ kind: "read", repo: "o/one" });
  });

  it("names the longest-running read and how many run alongside", () => {
    let load = expectAccounts(emptyLoad, ["a", "b"]);
    load = applyProgress(load, listed("a", ["o/one"]), 0);
    load = applyProgress(load, listed("b", ["p/three"]), 0);
    load = applyProgress(load, reading("b", "p/three", "questions"), 100);
    load = applyProgress(load, reading("a", "o/one"), 200);
    expect(model(load, 300).step).toEqual({
      kind: "read",
      repo: "p/three",
      pass: "questions",
      more: 1,
    });
  });

  it("says when a repo answers slowly, by its short name", () => {
    let load = expectAccounts(emptyLoad, ["a"]);
    load = applyProgress(load, listed("a", ["acme/shop"]), 0);
    load = applyProgress(load, reading("a", "acme/shop", "questions"), 1_000);
    expect(model(load, 1_000 + SLOW_AFTER_MS - 1).slow).toBeNull();
    // The second pass over the same repo keeps its start.
    load = applyProgress(load, reading("a", "acme/shop", "issues"), 4_000);
    expect(model(load, 1_000 + SLOW_AFTER_MS).slow).toBe("shop");
    load = applyProgress(load, through("a", "acme/shop"), 7_000);
    expect(model(load, 7_000).slow).toBeNull();
  });

  it("names a failed repo and goes on counting the others", () => {
    let load = expectAccounts(emptyLoad, ["a"]);
    load = applyProgress(load, listed("a", ["o/one", "o/two"]), 0);
    load = applyProgress(load, through("a", "o/one", true), 0);
    load = applyProgress(load, reading("a", "o/two"), 0);
    const m = model(load);
    expect(m.failure).toEqual({ kind: "repo", repo: "o/one" });
    expect(m.done).toBe(1);
    expect(m.step).toMatchObject({ kind: "read", repo: "o/two" });
  });

  it("names a failed account by its label while the other goes on", () => {
    let load = expectAccounts(emptyLoad, ["a", "b"]);
    load = applyProgress(load, listed("b", ["p/three"]), 0);
    const failed = snap("a", { error: "unreachable", synced: true });
    const taken = takeSnapshot([], load, failed);
    load = applyProgress(taken.load, reading("b", "p/three"), 0);
    const m = model(load, 0, taken.snapshots);
    expect(m.failure).toEqual({ kind: "account", account: "Forgejo" });
    expect(m.step).toMatchObject({ kind: "read", repo: "p/three" });
  });

  it("drops an account's read once it answered", () => {
    let load = expectAccounts(emptyLoad, ["a"]);
    load = applyProgress(load, reading("a", "o/one"), 0);
    load = takeSnapshot([], load, snap("a", { synced: true, repos: ["o/one"] })).load;
    expect(load.reading.size).toBe(0);
  });

  it("shortens owner/name", () => {
    expect(shortName("acme/shop")).toBe("shop");
    expect(shortName("plain")).toBe("plain");
  });
});
