import { describe, expect, it } from "vitest";
import { emptyModel, type GroupsModel, type RepoInfo } from "../../core/repoGroups";
import type { RepoModel } from "../../core/types";
import { inSidebarOrder, sidebarOrder, type OrderedRepo, type SidebarLayout } from "./sidebarOrder";

function info(key: string, activity: number | null = null): RepoInfo {
  const [account = "", owner = "", name = ""] = key.split("/");
  return {
    key,
    account,
    forge: "forge.example",
    kind: "gitea",
    owner,
    name,
    fullName: `${owner}/${name}`,
    state: "active",
    activity,
  };
}

function layout(
  groups: GroupsModel,
  repos: readonly string[],
  favorites: readonly string[] = [],
): SidebarLayout {
  return { groups, repos: repos.map((k) => info(k)), favorites };
}

const groups = (sort: GroupsModel["sort"], order: readonly string[] = []): GroupsModel => ({
  version: 1,
  order,
  sort,
  groups: [
    { id: "g", name: "Work", repos: ["acc/o/zeta", "acc/o/beta"] },
    { id: "inner", name: "Inner", repos: ["acc/o/omega"], parent: "g" },
  ],
});

const SIDEBAR = ["acc/o/alpha", "acc/o/beta", "acc/o/gamma", "acc/o/omega", "acc/o/zeta"];

describe("sidebarOrder (#1482)", () => {
  it("lists the groups first (a nested group ahead of its parent's repos), then the loose repos", () => {
    expect(sidebarOrder(layout(groups("manual", ["acc/o/gamma", "acc/o/alpha"]), SIDEBAR))).toEqual(
      ["acc/o/omega", "acc/o/zeta", "acc/o/beta", "acc/o/gamma", "acc/o/alpha"],
    );
  });

  it("follows the chosen sort", () => {
    expect(sidebarOrder(layout(groups("alphabetical"), SIDEBAR))).toEqual([
      "acc/o/omega",
      "acc/o/beta",
      "acc/o/zeta",
      "acc/o/alpha",
      "acc/o/gamma",
    ]);
  });

  it("puts the favourites on top in their order and lists each repo once", () => {
    const order = sidebarOrder(layout(groups("manual"), SIDEBAR, ["acc/o/gamma", "acc/o/beta"]));
    expect(order).toEqual([
      "acc/o/gamma",
      "acc/o/beta",
      "acc/o/omega",
      "acc/o/zeta",
      "acc/o/alpha",
    ]);
  });

  it("adds repos the sidebar does not list (a hidden account) to the loose ones, in the sort", () => {
    const extra: OrderedRepo[] = [{ key: "acc/o/aaa", accountId: "acc", fullName: "o/aaa" }];
    const alphabetical: GroupsModel = { ...emptyModel(), sort: "alphabetical" };
    expect(sidebarOrder(layout(alphabetical, ["acc/o/b", "acc/o/a"]), extra)).toEqual([
      "acc/o/a",
      "acc/o/aaa",
      "acc/o/b",
    ]);
  });
});

describe("inSidebarOrder", () => {
  const model = (fullName: string, state: RepoModel["state"]): RepoModel => ({
    account_id: "acc",
    full_name: fullName,
    state,
    issues: [],
  });
  const repoOf = (r: RepoModel): OrderedRepo => ({
    key: `acc/${r.full_name}`,
    accountId: r.account_id,
    fullName: r.full_name,
  });

  it("keeps the live order of loose repos while the manual order does not name them", () => {
    expect(sidebarOrder(layout(emptyModel(), ["acc/o/b", "acc/o/a"]))).toEqual([
      "acc/o/b",
      "acc/o/a",
    ]);
  });

  it("orders the board's repos like the sidebar, whatever order and state they come in", () => {
    // The read model lists active repos first; the sidebar's order ignores the state (#1109).
    const repos = [
      model("o/gamma", "active"),
      model("o/zeta", "paused"),
      model("o/beta", "active"),
    ];
    const sorted = inSidebarOrder(repos, repoOf, layout(groups("manual"), SIDEBAR));
    expect(sorted.map((r) => r.full_name)).toEqual(["o/zeta", "o/beta", "o/gamma"]);
    const paused = repos.map((r) =>
      r.full_name === "o/beta" ? { ...r, state: "paused" as const } : r,
    );
    expect(
      inSidebarOrder(paused, repoOf, layout(groups("manual"), SIDEBAR)).map((r) => r.full_name),
    ).toEqual(["o/zeta", "o/beta", "o/gamma"]);
  });
});
