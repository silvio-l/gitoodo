// What "Issues hinzufügen" knows about each candidate (#1439): type, priority and size from the
// labels the triage sets, its state, the issues it needs and the ones that wait for it, and its
// age; plus the dialog's filters, sorting, the selection that takes the open dependencies along
// and the size sum of the selection. Pure, so every rule is tested without the UI.

import { DEFAULT_PRIORITY_NAMES, priorityOfLabel, type PriorityNames } from "../../core/priority";
import type { IssueModel, Readiness, ReleaseItem } from "../../core/types";

/** The issue types triage tells apart (`triage::plan::type_of`). */
export type IssueType = "bug" | "feature" | "chore" | "docs" | "question" | "report";

const ISSUE_TYPES: readonly IssueType[] = ["bug", "feature", "chore", "docs", "question", "report"];

/** Size labels (`size:s` … `size:xl`, `size/M`), smallest first. */
export type IssueSize = "xs" | "s" | "m" | "l" | "xl";

const ISSUE_SIZES: readonly IssueSize[] = ["xs", "s", "m", "l", "xl"];

/**
 * What the user has to know about a candidate's state, in five groups. `held`: kept back by a label
 * the autopilot leaves alone (extern), never "waiting for you" (#1816). An umbrella issue waits for
 * its children as dependencies and is `blocked` like any issue that waits.
 */
export type PickState = "ready" | "blocked" | "you" | "running" | "held";

const TYPE_PREFIXES = ["type:", "type/", "kind:", "kind/", "typ:", "typ/"];

const TYPE_NAMES: Readonly<Record<string, IssueType>> = {
  bug: "bug",
  defect: "bug",
  fehler: "bug",
  feature: "feature",
  enhancement: "feature",
  "feature request": "feature",
  funktion: "feature",
  chore: "chore",
  maintenance: "chore",
  refactor: "chore",
  task: "chore",
  aufgabe: "chore",
  wartung: "chore",
  docs: "docs",
  documentation: "docs",
  doku: "docs",
  question: "question",
  frage: "question",
  report: "report",
  bericht: "report",
  informe: "report",
};

/** The type a label names, like `triage::plan::type_of` (`bug`, `kind/bug`, `typ:aufgabe`). */
export function typeOfLabel(label: string): IssueType | null {
  const lower = label.trim().toLowerCase();
  const prefix = TYPE_PREFIXES.find((p) => lower.startsWith(p));
  const name = (prefix === undefined ? lower : lower.slice(prefix.length)).trim();
  return TYPE_NAMES[name] ?? null;
}

/** The size a label names (`size:s`, `size/M`); `null` for any other label. */
export function sizeOfLabel(label: string): IssueSize | null {
  const match = /^size[:/]\s*(xs|s|m|l|xl)$/.exec(label.trim().toLowerCase());
  return match === null ? null : (match[1] as IssueSize);
}

/** Labels the autopilot sets or reads for its own work; the dialog never lists them as topics. */
const STATUS_LABELS = new Set([
  "ready",
  "blocked",
  "in-progress",
  "in-review",
  "stalled",
  "needs-human",
  "needs-clarification",
  "needs-approval",
  "needs-issue-link",
  "release:next",
  "gitoodo",
  // Care orders for a person's pull request (#2376).
  "gitoodo:care",
  "gitoodo:care-merge",
  // The legacy umbrella mark (#1816): read by the autopilot, no topic.
  "prd",
]);

/** Labels the autopilot sets or reads for its own work (status, host, priority). */
export function isOwnLabel(label: string): boolean {
  const lower = label.trim().toLowerCase();
  return (
    STATUS_LABELS.has(lower) ||
    // Forge status labels with a scope (`status/blocked`, `status:ready`) say the same.
    lower.startsWith("status/") ||
    lower.startsWith("status:") ||
    lower.startsWith("host:") ||
    lower.startsWith("os:") ||
    lower.startsWith("priority:") ||
    lower.startsWith("prio:")
  );
}

export function pickState(readiness: Readiness): PickState {
  switch (readiness) {
    case "ready":
      return "ready";
    case "blocked":
      return "blocked";
    case "in-progress":
    case "in-review":
      return "running";
    case "held":
      return "held";
    case "needs-clarification":
    case "needs-approval":
    case "needs-human":
    case "stalled":
      return "you";
  }
}

/** One candidate with everything the dialog shows for it. */
export interface PickFacts {
  readonly issue: IssueModel;
  readonly type: IssueType | null;
  /** From its priority label; `null` without one (the dispatcher then counts it as p2). */
  readonly priority: number | null;
  readonly size: IssueSize | null;
  /** The other labels: topics and areas, not type, priority, size or the autopilot's own. */
  readonly topics: readonly string[];
  readonly state: PickState;
  /** Open issues of the same repo it needs, by number. */
  readonly needs: readonly number[];
  /** Dependencies in other repos, as `owner/repo#n`. */
  readonly needsElsewhere: readonly string[];
  /** Open issues of the same repo that wait for it. */
  readonly waiting: readonly number[];
  /** Epoch ms it was opened; `null` from older services. */
  readonly openedAt: number | null;
}

/** `owner/repo#n` -> `[owner/repo, n]`. */
function parseRef(ref: string): readonly [string, number] | null {
  const at = ref.lastIndexOf("#");
  if (at <= 0) return null;
  const n = Number(ref.slice(at + 1));
  return Number.isInteger(n) && n > 0 ? [ref.slice(0, at), n] : null;
}

/** The facts of every open issue of `repo`, by number. */
export function pickFacts(
  issues: readonly IssueModel[],
  repo: string,
  names: PriorityNames = DEFAULT_PRIORITY_NAMES,
): ReadonlyMap<number, PickFacts> {
  const open = new Set(issues.map((i) => i.number));
  const waiting = new Map<number, number[]>();
  const needsOf = new Map<number, { here: number[]; elsewhere: string[] }>();
  for (const issue of issues) {
    const here: number[] = [];
    const elsewhere: string[] = [];
    for (const ref of issue.dependencies) {
      const parsed = parseRef(ref);
      if (parsed === null) continue;
      const [name, n] = parsed;
      if (name === repo) {
        if (!open.has(n) || n === issue.number) continue;
        here.push(n);
        waiting.set(n, [...(waiting.get(n) ?? []), issue.number]);
      } else {
        elsewhere.push(ref);
      }
    }
    needsOf.set(issue.number, { here, elsewhere });
  }
  const out = new Map<number, PickFacts>();
  for (const issue of issues) {
    let type: IssueType | null = null;
    let priority: number | null = null;
    let size: IssueSize | null = null;
    const topics: string[] = [];
    for (const label of issue.labels) {
      const p = priorityOfLabel(label, names);
      if (p !== null) {
        if (priority === null || p < priority) priority = p;
        continue;
      }
      const ty = typeOfLabel(label);
      if (ty !== null) {
        type ??= ty;
        continue;
      }
      const s = sizeOfLabel(label);
      if (s !== null) {
        size ??= s;
        continue;
      }
      if (!isOwnLabel(label)) topics.push(label);
    }
    const opened = issue.created_at === undefined ? NaN : Date.parse(issue.created_at);
    const deps = needsOf.get(issue.number) ?? { here: [], elsewhere: [] };
    out.set(issue.number, {
      issue,
      type,
      priority,
      size,
      topics,
      state: pickState(issue.readiness),
      needs: [...new Set(deps.here)].sort((a, b) => a - b),
      needsElsewhere: deps.elsewhere,
      waiting: [...new Set(waiting.get(issue.number) ?? [])].sort((a, b) => a - b),
      openedAt: Number.isNaN(opened) ? null : opened,
    });
  }
  return out;
}

/** Most important first (the board's score), by priority label, oldest or newest first. */
export type PickSort = "score" | "priority" | "oldest" | "newest";

export const PICK_SORTS: readonly PickSort[] = ["score", "priority", "oldest", "newest"];

/** `"none"`: without that kind of label. */
export interface PickFilter {
  readonly query: string;
  readonly priority: number | "none" | null;
  readonly type: IssueType | "none" | null;
  readonly topic: string | null;
}

export const NO_FILTER: PickFilter = { query: "", priority: null, type: null, topic: null };

/** Whether a filter beyond the search is set. */
export function filtered(filter: PickFilter): boolean {
  return filter.priority !== null || filter.type !== null || filter.topic !== null;
}

function matchesQuery(issue: IssueModel, words: readonly string[]): boolean {
  const title = issue.title.toLowerCase();
  const number = String(issue.number);
  return words.every((word) => {
    const bare = word.replace(/^#/, "");
    return title.includes(word) || (bare !== "" && number === bare);
  });
}

function matches(facts: PickFacts, filter: PickFilter, words: readonly string[]): boolean {
  const priority = filter.priority === "none" ? null : filter.priority;
  if (filter.priority !== null && facts.priority !== priority) return false;
  const type = filter.type === "none" ? null : filter.type;
  if (filter.type !== null && facts.type !== type) return false;
  if (filter.topic !== null && !facts.topics.includes(filter.topic)) return false;
  return words.length === 0 || matchesQuery(facts.issue, words);
}

/**
 * Whether an issue can be added: in no release yet, not assigned to any milestone (a closed or
 * other one counts too, #1807) and not picked as a member already.
 */
function isCandidate(issue: IssueModel, members: ReadonlySet<number>): boolean {
  return (
    issue.release === undefined &&
    issue.release_title === undefined &&
    issue.milestone === undefined &&
    !members.has(issue.number)
  );
}

function compare(sort: PickSort): (a: PickFacts, b: PickFacts) => number {
  const byScore = (a: PickFacts, b: PickFacts) =>
    b.issue.score - a.issue.score || a.issue.number - b.issue.number;
  switch (sort) {
    case "priority":
      return (a, b) => (a.priority ?? 2) - (b.priority ?? 2) || byScore(a, b);
    case "oldest":
      return (a, b) =>
        (a.openedAt ?? Infinity) - (b.openedAt ?? Infinity) || a.issue.number - b.issue.number;
    case "newest":
      return (a, b) =>
        (b.openedAt ?? -Infinity) - (a.openedAt ?? -Infinity) || b.issue.number - a.issue.number;
    default:
      return byScore;
  }
}

export interface PickList {
  readonly shown: readonly PickFacts[];
  /** Matching candidates beyond the limit. */
  readonly more: number;
  /** Candidates of the repo before search and filters. */
  readonly total: number;
  /** Every matching candidate in order, also those beyond the limit: what "select all" takes. */
  readonly hits: readonly number[];
}

/** The candidates matching `filter`, in `sort` order, at most `limit`. */
export function pickList(
  facts: ReadonlyMap<number, PickFacts>,
  members: ReadonlySet<number>,
  filter: PickFilter,
  sort: PickSort,
  limit: number,
): PickList {
  const words = filter.query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const pool = [...facts.values()].filter((f) => isCandidate(f.issue, members));
  const hits = pool.filter((f) => matches(f, filter, words)).sort(compare(sort));
  return {
    shown: hits.slice(0, limit),
    more: Math.max(0, hits.length - limit),
    total: pool.length,
    hits: hits.map((f) => f.issue.number),
  };
}

/** What the filters can offer: only values some candidate has, labels most used first. */
export interface PickOptions {
  readonly priorities: readonly (number | "none")[];
  readonly types: readonly (IssueType | "none")[];
  readonly topics: readonly string[];
}

export function pickOptions(
  facts: ReadonlyMap<number, PickFacts>,
  members: ReadonlySet<number>,
): PickOptions {
  const pool = [...facts.values()].filter((f) => isCandidate(f.issue, members));
  const priorities = [0, 1, 2, 3].filter((p) => pool.some((f) => f.priority === p));
  const types = ISSUE_TYPES.filter((ty) => pool.some((f) => f.type === ty));
  const counts = new Map<string, number>();
  for (const f of pool)
    for (const topic of f.topics) counts.set(topic, (counts.get(topic) ?? 0) + 1);
  const topics = [...counts.entries()]
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .map(([topic]) => topic);
  return {
    priorities: pool.some((f) => f.priority === null) ? [...priorities, "none"] : priorities,
    types: pool.some((f) => f.type === null) && types.length > 0 ? [...types, "none"] : types,
    topics,
  };
}

/**
 * The open candidates `numbers` need, directly or through each other, that are not picked yet:
 * by number, the picked issue that first needs it. A release is only done once these are, so
 * picking an issue takes them along (the classifier would add them as dependencies anyway).
 *
 * The one closure of the dialog: the selection and the suggestion both use it. The walk goes on
 * through open issues that are no candidates (a member, an issue of another release), like the
 * core's `release_deps::reach`, so what such an issue needs still comes along; it stops at what
 * is closed or unknown (not in `facts`) and never visits an issue twice, so a cycle ends.
 * Dependencies in another repository never come along (see [`needsElsewhere`]).
 */
export function openNeeds(
  facts: ReadonlyMap<number, PickFacts>,
  members: ReadonlySet<number>,
  numbers: Iterable<number>,
): ReadonlyMap<number, number> {
  const picked = new Set(numbers);
  const out = new Map<number, number>();
  const seen = new Set(picked);
  const queue = [...picked].map((n) => [n, n] as const);
  while (queue.length > 0) {
    const [n, root] = queue.shift() ?? [0, 0];
    for (const need of facts.get(n)?.needs ?? []) {
      const f = facts.get(need);
      if (f === undefined || seen.has(need)) continue;
      seen.add(need);
      if (isCandidate(f.issue, members)) out.set(need, root);
      queue.push([need, root]);
    }
  }
  return out;
}

/**
 * The dependencies in other repositories (`owner/repo#n`) of `numbers` and of what they take
 * along: they never join a release of this repository (the release view lists them under the
 * issue that needs them), so the dialog names them instead of dropping them silently.
 */
export function needsElsewhere(
  facts: ReadonlyMap<number, PickFacts>,
  members: ReadonlySet<number>,
  numbers: Iterable<number>,
): readonly string[] {
  const all = new Set(numbers);
  for (const n of openNeeds(facts, members, all).keys()) all.add(n);
  const refs = new Set<string>();
  for (const n of all) for (const ref of facts.get(n)?.needsElsewhere ?? []) refs.add(ref);
  return [...refs].sort((a, b) => a.localeCompare(b, "en", { numeric: true }));
}

/**
 * The open issues of a release's `items` that belong to its repository: what the suggestion takes
 * the dependencies of. Dependencies of another repository listed under a member (`repo`) and done
 * items are left out.
 */
export function openMembers(items: readonly ReleaseItem[]): readonly number[] {
  return items
    .filter((i) => i.repo === undefined && (i.state === "open" || i.state === "in-progress"))
    .map((i) => i.number);
}

/** `numbers` and everything they need (see [`openNeeds`]). */
export function withNeeds(
  facts: ReadonlyMap<number, PickFacts>,
  members: ReadonlySet<number>,
  numbers: Iterable<number>,
): ReadonlySet<number> {
  const picked = new Set(numbers);
  for (const n of openNeeds(facts, members, picked).keys()) picked.add(n);
  return picked;
}

/** Search or a filter narrows the list: "select all" then names what it found. */
export function narrowed(filter: PickFilter): boolean {
  return filtered(filter) || filter.query.trim() !== "";
}

/**
 * What the header checkbox works on (#1541): the found candidates without the locked ones, the
 * issues that only come along for a picked one (their box is off, they follow their issue).
 * Issues already in a release are no candidates at all.
 */
export function selectable(
  hits: readonly number[],
  along: ReadonlyMap<number, number>,
): readonly number[] {
  return hits.filter((n) => !along.has(n));
}

/** The header checkbox over `hits`: none, some or all of them picked. */
export type AllState = "none" | "some" | "all";

export function allState(hits: readonly number[], picked: ReadonlySet<number>): AllState {
  const count = hits.filter((n) => picked.has(n)).length;
  return count === 0 ? "none" : count === hits.length ? "all" : "some";
}

/**
 * The choice after the header checkbox: with all of `hits` picked it drops them, otherwise it
 * adds them. Choices outside `hits` (hidden by the search) stay.
 */
export function toggleAll(
  chosen: ReadonlySet<number>,
  picked: ReadonlySet<number>,
  hits: readonly number[],
): ReadonlySet<number> {
  const next = new Set(chosen);
  if (allState(hits, picked) === "all") for (const n of hits) next.delete(n);
  else for (const n of hits) next.add(n);
  return next;
}

/**
 * Shift-click: every row from the last clicked one (`anchor`) to `target` in the shown `order`
 * takes the clicked row's new state. Without an anchor in view only `target` changes.
 */
export function pickRange(
  chosen: ReadonlySet<number>,
  order: readonly number[],
  anchor: number | null,
  target: number,
  on: boolean,
): ReadonlySet<number> {
  const to = order.indexOf(target);
  const from = anchor === null ? -1 : order.indexOf(anchor);
  const range =
    from === -1 || to === -1 ? [target] : order.slice(Math.min(from, to), Math.max(from, to) + 1);
  const next = new Set(chosen);
  for (const n of range) {
    if (on) next.add(n);
    else next.delete(n);
  }
  return next;
}

/** How many candidates the suggestion picks before their dependencies. */
const SUGGEST_LIMIT = 5;

/**
 * A suggestion to start from: the candidates with priority p1 (p0 is in by rule), else the most
 * important few that are ready; with everything they need and everything the release's open
 * issues `inRelease` need that is not in it yet ([`openNeeds`] over both), so a release never
 * waits for an issue nobody planned. With nothing urgent or ready, the dependencies alone are the
 * suggestion.
 */
export function suggestion(
  facts: ReadonlyMap<number, PickFacts>,
  members: ReadonlySet<number>,
  inRelease: Iterable<number> = [],
): ReadonlySet<number> {
  const pool = [...facts.values()].filter((f) => isCandidate(f.issue, members));
  const urgent = pool.filter((f) => f.priority !== null && f.priority <= 1);
  const base = (
    urgent.length > 0
      ? urgent
      : pool
          .filter((f) => f.state === "ready")
          .sort(compare("score"))
          .slice(0, SUGGEST_LIMIT)
  ).map((f) => f.issue.number);
  const out = new Set(base);
  for (const n of openNeeds(facts, members, [...base, ...inRelease]).keys()) out.add(n);
  return out;
}

/** The selection's issues per size, and how many have none. */
export interface SizeSum {
  readonly bySize: ReadonlyMap<IssueSize, number>;
  readonly unsized: number;
}

export function sizeSum(facts: ReadonlyMap<number, PickFacts>, numbers: Iterable<number>): SizeSum {
  const bySize = new Map<IssueSize, number>();
  let unsized = 0;
  for (const n of numbers) {
    const size = facts.get(n)?.size ?? null;
    if (size === null) unsized += 1;
    else bySize.set(size, (bySize.get(size) ?? 0) + 1);
  }
  const ordered = new Map(
    ISSUE_SIZES.filter((s) => bySize.has(s)).map((s) => [s, bySize.get(s) ?? 0]),
  );
  return { bySize: ordered, unsized };
}

const DAY_MS = 86_400_000;

/** An issue's age in whole units for a tight row: days under two months, then months, then years. */
export function ageUnit(ms: number): {
  readonly value: number;
  readonly unit: "day" | "month" | "year";
} {
  const days = Math.max(0, Math.floor(ms / DAY_MS));
  if (days < 60) return { value: days, unit: "day" };
  if (days < 730) return { value: Math.floor(days / 30), unit: "month" };
  return { value: Math.floor(days / 365), unit: "year" };
}

/** Plain text of a markdown body for a short excerpt: no markup, links as their text, one line. */
export function plainExcerpt(body: string, max = 280): string {
  const text = body
    .replace(/<!--[\s\S]*?-->/g, " ")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/<[^>]+>/g, " ")
    .replace(/^\s{0,3}(#{1,6}|>|[-*+]|\d+\.)\s+/gm, "")
    .replace(/\[[ xX]\]\s*/g, "")
    .replace(/[*_~]{1,3}([^*_~]+)[*_~]{1,3}/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
  if (text.length <= max) return text;
  const cut = text.slice(0, max);
  const space = cut.lastIndexOf(" ");
  return `${(space > max * 0.6 ? cut.slice(0, space) : cut).trimEnd()} …`;
}

/**
 * Where the added issues `numbers` sit in the release right after saving (#1824), as the core's
 * `release::link` lists them: an issue no other added issue needs is at the top; everything its
 * needs reach goes below it, the lowest top first; issues of a cycle without a top go below its
 * lowest number. Members already in the release are not looked at, so the next poll may still move
 * an added issue below one of them. Returns issue -> top for the items below a top.
 */
export function addedVia(
  facts: ReadonlyMap<number, PickFacts>,
  numbers: Iterable<number>,
): ReadonlyMap<number, number> {
  const own = [...new Set(numbers)].sort((a, b) => a - b);
  const set = new Set(own);
  const needsOf = (n: number) => (facts.get(n)?.needs ?? []).filter((d) => set.has(d));
  const needed = new Set(own.flatMap(needsOf));
  const seen = new Set<number>();
  const via = new Map<number, number>();
  const walk = (top: number) => {
    seen.add(top);
    const stack = [top];
    while (stack.length > 0) {
      const n = stack.pop() ?? top;
      for (const dep of [...needsOf(n)].reverse()) {
        if (seen.has(dep)) continue;
        seen.add(dep);
        via.set(dep, top);
        stack.push(dep);
      }
    }
  };
  for (const top of own.filter((n) => !needed.has(n))) walk(top);
  for (const n of own) if (!seen.has(n)) walk(n);
  return via;
}
