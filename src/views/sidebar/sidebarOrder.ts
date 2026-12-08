// The sidebar's order as other views use it (#1482): the release overview takes its rows (#1484),
// the Issues board its flat order. One source, so a repo stands in the same place everywhere and
// moves everywhere when the person sorts the sidebar. Pure, tested without the UI.

import { deriveTree, type GroupsModel, type RepoInfo } from "../../core/repoGroups";
import { ALL_OPEN, visibleRows, type SidebarRow } from "./sidebarModel";

/** What the sidebar is built from (the shared repo workspace, #492, #758). */
export interface SidebarLayout {
  readonly groups: GroupsModel;
  /** The sidebar's repo list, with the activity its "activity" sort uses. */
  readonly repos: readonly RepoInfo[];
  /** Favourite repo keys in the user's order. */
  readonly favorites: readonly string[];
}

/** A repo of another view, by the sidebar's key (`account/owner/name`). */
export interface OrderedRepo {
  readonly key: string;
  readonly accountId: string;
  readonly fullName: string;
}

/** A repo the sidebar does not list (yet): it joins the loose repos. */
function infoOf(repo: OrderedRepo): RepoInfo {
  const slash = repo.fullName.indexOf("/");
  return {
    key: repo.key,
    account: repo.accountId,
    forge: "",
    kind: "gitea",
    owner: slash === -1 ? "" : repo.fullName.slice(0, slash),
    name: slash === -1 ? repo.fullName : repo.fullName.slice(slash + 1),
    fullName: repo.fullName,
    state: "observed",
    activity: null,
  };
}

/**
 * The sidebar's rows (`deriveTree` + `visibleRows`: favourites, nested groups, sort mode, owners
 * of loose repos) with everything open and the hidden repos included, as hiding is only for the
 * sidebar; the sidebar's own filters do not apply. Repos of `extra` the sidebar does not list
 * join the loose repos. A favourite stands twice, on top and in its place, as in the sidebar.
 */
export function sidebarRows(
  layout: SidebarLayout,
  extra: readonly OrderedRepo[] = [],
): SidebarRow[] {
  const listed = new Set(layout.repos.map((r) => r.key));
  const infos = [...layout.repos, ...extra.filter((r) => !listed.has(r.key)).map(infoOf)];
  return visibleRows(deriveTree(layout.groups, infos), ALL_OPEN, {
    favorites: layout.favorites,
    sort: layout.groups.sort,
    showHidden: true,
  });
}

/** The repo keys in the sidebar's order, each once: a favourite in its place on top. */
export function sidebarOrder(layout: SidebarLayout, extra: readonly OrderedRepo[] = []): string[] {
  const keys = new Set<string>();
  for (const row of sidebarRows(layout, extra)) if (row.kind === "repo") keys.add(row.repo.key);
  return [...keys];
}

/** `repos` in the sidebar's order (`sidebarOrder`); a new array, `repos` stays as it is. */
export function inSidebarOrder<T>(
  repos: readonly T[],
  repoOf: (item: T) => OrderedRepo,
  layout: SidebarLayout,
): T[] {
  const rank = new Map(sidebarOrder(layout, repos.map(repoOf)).map((key, i) => [key, i]));
  const at = (item: T) => rank.get(repoOf(item).key) ?? rank.size;
  return [...repos].sort((a, b) => at(a) - at(b));
}
