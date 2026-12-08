// Release planning as a tree (#337): the sidebar's structure (#1484) → repo → one node per open
// release (the next one first, then the later ones in their order) and "Ohne Release" with the
// repo's open issues in no release → the issues, the finished ones behind one "N erledigt" node
// per release. A repo without any release lists its issues directly. Everything below the
// sidebar's sections starts closed. Pure: grouping, the nodes of a repo, defaults, the remembered
// open state and the tree keys are tested without the UI.

import type { SidebarRow } from "../sidebar/sidebarModel";
import { sidebarRows, type SidebarLayout } from "../sidebar/sidebarOrder";
import type { IssueModel, PlannedRelease, ReleaseItem } from "../../core/types";
import { isDone, type ReleaseRepoView } from "./release";
import { memberRows } from "./releaseMembers";

/** Open items (open, in progress) first; finished ones (merged, closed) separately. */
export interface SplitItems {
  readonly active: readonly ReleaseItem[];
  readonly done: readonly ReleaseItem[];
}

/** Keeps the given order within both parts. */
export function splitDone(items: readonly ReleaseItem[]): SplitItems {
  const active: ReleaseItem[] = [];
  const done: ReleaseItem[] = [];
  for (const item of items) (isDone(item.state) ? done : active).push(item);
  return { active, done };
}

/** A node that holds others, named and ordered exactly like its row in the sidebar (#1484). */
export interface ReleaseSection {
  readonly kind: "section";
  /** Tree node id. */
  readonly id: string;
  /** The sidebar row it mirrors: the favourites, a user group, or the owner of loose repos. */
  readonly section: "favorites" | "group" | "owner";
  /** The group's or owner's name; empty for the favourites. */
  readonly name: string;
  /** The owner's account, shown when the same owner name exists on another account. */
  readonly account: string | null;
  readonly children: readonly ReleaseNode[];
  /** Every repo below it, at any depth, in tree order. */
  readonly repos: readonly ReleaseRepoView[];
}

/** A repo with release work, under the name the sidebar gives it there. */
interface ReleaseRepoLeaf {
  readonly kind: "repo";
  readonly repo: ReleaseRepoView;
  /** `name`, or `owner/name` where the sidebar shows the owner. */
  readonly display: string;
}

export type ReleaseNode = ReleaseSection | ReleaseRepoLeaf;

export interface ReleaseTree {
  /** The top level: sections and repos with planning on, in the sidebar's order. */
  readonly nodes: readonly ReleaseNode[];
  /** Repos with release work: issues in a release. */
  readonly planned: number;
}

export const FAVORITES_NODE = "release-favorites";
export const releaseGroupNode = (id: string): string => `release-group:${id}`;
export const releaseOwnerNode = (account: string, owner: string): string =>
  `release-owner:${account}/${owner}`;
export const releaseRepoNode = (key: string): string => `release-repo:${key}`;
/**
 * An open release of a repo by its milestone id, so it keeps its open state when it becomes the
 * next one; `null` for the next release before it has a version (`release:next` alone).
 */
export const releaseBranchNode = (key: string, id: number | null): string =>
  `release-rel:${key}:${id === null ? "next" : String(id)}`;
/** "Ohne Release" of a repo: its open issues in no release. */
export const releaseLooseNode = (key: string): string => `release-loose:${key}`;
/** "N erledigt" of one release (`branch`: its node id). */
export const releaseDoneNode = (branch: string): string => `release-done:${branch}`;
/** "N abgeschlossen" of a repo (#1419): its closed releases, listed on demand. */
export const releaseClosedNode = (key: string): string => `release-closed:${key}`;
export const releaseClosedItemNode = (key: string, id: number): string =>
  `release-closed-item:${key}:${String(id)}`;
/** One row of a release's list with its dependencies, indented below it (#1824). */
export interface ItemEntry {
  readonly item: ReleaseItem;
  readonly children: readonly ReleaseItem[];
}

export interface SplitEntries {
  readonly active: readonly ItemEntry[];
  readonly done: readonly ItemEntry[];
  /** Finished rows, for the "N erledigt" node. */
  readonly doneCount: number;
}

/**
 * A release's items as the tree lists them: every row with its dependencies below it (#1824);
 * open rows first, finished ones behind "N erledigt". The dependencies go where their row goes.
 */
export function itemEntries(items: readonly ReleaseItem[]): SplitEntries {
  const active: ItemEntry[] = [];
  const done: ItemEntry[] = [];
  for (const row of memberRows(items)) {
    (isDone(row.item.state) ? done : active).push({ item: row.item, children: row.children });
  }
  return { active, done, doneCount: done.length };
}

/** Node ids of `entries` in document order: each row, then the rows below it. */
export function entryNodes(key: string, entries: readonly ItemEntry[]): string[] {
  const itemNode = (item: ReleaseItem) => `release-item:${key}#${String(item.number)}`;
  return entries.flatMap((entry) => [itemNode(entry.item), ...entry.children.map(itemNode)]);
}

/** The repo's releases after the next one (rule 6), in planning order. */
export function laterReleases(repo: ReleaseRepoView): readonly PlannedRelease[] {
  return (repo.releases ?? []).filter((r) => r.next !== true);
}

/** A repo has release work: its next release has items, or a later release has. */
export function hasReleaseWork(repo: ReleaseRepoView): boolean {
  return repo.items.length > 0 || laterReleases(repo).some((r) => r.items.length > 0);
}

/** An open release below its repo, with the issues it lists. */
export interface ReleaseBranch {
  readonly kind: "release";
  /** Tree node id ([`releaseBranchNode`]). */
  readonly id: string;
  /** `null`: the next release before it has a version (its scope set by `release:next`). */
  readonly release: PlannedRelease | null;
  readonly next: boolean;
  readonly items: readonly ReleaseItem[];
}

/** "Ohne Release": the repo's open issues no release holds or lists. */
export interface LooseBranch {
  readonly kind: "loose";
  readonly id: string;
  readonly items: readonly ReleaseItem[];
}

export interface RepoBranches {
  /** The open releases: the next one first, then the later ones in their planning order. */
  readonly releases: readonly ReleaseBranch[];
  /**
   * "Ohne Release", last; `null` while the repo has no release (its issues are listed directly)
   * and while its open issues are not known yet.
   */
  readonly loose: LooseBranch | null;
  /** The issues listed right below the repo: its open issues while it has no release. */
  readonly direct: readonly ReleaseItem[];
}

/**
 * The children of a repo node: one node per open release, the next one first (the one without a
 * version too, while `release:next` gives it issues), then "Ohne Release" with every open issue in
 * no release, so every open issue of the repo is found below it. Without any release there is
 * nothing to tell apart: the issues stand directly below the repo, without a lone "Ohne Release".
 */
export function repoBranches(repo: ReleaseRepoView): RepoBranches {
  const releases: ReleaseBranch[] = [];
  const next = repo.releases?.find((r) => r.next === true);
  if (next !== undefined || repo.items.length > 0) {
    releases.push({
      kind: "release",
      id: releaseBranchNode(repo.key, next?.id ?? null),
      release: next ?? null,
      next: true,
      items: repo.items,
    });
  }
  for (const release of laterReleases(repo)) {
    releases.push({
      kind: "release",
      id: releaseBranchNode(repo.key, release.id),
      release,
      next: false,
      items: release.items,
    });
  }
  const loose = repo.loose;
  if (releases.length === 0) return { releases, loose: null, direct: loose ?? [] };
  return {
    releases,
    loose:
      loose === undefined ? null : { kind: "loose", id: releaseLooseNode(repo.key), items: loose },
    direct: [],
  };
}

/** The issues of the repo its open releases hold or list, by number (the same repo's only). */
function listedNumbers(repo: ReleaseRepoView): ReadonlySet<number> {
  const numbers = new Set<number>();
  const all = [...repo.items, ...laterReleases(repo).flatMap((r) => r.items)];
  for (const item of all) if (item.repo === undefined) numbers.add(item.number);
  return numbers;
}

/**
 * The issues "Ohne Release" lists: the board's open issues of the repo (`issues`) that no open
 * release holds or lists below a member, as release rows (in progress or open, with the same
 * repo's open issues they wait for), placed by the board's score. `undefined` while the board
 * does not know the repo's issues yet.
 */
export function looseItems(
  repo: ReleaseRepoView,
  issues: readonly IssueModel[] | null,
): readonly ReleaseItem[] | undefined {
  if (issues === null) return undefined;
  const listed = listedNumbers(repo);
  const open = new Set(issues.map((i) => i.number));
  const prefix = `${repo.fullName}#`;
  const ranked = [...issues].sort((a, b) => b.score - a.score || a.number - b.number);
  const queue = new Map(ranked.map((issue, index) => [issue.number, index]));
  return issues
    .filter((issue) => !listed.has(issue.number))
    .map((issue): ReleaseItem => {
      const blockers = issue.dependencies
        .filter((d) => d.startsWith(prefix))
        .map((d) => Number(d.slice(prefix.length)))
        .filter((n) => Number.isInteger(n) && open.has(n));
      const place = queue.get(issue.number);
      return {
        number: issue.number,
        title: issue.title,
        html_url: issue.html_url,
        state:
          issue.readiness === "in-progress" || issue.readiness === "in-review"
            ? "in-progress"
            : "open",
        // No release holds it: the reason stays unused, the row says so by its place.
        reason: "label",
        ...(blockers.length === 0 ? {} : { blockers }),
        ...(issue.labels.length === 0 ? {} : { labels: issue.labels }),
        ...(place === undefined ? {} : { queue: place }),
      };
    });
}

/** The repo with its "Ohne Release" issues from the board's `issues` ([`looseItems`]). */
export function withLoose(
  repo: ReleaseRepoView,
  issues: readonly IssueModel[] | null,
): ReleaseRepoView {
  const loose = looseItems(repo, issues);
  if (loose !== undefined) return { ...repo, loose };
  if (repo.loose === undefined) return repo;
  const rest: { -readonly [K in keyof ReleaseRepoView]?: ReleaseRepoView[K] } = { ...repo };
  delete rest.loose;
  return rest as ReleaseRepoView;
}

type NodeRow = SidebarRow & { readonly kind: "favorites" | "group" | "owner" };

function sectionOf(row: NodeRow, children: readonly ReleaseNode[]): ReleaseSection {
  const repos = children.flatMap((c) => (c.kind === "repo" ? [c.repo] : c.repos));
  const base = { kind: "section", children, repos } as const;
  if (row.kind === "favorites") {
    return { ...base, id: FAVORITES_NODE, section: "favorites", name: "", account: null };
  }
  if (row.kind === "group") {
    return {
      ...base,
      id: releaseGroupNode(row.groupId),
      section: "group",
      name: row.name,
      account: null,
    };
  }
  return {
    ...base,
    id: releaseOwnerNode(row.account, row.owner),
    section: "owner",
    name: row.owner,
    account: row.showAccount || row.owner === "" ? row.account : null,
  };
}

/**
 * The release repos in the sidebar's structure (#1484), built from the sidebar's own rows
 * (`deriveTree` + `visibleRows`: favourites, nested groups, sort mode, owners of loose repos),
 * everything open and hidden repos included, as hiding is only for the sidebar. Cut down to what
 * has planning on; sections left empty drop out. The sidebar lists a favourite twice (on top and
 * in its place); here the whole repo would show twice, so it stands only on top. A repo with
 * nothing planned stands in its place too, its open issues below it.
 */
export function buildReleaseTree(
  repos: readonly ReleaseRepoView[],
  layout: SidebarLayout,
): ReleaseTree {
  const byKey = new Map(repos.map((r) => [r.key, r]));
  const rows = sidebarRows(layout, repos);
  const top: ReleaseNode[] = [];
  const stack: { readonly row: NodeRow; readonly children: ReleaseNode[] }[] = [];
  const seen = new Set<string>();
  let planned = 0;
  const into = (): ReleaseNode[] => stack[stack.length - 1]?.children ?? top;
  const close = (level: number) => {
    for (
      let open = stack.at(-1);
      open !== undefined && open.row.level >= level;
      open = stack.at(-1)
    ) {
      stack.pop();
      const node = sectionOf(open.row, open.children);
      if (node.repos.length > 0) into().push(node);
    }
  };
  for (const row of rows) {
    close(row.level);
    if (row.kind !== "repo") {
      stack.push({ row, children: [] });
      continue;
    }
    const repo = byKey.get(row.repo.key);
    // Favourites come first in the rows: their copy is the one that stays.
    if (repo === undefined || seen.has(repo.key)) continue;
    seen.add(repo.key);
    if (hasReleaseWork(repo)) planned += 1;
    into().push({ kind: "repo", repo, display: row.showOwner ? row.repo.fullName : row.repo.name });
  }
  close(0);
  return { nodes: top, planned };
}

/** Explicit choices per node; a node without one uses its default. */
export type ReleaseOpenState = Readonly<Record<string, boolean>>;

export const RELEASE_OPEN_KEY = "gitoodo.releaseTree";

/**
 * The sidebar's sections start open; everything below them starts closed: each repo is one calm
 * row, and its releases, "Ohne Release", the finished items and the closed releases open on
 * demand.
 */
export function releaseDefaultOpen(id: string): boolean {
  return (
    id === FAVORITES_NODE || id.startsWith("release-group:") || id.startsWith("release-owner:")
  );
}

export function releaseNodeOpen(id: string, state: ReleaseOpenState): boolean {
  return state[id] ?? releaseDefaultOpen(id);
}

export function setReleaseOpen(
  state: ReleaseOpenState,
  id: string,
  open: boolean,
): ReleaseOpenState {
  return { ...state, [id]: open };
}

/** The stored choices; anything unreadable counts as "no choice yet". */
export function parseReleaseOpen(raw: string | null): ReleaseOpenState {
  if (raw === null) return {};
  try {
    const value: unknown = JSON.parse(raw);
    if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
    const out: Record<string, boolean> = {};
    for (const [key, open] of Object.entries(value as Record<string, unknown>)) {
      if (typeof open === "boolean") out[key] = open;
    }
    return out;
  } catch {
    return {};
  }
}

/** A visible tree node as the keys see it, in document order. */
export interface TreeKeyNode {
  readonly id: string;
  readonly level: number;
  /** `null` for a leaf. */
  readonly expanded: boolean | null;
}

export type TreeKeyMove =
  { readonly focus: number } | { readonly toggle: string; readonly open: boolean } | null;

/**
 * The tree keys of the WAI-ARIA tree pattern over the visible nodes of any depth: Up/Down step,
 * Home/End jump to the ends; the key toward the reading direction (Right, or Left in RTL) opens a
 * closed node or enters an open one, the other key closes an open node or goes to the parent.
 * Enter and Space are left to the row (open or toggle).
 */
export function treeKeyStep(
  key: string,
  nodes: readonly TreeKeyNode[],
  index: number,
  rtl = false,
): TreeKeyMove {
  const node = nodes[index];
  if (node === undefined) return null;
  const last = nodes.length - 1;
  switch (key) {
    case "ArrowDown":
      return { focus: Math.min(index + 1, last) };
    case "ArrowUp":
      return { focus: Math.max(index - 1, 0) };
    case "Home":
      return { focus: 0 };
    case "End":
      return { focus: last };
  }
  const forward = rtl ? "ArrowLeft" : "ArrowRight";
  const back = rtl ? "ArrowRight" : "ArrowLeft";
  if (key === forward) {
    if (node.expanded === false) return { toggle: node.id, open: true };
    if (node.expanded === true && nodes[index + 1]?.level === node.level + 1) {
      return { focus: index + 1 };
    }
    return null;
  }
  if (key === back) {
    if (node.expanded === true) return { toggle: node.id, open: false };
    for (let i = index - 1; i >= 0; i--) {
      if ((nodes[i]?.level ?? 0) < node.level) return { focus: i };
    }
  }
  return null;
}
