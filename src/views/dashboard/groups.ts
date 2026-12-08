// Grouped "Leitstand" (#193): the open issues of the shown rows, grouped by status, repo or
// account; which grouping and which groups are folded is remembered; tree-style keyboard steps.

import type {
  AccountConfig,
  IssueState,
  PullStatus,
  QuestionEntry,
  Settings,
  SnapshotEvent,
} from "../../core/types";
import {
  pullVerdict,
  type DashboardRow,
  type HeadlinePart,
  type PullItem,
  type PullVerdict,
} from "./model";

/** "counts" is the repo × label table of #85; "signal" the "Braucht dich" view of #194. */
export type GroupBy = "signal" | "status" | "repo" | "account" | "counts";

export const GROUP_BYS: readonly GroupBy[] = ["signal", "status", "repo", "account", "counts"];

/** Groupings that `groupItems` builds; "signal" has its own in ./signals. */
export type ListGroupBy = Exclude<GroupBy, "counts" | "signal">;

/** Most urgent first: what waits for the user, then what is stuck, then what moves. */
const STATUS_ORDER: readonly IssueState[] = [
  "needs_user",
  "blocked",
  "in_review",
  "in_progress",
  "open",
];

export interface IssueItem {
  /** Stable across syncs: account, repo and number. */
  readonly key: string;
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly url: string;
  readonly status: IssueState;
  readonly stale: boolean;
  /** The linked open pull request that needs the most attention, if any. */
  readonly pull: { readonly pull: PullStatus; readonly verdict: PullVerdict } | null;
  /** The issue is an open question; it opens in the answer view instead of the browser. */
  readonly question: boolean;
  /** Logins the issue is assigned to (#195); empty for events from older versions. */
  readonly assignees: readonly string[];
  /** The question was already answered in the app (it stays open until the agent reads it). */
  readonly answered: boolean;
  /** Label names and the start of the description, for the search; absent in older events. */
  readonly labels?: readonly string[];
  readonly body?: string;
}

const VERDICT_RANK: readonly PullVerdict[] = [
  "failing",
  "conflict",
  "running",
  "blocked",
  "open",
  "ready",
];

function worstPull(pulls: readonly PullStatus[], number: number): IssueItem["pull"] {
  let worst: IssueItem["pull"] = null;
  for (const pull of pulls) {
    if (!pull.linked_issues.includes(number)) continue;
    const verdict = pullVerdict(pull);
    if (worst === null || VERDICT_RANK.indexOf(verdict) < VERDICT_RANK.indexOf(worst.verdict)) {
      worst = { pull, verdict };
    }
  }
  return worst;
}

/** The open issues of `rows` in row order, each with its worst linked PR and question flag. */
export function issueItems(
  rows: readonly DashboardRow[],
  snapshots: readonly SnapshotEvent[],
  isAnswered: (account: string, entry: QuestionEntry) => boolean = () => false,
): IssueItem[] {
  const questions = new Map<string, boolean>();
  for (const snapshot of snapshots) {
    for (const q of snapshot.questions) {
      questions.set(
        `${snapshot.account}\u0000${q.repo}\u0000${String(q.number)}`,
        isAnswered(snapshot.account, q),
      );
    }
  }
  return rows.flatMap((row) =>
    row.issues.map((issue) => {
      const key = `${row.key}\u0000${String(issue.number)}`;
      return {
        key,
        account: row.account,
        repo: row.repo,
        number: issue.number,
        title: issue.title,
        url: issue.html_url,
        status: issue.status.status,
        stale: issue.stale,
        pull: worstPull(row.pulls, issue.number),
        question: questions.has(key),
        assignees: issue.assignees ?? [],
        answered: questions.get(key) === true,
        labels: issue.labels ?? [],
        body: issue.body ?? "",
      };
    }),
  );
}

export interface IssueGroup {
  /** Stable within one grouping: the status, `account\0repo` or the account id. */
  readonly key: string;
  readonly kind: Exclude<GroupBy, "counts">;
  /** Status value, signal kind, repo full name or account id; the view turns it into a name. */
  readonly value: string;
  readonly account: string | null;
  readonly items: readonly IssueItem[];
}

const urgency = (status: IssueState) => STATUS_ORDER.indexOf(status);

/**
 * Groups `items` (in row order). Status groups follow `STATUS_ORDER`, repo groups the row order,
 * account groups the account order. Inside a status group items keep the row order; inside repo
 * and account groups the most urgent come first. Empty groups are left out.
 */
export function groupItems(
  items: readonly IssueItem[],
  by: ListGroupBy,
  accounts: readonly AccountConfig[],
): IssueGroup[] {
  const groups = new Map<string, { value: string; account: string | null; items: IssueItem[] }>();
  const keyOf = (item: IssueItem) => {
    if (by === "status") return item.status;
    if (by === "account") return item.account;
    return `${item.account}\u0000${item.repo}`;
  };
  for (const item of items) {
    const key = keyOf(item);
    let group = groups.get(key);
    if (group === undefined) {
      group = {
        value: by === "status" ? item.status : by === "account" ? item.account : item.repo,
        account: by === "status" ? null : item.account,
        items: [],
      };
      groups.set(key, group);
    }
    group.items.push(item);
  }
  const list = [...groups.entries()].map(([key, g]) => ({ key, kind: by, ...g }));
  if (by === "status") {
    list.sort((a, b) => urgency(a.value as IssueState) - urgency(b.value as IssueState));
    return list;
  }
  if (by === "account") {
    const order = (id: string) => {
      const i = accounts.findIndex((a) => a.id === id);
      return i === -1 ? accounts.length : i;
    };
    list.sort((a, b) => order(a.value) - order(b.value));
  }
  return list.map((group) => ({
    ...group,
    items: group.items
      .map((item, index) => ({ item, index }))
      .sort((a, b) => urgency(a.item.status) - urgency(b.item.status) || a.index - b.index)
      .map(({ item }) => item),
  }));
}

export interface PullGroup {
  /** `account\0repo`, stable across syncs. */
  readonly key: string;
  readonly account: string;
  readonly repo: string;
  readonly items: readonly PullItem[];
}

/**
 * Groups open pull requests (already sorted most urgent first) by repo. A repo's place is that of
 * its most urgent pull request, so the repo with a red gate leads; items keep their order.
 */
export function groupPulls(items: readonly PullItem[]): PullGroup[] {
  const groups = new Map<string, { account: string; repo: string; items: PullItem[] }>();
  for (const item of items) {
    const key = `${item.account}\u0000${item.repo}`;
    let group = groups.get(key);
    if (group === undefined) {
      group = { account: item.account, repo: item.repo, items: [] };
      groups.set(key, group);
    }
    group.items.push(item);
  }
  return [...groups.entries()].map(([key, g]) => ({ key, ...g }));
}

/** Fold state of the open pull requests section: the whole section and its repo groups. */
export interface PullPrefs {
  readonly folded: boolean;
  readonly collapsed: readonly string[];
}

export interface GroupPrefs {
  readonly by: GroupBy;
  /** Folded group keys per grouping. */
  readonly collapsed: Readonly<Record<Exclude<GroupBy, "counts">, readonly string[]>>;
  readonly pulls: PullPrefs;
}

export const DEFAULT_GROUP_PREFS: GroupPrefs = {
  by: "status",
  collapsed: { signal: [], status: [], repo: [], account: [] },
  pulls: { folded: false, collapsed: [] },
};

const STORAGE_KEY = "gitoodo.dashboard.groups";

function strings(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
}

/** Reads stored prefs; anything unknown or broken falls back to the defaults. */
export function parseGroupPrefs(raw: string | null): GroupPrefs {
  if (raw === null) return DEFAULT_GROUP_PREFS;
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    return DEFAULT_GROUP_PREFS;
  }
  return groupPrefsOf(data);
}

function groupPrefsOf(data: unknown): GroupPrefs {
  if (typeof data !== "object" || data === null) return DEFAULT_GROUP_PREFS;
  const record = data as { by?: unknown; collapsed?: unknown; pulls?: unknown };
  const by = GROUP_BYS.find((g) => g === record.by) ?? DEFAULT_GROUP_PREFS.by;
  const collapsed = (
    typeof record.collapsed === "object" && record.collapsed !== null ? record.collapsed : {}
  ) as Record<string, unknown>;
  const pulls = (
    typeof record.pulls === "object" && record.pulls !== null ? record.pulls : {}
  ) as Record<string, unknown>;
  return {
    by,
    collapsed: {
      signal: strings(collapsed["signal"]),
      status: strings(collapsed["status"]),
      repo: strings(collapsed["repo"]),
      account: strings(collapsed["account"]),
    },
    pulls: { folded: pulls["folded"] === true, collapsed: strings(pulls["collapsed"]) },
  };
}

/**
 * The prefs saved in the settings file (`list_prefs.dashboard_groups`), which survives a restart
 * on every platform (#337); `null` when none were saved yet (the local copy then stays).
 */
export function groupPrefsFromSettings(settings: Pick<Settings, "list_prefs">): GroupPrefs | null {
  const raw = settings.list_prefs?.["dashboard_groups"];
  return raw === undefined || raw === null ? null : groupPrefsOf(raw);
}

/** The settings with the dashboard group prefs replaced; everything else is untouched. */
export function withGroupPrefs(settings: Settings, prefs: GroupPrefs): Settings {
  return {
    ...settings,
    list_prefs: { ...settings.list_prefs, dashboard_groups: groupPrefsOf(prefs) },
  };
}

/** Local copy for the first frame; the settings file is the record. */
export function loadGroupPrefs(): GroupPrefs {
  try {
    return parseGroupPrefs(window.localStorage.getItem(STORAGE_KEY));
  } catch {
    return DEFAULT_GROUP_PREFS;
  }
}

export function saveGroupPrefs(prefs: GroupPrefs): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Storage blocked: the choice then holds only for this session.
  }
}

/** Folds or unfolds one group of the current grouping. */
export function toggleGroup(prefs: GroupPrefs, key: string, expand: boolean): GroupPrefs {
  if (prefs.by === "counts") return prefs;
  const current = prefs.collapsed[prefs.by].filter((k) => k !== key);
  return {
    ...prefs,
    collapsed: { ...prefs.collapsed, [prefs.by]: expand ? current : [...current, key] },
  };
}

/** Folds or unfolds the pull requests section (`key` null) or one of its repo groups. */
export function togglePulls(prefs: GroupPrefs, key: string | null, expand: boolean): GroupPrefs {
  if (key === null) return { ...prefs, pulls: { ...prefs.pulls, folded: !expand } };
  const current = prefs.pulls.collapsed.filter((k) => k !== key);
  return {
    ...prefs,
    pulls: { ...prefs.pulls, collapsed: expand ? current : [...current, key] },
  };
}

/** One visible node of the grouped list: a group header or an item of an unfolded group. */
export interface TreeNode {
  readonly kind: "group" | "item";
  readonly group: string;
  /** Only meaningful for headers. */
  readonly expanded: boolean;
}

export type TreeMove =
  { readonly focus: number } | { readonly toggle: string; readonly expand: boolean } | null;

/**
 * Tree keys over the visible nodes: Up/Down (k/j) step, Home/End jump to the ends,
 * PageUp/PageDown jump between group headers. The key toward the reading direction (Right/l, or
 * Left in RTL) unfolds a header or enters its first item; the opposite key folds a header or goes
 * from an item to its header. Enter and Space work natively on the buttons.
 */
export function treeStep(
  key: string,
  nodes: readonly TreeNode[],
  index: number,
  rtl = false,
): TreeMove {
  const node = nodes[index];
  if (node === undefined) return null;
  const last = nodes.length - 1;
  const forward = rtl ? ["ArrowLeft", "l"] : ["ArrowRight", "l"];
  const back = rtl ? ["ArrowRight", "h"] : ["ArrowLeft", "h"];
  switch (key) {
    case "ArrowDown":
    case "j":
      return { focus: Math.min(index + 1, last) };
    case "ArrowUp":
    case "k":
      return { focus: Math.max(index - 1, 0) };
    case "Home":
      return { focus: 0 };
    case "End":
      return { focus: last };
    case "PageDown": {
      const next = nodes.findIndex((n, i) => i > index && n.kind === "group");
      return { focus: next === -1 ? last : next };
    }
    case "PageUp": {
      for (let i = index - 1; i >= 0; i--) if (nodes[i]?.kind === "group") return { focus: i };
      return { focus: 0 };
    }
  }
  if (forward.includes(key)) {
    if (node.kind !== "group") return null;
    if (!node.expanded) return { toggle: node.group, expand: true };
    return nodes[index + 1]?.kind === "item" ? { focus: index + 1 } : null;
  }
  if (back.includes(key)) {
    if (node.kind === "group") return node.expanded ? { toggle: node.group, expand: false } : null;
    for (let i = index - 1; i >= 0; i--) if (nodes[i]?.kind === "group") return { focus: i };
  }
  return null;
}

/**
 * The sentence above the grouped list (#337): blocked and in-progress counts by the same status
 * the groups and the "Braucht dich" counters use, so an issue waiting for the user is not also
 * called blocked there; otherwise the shown total, or "quiet".
 */
export function itemHeadline(items: readonly IssueItem[]): HeadlinePart[] {
  const blocked = items.filter((item) => item.status === "blocked").length;
  const inProgress = items.filter((item) => item.status === "in_progress").length;
  const parts: HeadlinePart[] = [];
  if (blocked > 0) parts.push({ kind: "blocked", count: blocked });
  if (inProgress > 0) parts.push({ kind: "inProgress", count: inProgress });
  if (parts.length > 0) return parts;
  return [items.length > 0 ? { kind: "open", count: items.length } : { kind: "quiet" }];
}
