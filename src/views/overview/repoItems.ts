// Issues and pull requests of one repository for the repo page (#492): the full open list the
// search and the count chips narrow. Pure; the data is what the sync already holds (dashboard
// rows with labels and the start of the description, questions, the orchestrator's read model and
// the dispatcher's workers), so typing never sends a request. Done items (closed issues, merged
// or closed pulls) come a forge page at a time (`useClosedItems`): the "done" chip shows them,
// a search covers them too, and without either the list stays on open work.
//
// "In progress" follows the dispatcher's one rule (#783, `Lease::holds`): in a repo the
// orchestrator works on, an issue is in progress only while a listed worker runs on it or a lease
// still holds it. An in-progress label without either is a leftover and counts apart.

import { leaseElsewhere } from "../../core/lease";
import { repoKey } from "../../core/repoGroups";
import type {
  ChecksState,
  HostWait,
  IssueKind,
  IssueState,
  OrphanMark,
  OverlapWait,
  RepoModel,
  SnapshotEvent,
} from "../../core/types";
import type { WorkKind } from "../../ui/WorkKindMark";
import { partitionQueue, repoQueue } from "../dashboard/workerGrid";

/** The one count chip an item belongs to; `closed` is the "done" chip, last in the line. */
export type Bucket =
  "inProgress" | "review" | "blocked" | "open" | "leftBehind" | "pulls" | "closed";

/** Chip order of the summary line's open work; the "done" chip follows them. */
export const BUCKETS: readonly Exclude<Bucket, "closed">[] = [
  "inProgress",
  "review",
  "blocked",
  "open",
  "leftBehind",
  "pulls",
];

export interface RepoItem {
  /** `i:<n>` or `p:<n>`: GitLab numbers issues and merge requests independently. */
  readonly id: string;
  readonly kind: IssueKind;
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly url: string;
  readonly labels: readonly string[];
  readonly body: string;
  readonly assignees: readonly string[];
  readonly bucket: Bucket;
  /** The issue's own status; `null` for pulls. */
  readonly status: IssueState | null;
  /** Epoch ms of the newest movement; 0 when unknown. */
  readonly updated: number;
  /** Checks of a pull; `null` for issues. */
  readonly checks: ChecksState | null;
  /** The read model's dispatch score; 0 outside the orchestrator. */
  readonly score: number;
  /** 1-based place in the active dispatch queue (`partitionQueue(repoQueue(...)).next`). */
  readonly queuePlace?: number;
  /** What a queued issue waits for (triage, resolver, or a worker slot). */
  readonly queueKind?: WorkKind;
  /** 1-based place among queued issues waiting on an unavailable machine. */
  readonly machinePlace?: number;
  /** Ready and free, but held back outside the active release focus (#1442). */
  readonly outsideFocus?: boolean;
  /** Manually boosted ahead of other ready issues (#352). */
  readonly boosted?: boolean;
  /** Part of the next release's scope. */
  readonly nextRelease?: boolean;
  /** Why a ready issue waits for a machine, if any. */
  readonly hostWait?: HostWait | null;
  /** Waiting on a running branch that touches the same files (#1576). */
  readonly overlapWait?: OverlapWait | null;
  /** Done items: epoch ms of closing or merging. */
  readonly closedAt?: number;
  /** Done pulls: merged, not closed unmerged. */
  readonly merged?: boolean;
  /**
   * An open pull of a person that Gitoodo does not look after (no care label, no worker's pull),
   * in a repository the orchestrator works on: the row offers the handover (#2374).
   */
  readonly outsideCare?: boolean;
  /** What the dispatcher did with it as an orphaned pull request (#2604): adopted, asked, left. */
  readonly orphan?: OrphanMark;
}

export interface RepoItemsInput {
  readonly snapshots: readonly SnapshotEvent[];
  readonly account: string;
  readonly repo: string;
  readonly readModel: readonly RepoModel[];
  /** Issue keys (`account/owner/name#n`) of the workers the dispatcher lists. */
  readonly running: ReadonlySet<string>;
  readonly now: number;
}

const parseTime = (iso: string | null | undefined): number => {
  if (iso === null || iso === undefined) return 0;
  const at = Date.parse(iso);
  return Number.isNaN(at) ? 0 : at;
};

const LABEL_BUCKET: Readonly<Record<IssueState, Bucket>> = {
  in_progress: "inProgress",
  in_review: "review",
  blocked: "blocked",
  open: "open",
  needs_user: "open",
};

/** The open issues and pulls of `account`/`repo`, issues first, each by number. */
export function repoItems(input: RepoItemsInput): RepoItem[] {
  const { account, repo, now } = input;
  const snap = input.snapshots.find((s) => s.account === account);
  const row = snap?.dashboard.find((r) => r.full_name === repo);
  if (row === undefined) return [];
  const model = input.readModel.find((m) => m.account_id === account && m.full_name === repo);
  // Only where the orchestrator works do leases and workers decide; elsewhere the label is all.
  const orchestrated = model !== undefined && model.state !== "observed" && model.state !== "off";
  const issueModels = new Map((model?.issues ?? []).map((i) => [i.number, i]));
  const key = repoKey(account, repo);
  const partitioned = orchestrated
    ? partitionQueue(repoQueue(input.readModel, { account, repo }))
    : null;
  const nextPlaces = new Map(
    (partitioned?.next ?? []).map((entry, index) => [entry.number, { place: index + 1, entry }]),
  );
  const machinePlaces = new Map(
    (partitioned?.machines ?? []).map((entry, index) => [
      entry.number,
      { place: index + 1, entry },
    ]),
  );

  const items: RepoItem[] = [];
  for (const issue of row.issues ?? []) {
    const own = issueModels.get(issue.number);
    const working =
      input.running.has(`${key}#${String(issue.number)}`) ||
      leaseElsewhere(own?.lease, now) !== null;
    const label = LABEL_BUCKET[issue.status.status];
    let bucket = label;
    if (orchestrated) {
      if (working) bucket = "inProgress";
      else if (label === "inProgress") bucket = "leftBehind";
    }
    const nextEntry = nextPlaces.get(issue.number);
    const machineEntry = machinePlaces.get(issue.number);
    const queued = nextEntry?.entry ?? machineEntry?.entry;
    const outsideFocus =
      orchestrated &&
      own?.readiness === "ready" &&
      (own.lease ?? null) === null &&
      own.triage_waiting === undefined &&
      own.outside_focus === true;
    items.push({
      id: `i:${String(issue.number)}`,
      kind: "issue",
      account,
      repo,
      number: issue.number,
      title: issue.title,
      url: issue.html_url,
      labels: issue.labels ?? own?.labels ?? [],
      body: issue.body ?? "",
      assignees: issue.assignees ?? [],
      bucket,
      status: issue.status.status,
      updated: parseTime(issue.last_movement),
      checks: null,
      score: own?.score ?? 0,
      ...(nextEntry === undefined ? {} : { queuePlace: nextEntry.place }),
      ...(queued === undefined ? {} : { queueKind: queued.kind }),
      ...(machineEntry === undefined ? {} : { machinePlace: machineEntry.place }),
      ...(outsideFocus ? { outsideFocus: true } : {}),
      ...(own?.boosted === true ? { boosted: true } : {}),
      ...(own?.next_release === true ? { nextRelease: true } : {}),
      ...(own?.host_wait === undefined ? {} : { hostWait: own.host_wait }),
      ...(own?.overlap_wait === undefined ? {} : { overlapWait: own.overlap_wait }),
    });
  }
  for (const pull of row.pulls) {
    items.push({
      id: `p:${String(pull.number)}`,
      kind: "pull",
      account,
      repo,
      number: pull.number,
      title: pull.title,
      url: pull.html_url,
      labels: pull.labels ?? [],
      body: pull.body ?? "",
      assignees: [],
      bucket: "pulls",
      status: null,
      updated: parseTime(pull.updated_at),
      checks: pull.checks,
      score: 0,
      ...(orchestrated && pull.outside_care === true ? { outsideCare: true } : {}),
      ...(pull.orphan === undefined ? {} : { orphan: pull.orphan }),
    });
  }
  return items;
}

export type BucketCounts = Readonly<Record<Bucket, number>>;

export function countBuckets(items: readonly RepoItem[]): BucketCounts {
  const counts: Record<Bucket, number> = {
    inProgress: 0,
    review: 0,
    blocked: 0,
    open: 0,
    leftBehind: 0,
    pulls: 0,
    closed: 0,
  };
  for (const item of items) counts[item.bucket] += 1;
  return counts;
}

/** Search words: lower case, split on white space, empty ones dropped. */
export function queryWords(query: string): string[] {
  return query
    .toLocaleLowerCase()
    .split(/\s+/)
    .filter((w) => w !== "");
}

/**
 * Whether `item` matches every word of the search: in the title, a label, the description or
 * the number (`12` or `#12`; `#12` matches only the number). Case does not matter.
 */
export function matchesItem(item: RepoItem, words: readonly string[]): boolean {
  if (words.length === 0) return true;
  const number = String(item.number);
  const text = `${item.title}\n${item.labels.join("\n")}\n${item.body}`.toLocaleLowerCase();
  return words.every((word) => {
    const digits = word.startsWith("#") ? word.slice(1) : word;
    if (/^\d+$/.test(digits) && digits === number) return true;
    return !word.startsWith("#") && text.includes(word);
  });
}

export type SortKey = "queue" | "updated" | "created" | "number" | "priority";

export const SORT_KEYS: readonly SortKey[] = ["queue", "updated", "created", "number", "priority"];

/**
 * Work-order tier (#2410): what the autopilot takes next first (active queue, then ready outside
 * focus, then waiting on an unavailable machine), followed by currently running work, what waits
 * for a person or has failing checks, reviews/pulls, leftovers, blocked and other open issues.
 */
function workOrderTier(item: RepoItem): number {
  if (item.bucket === "closed") return 10;
  if (item.queuePlace !== undefined) return 0;
  if (item.outsideFocus === true) return 1;
  if (item.machinePlace !== undefined) return 2;
  if (item.bucket === "inProgress") return 3;
  if (item.status === "needs_user") return 4;
  if (item.checks === "failure") return 5;
  if (item.bucket === "review" || item.bucket === "pulls") return 6;
  if (item.bucket === "leftBehind") return 7;
  if (item.bucket === "blocked") return 8;
  return 9;
}

/** What holds work up first: open questions, failing checks, blocked, then the rest. */
function urgency(item: RepoItem): number {
  if (item.bucket === "closed") return 7;
  if (item.status === "needs_user") return 0;
  if (item.checks === "failure") return 1;
  switch (item.bucket) {
    case "blocked":
      return 2;
    case "leftBehind":
      return 3;
    case "inProgress":
      return 4;
    case "review":
    case "pulls":
      return 5;
    default:
      return 6;
  }
}

/** The newest movement; for a done item, when it was closed. */
const moved = (item: RepoItem): number => item.closedAt ?? item.updated;

/** 1 for done items: they follow the open work whatever the sort. */
const doneRank = (item: RepoItem): number => (item.bucket === "closed" ? 1 : 0);

/**
 * Sorted copy, open work before done items. `queue` follows the autopilot's processing order
 * ("what comes next"); `created` is newest first by number, which grows with creation on every
 * forge; `priority` puts what holds work up first, then the dispatch score, then the newest
 * movement.
 */
export function sortItems(items: readonly RepoItem[], by: SortKey): RepoItem[] {
  const byNumber = (a: RepoItem, b: RepoItem) =>
    a.number - b.number || (a.kind === b.kind ? 0 : a.kind === "issue" ? -1 : 1);
  const copy = [...items];
  switch (by) {
    case "queue":
      return copy.sort((a, b) => {
        const tierDiff = workOrderTier(a) - workOrderTier(b);
        if (tierDiff !== 0) return tierDiff;
        if (a.queuePlace !== undefined && b.queuePlace !== undefined) {
          return a.queuePlace - b.queuePlace;
        }
        if (a.machinePlace !== undefined && b.machinePlace !== undefined) {
          return a.machinePlace - b.machinePlace;
        }
        if (a.bucket === "closed") return moved(b) - moved(a) || byNumber(b, a);
        return (
          Number(b.boosted === true) - Number(a.boosted === true) ||
          Number(b.nextRelease === true) - Number(a.nextRelease === true) ||
          b.score - a.score ||
          (a.outsideFocus === true || a.bucket === "blocked"
            ? byNumber(a, b)
            : moved(b) - moved(a) || byNumber(b, a))
        );
      });
    case "updated":
      return copy.sort(
        (a, b) => doneRank(a) - doneRank(b) || moved(b) - moved(a) || byNumber(b, a),
      );
    case "created":
      return copy.sort((a, b) => doneRank(a) - doneRank(b) || byNumber(b, a));
    case "number":
      return copy.sort((a, b) => doneRank(a) - doneRank(b) || byNumber(a, b));
    case "priority":
      return copy.sort(
        (a, b) =>
          urgency(a) - urgency(b) || b.score - a.score || moved(b) - moved(a) || byNumber(b, a),
      );
  }
}

export interface ItemFilter {
  readonly query: string;
  /**
   * Chips switched on; empty means all open work (and, while searching, done items too).
   * Several chips combine with OR.
   */
  readonly buckets: readonly Bucket[];
}

export const EMPTY_ITEM_FILTER: ItemFilter = { query: "", buckets: [] };

export function isItemFiltering(filter: ItemFilter): boolean {
  return filter.query.trim() !== "" || filter.buckets.length > 0;
}

/**
 * Whether the list takes done items in: their chip is on, or a search runs without chips (a
 * search covers open and done items alike).
 */
export function includesDone(filter: ItemFilter): boolean {
  return filter.buckets.length === 0
    ? queryWords(filter.query).length > 0
    : filter.buckets.includes("closed");
}

/**
 * The items that pass search and chips (AND), in their order. Without chips the list holds the
 * open work, and done items too while a search runs.
 */
export function filterItems(items: readonly RepoItem[], filter: ItemFilter): RepoItem[] {
  const words = queryWords(filter.query);
  const done = includesDone(filter);
  return items.filter(
    (item) =>
      (filter.buckets.length === 0
        ? item.bucket !== "closed" || done
        : filter.buckets.includes(item.bucket)) && matchesItem(item, words),
  );
}

/**
 * How many items the chips let through before the search: the header's "n of total". Done
 * items count with the forge's total (`done`), not just the pages loaded so far.
 */
export function poolTotal(counts: BucketCounts, done: number, filter: ItemFilter): number {
  const open = BUCKETS.reduce((sum, b) => sum + counts[b], 0);
  if (filter.buckets.length === 0) return open + (includesDone(filter) ? done : 0);
  return filter.buckets.reduce((sum, b) => sum + (b === "closed" ? done : counts[b]), 0);
}

/** Whether an item of `before` is missing from `after`: it was closed (or moved away). */
export function lostItem(before: readonly RepoItem[], after: readonly RepoItem[]): boolean {
  const now = new Set(after.map((i) => i.id));
  return before.some((i) => !now.has(i.id));
}

/** A piece of text and whether it matched the search. */
export interface Segment {
  readonly text: string;
  readonly hit: boolean;
  /** Offset in the whole text; a stable key. */
  readonly start: number;
}

/** `text` cut into plain and matching pieces for every search word (case-insensitive). */
export function highlight(text: string, words: readonly string[]): Segment[] {
  const terms = words.map((w) => (w.startsWith("#") ? w.slice(1) : w)).filter((w) => w !== "");
  if (terms.length === 0 || text === "") return [{ text, hit: false, start: 0 }];
  const lower = text.toLocaleLowerCase();
  // Lower-casing can change lengths for a few scripts; then the text stays unmarked.
  if (lower.length !== text.length) return [{ text, hit: false, start: 0 }];
  const marked = new Array<boolean>(text.length).fill(false);
  for (const term of terms) {
    let from = lower.indexOf(term);
    while (from !== -1) {
      marked.fill(true, from, from + term.length);
      from = lower.indexOf(term, from + term.length);
    }
  }
  const out: Segment[] = [];
  let start = 0;
  for (let i = 1; i <= text.length; i++) {
    if (i === text.length || marked[i] !== marked[start]) {
      out.push({ text: text.slice(start, i), hit: marked[start] === true, start });
      start = i;
    }
  }
  return out;
}

/** Characters of context on each side of a match in the description. */
const SNIPPET_SIDE = 60;

/**
 * A short piece of the description around the first search word it contains, for rows whose
 * match is only there; `null` when the description holds none of the words.
 */
export function bodySnippet(body: string, words: readonly string[]): string | null {
  const flat = body.replace(/\s+/g, " ").trim();
  const lower = flat.toLocaleLowerCase();
  let at = -1;
  let length = 0;
  for (const word of words) {
    if (word.startsWith("#")) continue;
    const found = lower.indexOf(word);
    if (found !== -1 && (at === -1 || found < at)) {
      at = found;
      length = word.length;
    }
  }
  if (at === -1) return null;
  const start = Math.max(0, at - SNIPPET_SIDE);
  const end = Math.min(flat.length, at + length + SNIPPET_SIDE);
  return `${start > 0 ? "… " : ""}${flat.slice(start, end)}${end < flat.length ? " …" : ""}`;
}

/** Whether a search word sits only in the description, not in title, labels or number. */
export function matchedInBodyOnly(item: RepoItem, words: readonly string[]): boolean {
  if (words.length === 0) return false;
  const head = `${item.title}\n${item.labels.join("\n")}`.toLocaleLowerCase();
  return words.some(
    (w) => !w.startsWith("#") && !head.includes(w) && item.body.toLocaleLowerCase().includes(w),
  );
}

/** Rows shown initially on the repo page (#2410); the rest unfolds in steps. */
export const INITIAL_ROWS = 15;

/** Rows added per "Show N more" click. */
export const MORE_ROWS = 50;

/** Maximum labels shown directly on one compact row before folding the rest into "+N" (#2410). */
export const MAX_ROW_LABELS = 3;

/** State labels already represented by the row's status mark; kept behind more informative labels. */
const STATE_LABELS: ReadonlySet<string> = new Set([
  "ready",
  "in-progress",
  "in-review",
  "blocked",
  "needs-human",
  "needs-clarification",
  "needs-approval",
  "stalled",
]);

/**
 * Picks up to `max` labels for a compact row: every label matching a search word stays visible
 * first, then non-state labels (priority, host, type, …), then state labels; anything left folds
 * into `hidden` for the "+N" chip and tooltip.
 */
export function rowLabels(
  labels: readonly string[],
  words: readonly string[],
  max = MAX_ROW_LABELS,
): { readonly shown: readonly string[]; readonly hidden: readonly string[] } {
  if (labels.length <= max) return { shown: labels, hidden: [] };
  const terms = words.filter((w) => !w.startsWith("#") && w !== "");
  const matched: string[] = [];
  const informative: string[] = [];
  const state: string[] = [];
  for (const label of labels) {
    const lower = label.toLocaleLowerCase();
    if (terms.length > 0 && terms.some((term) => lower.includes(term))) matched.push(label);
    else if (STATE_LABELS.has(lower)) state.push(label);
    else informative.push(label);
  }
  const rest = [...informative, ...state];
  const take = Math.max(0, max - matched.length);
  return {
    shown: [...matched, ...rest.slice(0, take)],
    hidden: rest.slice(take),
  };
}
