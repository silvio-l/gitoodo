// The board as a tree (#518): repos, then readiness groups, then items, and last each repo's
// done issues (#1458); filters over repo, readiness, label, failing checks, held merges and free
// text, with done issues on request; the quick filters of the Issues page (#933); which nodes are
// open. Pure, so the rules are tested without UI.

import type { AgentList } from "../../core/agent";
import type {
  AgentKind,
  ControlState,
  DoneIssue,
  IssueModel,
  Readiness,
  RepoModel,
  SnapshotEvent,
} from "../../core/types";
import type { LinkFilter } from "../../state/router";
import { gateOf, pullKey } from "./control";
import { doneItems, NO_DONE, type DoneLists, type DoneState, type DoneWant } from "./doneModel";
import { READINESS_ORDER, shownReadiness } from "./orchestrator";
import { repoKey } from "./steering";
import { workerKey } from "./terminal";

/** Test ids must not carry slashes or spaces; repo names do. */
export function idPart(text: string): string {
  return text.replace(/[^A-Za-z0-9_-]+/g, "-");
}

export interface BoardFilters {
  /** Repo keys (`account/owner/name`). */
  readonly repos: readonly string[];
  readonly states: readonly Readiness[];
  readonly labels: readonly string[];
  /** Only issues whose pull request fails its checks. */
  readonly failing: boolean;
  /** Only issues whose pull request is held or vetoed (#933, the former Control page). */
  readonly gated: boolean;
  readonly search: string;
  /** Search and labels look at the done issues too ("include done", #1458). */
  readonly done: boolean;
  /** Only the issues done this week: the "Done" quick filter (#1458). */
  readonly doneWeek: boolean;
}

export const emptyBoardFilters: BoardFilters = {
  repos: [],
  states: [],
  labels: [],
  failing: false,
  gated: false,
  search: "",
  done: false,
  doneWeek: false,
};

/**
 * The filters a deep link starts the Work page with; everything else is cleared. A pull request
 * filter does not concern Work: `null` keeps the filters as they are.
 */
export function workFilters(filter: LinkFilter): BoardFilters | null {
  if (filter === "failing") return { ...emptyBoardFilters, failing: true };
  if (filter === "held") return { ...emptyBoardFilters, gated: true };
  if (filter === "failing-unlinked") return null;
  if ("repo" in filter) {
    return { ...emptyBoardFilters, repos: [`${filter.repo.account}/${filter.repo.fullName}`] };
  }
  return { ...emptyBoardFilters, states: [...filter.states] };
}

/** No issue fails its checks (or has a held merge); the default where that is not known. */
const NO_FAILING: ReadonlySet<string> = new Set();

type ListField = "repos" | "states" | "labels";

const strings = (value: unknown): string[] =>
  Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];

/** Stored filters; anything unreadable falls back to "no filter", unknown states are dropped. */
export function parseBoardFilters(raw: string | null): BoardFilters {
  if (raw === null) return emptyBoardFilters;
  try {
    const value = JSON.parse(raw) as Record<string, unknown> | null;
    if (typeof value !== "object" || value === null) return emptyBoardFilters;
    return {
      repos: strings(value["repos"]),
      states: strings(value["states"]).filter((s): s is Readiness =>
        (READINESS_ORDER as readonly string[]).includes(s),
      ),
      labels: strings(value["labels"]),
      failing: value["failing"] === true,
      gated: value["gated"] === true,
      search: typeof value["search"] === "string" ? value["search"] : "",
      done: value["done"] === true,
      doneWeek: value["doneWeek"] === true,
    };
  } catch {
    return emptyBoardFilters;
  }
}

export function toggleBoardFilter(f: BoardFilters, field: ListField, value: string): BoardFilters {
  const list = f[field] as readonly string[];
  const next = list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
  return { ...f, [field]: next };
}

/** Number of chosen list values (search not counted), for the "Filters (n)" label. */
export const boardChosenCount = (f: BoardFilters): number =>
  f.repos.length +
  f.states.length +
  f.labels.length +
  (f.failing ? 1 : 0) +
  (f.gated ? 1 : 0) +
  (f.doneWeek ? 1 : 0);

export const boardFiltersActive = (f: BoardFilters): boolean =>
  boardChosenCount(f) > 0 || f.search.trim() !== "";

export interface BoardFilterOptions {
  readonly repos: readonly { readonly key: string; readonly label: string }[];
  readonly states: readonly Readiness[];
  readonly labels: readonly string[];
  /** Issues with failing checks among all repos; the chip shows while above zero or chosen. */
  readonly failing: number;
}

/** The issues of one repo as the failing-checks rule needs them: the read model or the snapshots. */
export interface IssueRepo {
  readonly account_id: string;
  readonly full_name: string;
  readonly issues: readonly {
    readonly number: number;
    readonly pull?: { readonly number: number };
  }[];
}

/** Failing checks as the board shows them; keys in the `workerKey` form `account/owner/repo#n`. */
export interface FailingChecks {
  /** Open issues whose pull request fails its checks: what Work lists under the filter. */
  readonly issues: ReadonlySet<string>;
  /** Failing pull requests that belong to none of those issues (keys by pull number). */
  readonly unlinkedPulls: ReadonlySet<string>;
}

/**
 * The one failing-checks rule (#736, #743), shared by the board and the overview tile so their
 * numbers agree. A failing pull request (checks `failure` in the synced snapshots) counts for the
 * open issue it closes ("Closes #12") and for the issue the read model links it to
 * (`issue.pull`); a failing pull that reaches no issue in `repos` is "without an issue".
 */
export function boardFailing(
  repos: readonly IssueRepo[],
  snapshots: readonly SnapshotEvent[],
): FailingChecks {
  const issues = new Set<string>();
  const byRepo = new Map<string, IssueRepo>(repos.map((r) => [repoKey(r), r]));
  const unlinkedPulls = new Set<string>();
  for (const snapshot of snapshots) {
    for (const row of snapshot.dashboard) {
      const repo = byRepo.get(`${snapshot.account}/${row.full_name}`);
      for (const pull of row.pulls) {
        if (pull.checks !== "failure") continue;
        const pullKey = workerKey(snapshot.account, row.full_name, pull.number);
        let hit = false;
        for (const issue of repo?.issues ?? []) {
          if (pull.linked_issues.includes(issue.number) || issue.pull?.number === pull.number) {
            issues.add(workerKey(snapshot.account, row.full_name, issue.number));
            hit = true;
          }
        }
        if (!hit) unlinkedPulls.add(pullKey);
      }
    }
  }
  return { issues, unlinkedPulls };
}

/** The open issues of the synced snapshots (direct mode, where no read model exists). */
export function snapshotIssueRepos(snapshots: readonly SnapshotEvent[]): IssueRepo[] {
  return snapshots.flatMap((snapshot) =>
    snapshot.dashboard.map((row) => ({
      account_id: snapshot.account,
      full_name: row.full_name,
      issues: row.issues ?? [],
    })),
  );
}

/** Only values that occur, so no chip ever leads to an empty board; chosen values stay offered. */
export function boardFilterOptions(
  repos: readonly RepoModel[],
  chosen: BoardFilters = emptyBoardFilters,
  failing: ReadonlySet<string> = NO_FAILING,
): BoardFilterOptions {
  const issues = repos.flatMap((r) => r.issues);
  const present = new Set<string>(issues.map(shownReadiness));
  for (const s of chosen.states) present.add(s);
  const labels = new Set([...issues.flatMap((i) => i.labels), ...chosen.labels]);
  return {
    repos: repos.map((r) => ({ key: repoKey(r), label: r.full_name })),
    states: READINESS_ORDER.filter((s) => present.has(s)),
    labels: [...labels].sort((a, b) => a.localeCompare(b)),
    failing: repos.reduce(
      (sum, r) =>
        sum +
        r.issues.filter((i) => failing.has(workerKey(r.account_id, r.full_name, i.number))).length,
      0,
    ),
  };
}

const words = (search: string): string[] =>
  search
    .toLocaleLowerCase()
    .split(/\s+/)
    .filter((w) => w !== "");

/** Whether `issue` passes the failing-checks filter; any issue passes while it is off. */
export function passesFailing(
  repo: Pick<RepoModel, "account_id" | "full_name">,
  issue: Pick<IssueModel, "number">,
  f: Pick<BoardFilters, "failing">,
  failing: ReadonlySet<string>,
): boolean {
  return !f.failing || failing.has(workerKey(repo.account_id, repo.full_name, issue.number));
}

/** Every search word must hit the title, the number (`#12` or `12`), a label or the repo name. */
function issueMatches(
  repo: RepoModel,
  issue: IssueModel,
  f: BoardFilters,
  failing: ReadonlySet<string>,
  gated: ReadonlySet<string>,
): boolean {
  if (f.states.length > 0 && !f.states.includes(shownReadiness(issue))) return false;
  if (!passesFailing(repo, issue, f, failing)) return false;
  if (f.gated && !gated.has(workerKey(repo.account_id, repo.full_name, issue.number))) return false;
  return textMatches(repo, issue, f);
}

/** The label filter and every search word (title, `#12` or `12`, a label, the repo name). */
function textMatches(
  repo: Pick<RepoModel, "full_name">,
  issue: Pick<IssueModel, "number" | "title" | "labels">,
  f: Pick<BoardFilters, "labels" | "search">,
): boolean {
  if (f.labels.length > 0 && !f.labels.some((l) => issue.labels.includes(l))) return false;
  const terms = words(f.search);
  if (terms.length === 0) return true;
  const number = String(issue.number);
  const haystack = [issue.title, repo.full_name, ...issue.labels].map((s) => s.toLocaleLowerCase());
  return terms.every(
    (term) =>
      term === number || term === `#${number}` || haystack.some((text) => text.includes(term)),
  );
}

/**
 * Whether the done issues take part: always without an item filter (the group shows, closed),
 * with the quick filter, and with "include done" while only search and labels filter. Readiness,
 * failing checks and held merges concern open issues only.
 */
function doneShown(f: BoardFilters, itemFilter: boolean): boolean {
  if (f.doneWeek || !itemFilter) return true;
  return f.done && f.states.length === 0 && !f.failing && !f.gated;
}

/** Whether `f` asks the done issues of every repo in scope: the quick filter or a done search. */
export function doneSearched(f: BoardFilters): boolean {
  if (f.doneWeek) return true;
  const text = f.search.trim() !== "" || f.labels.length > 0;
  return text && doneShown(f, true);
}

/**
 * The done lists the board needs read: every repo in scope while the quick filter or a done
 * search looks at them, else only the repos whose "Done" group is open. `pages` holds what "Load
 * more" asked for per repo key; the quick filter waits until the week is known.
 */
export function doneWants(
  repos: readonly RepoModel[],
  f: BoardFilters,
  groupOpen: (id: string) => boolean,
  pages: ReadonlyMap<string, number>,
  weekStart: number | null,
): DoneWant[] {
  const searched = doneSearched(f);
  const itemFilter = boardFiltersActive(f) && boardChosenCount(f) > f.repos.length;
  const wants: DoneWant[] = [];
  for (const repo of repos) {
    const key = repoKey(repo);
    if (f.repos.length > 0 && !f.repos.includes(key)) continue;
    if (f.doneWeek && weekStart === null) continue;
    const open = !itemFilter && f.search.trim() === "" && groupOpen(groupNode(key, "done"));
    if (!searched && !open) continue;
    wants.push({
      key,
      account: repo.account_id,
      repo: repo.full_name,
      pages: pages.get(key) ?? 1,
      since: f.doneWeek ? weekStart : null,
    });
  }
  return wants;
}

export interface BoardGroup {
  readonly id: string;
  readonly readiness: Readiness;
  readonly issues: readonly IssueModel[];
}

/** The done issues of one repo (#1458): read on request, so they may not be known yet. */
export interface BoardDone {
  readonly id: string;
  /** Matching done issues read so far, newest close first. */
  readonly items: readonly DoneIssue[];
  /** What the view knows: `undefined` until the first request. */
  readonly state: DoneState | undefined;
  /** The forge has older done issues than those read (not counted with the week's filter). */
  readonly more: boolean;
}

export interface BoardRepo {
  readonly id: string;
  readonly key: string;
  readonly repo: RepoModel;
  readonly groups: readonly BoardGroup[];
  /** The "Done" group; `null` while the filters leave done issues out. */
  readonly done: BoardDone | null;
  /** Matching items of this repo (done issues only while a filter looks at them). */
  readonly shown: number;
}

export interface Board {
  readonly repos: readonly BoardRepo[];
  readonly shown: number;
  readonly total: number;
  readonly filtersActive: boolean;
  /** Filters active and nothing left. */
  readonly empty: boolean;
}

export const RELEASE_NODE = "release";
export const repoNode = (key: string): string => `repo:${key}`;
export const groupNode = (key: string, readiness: Readiness | "done"): string =>
  `group:${key}:${readiness}`;
const isDoneNode = (id: string): boolean => id.startsWith("group:") && id.endsWith(":done");

/** The done issues the board shows: what the view read, and the week of the quick filter. */
export interface BoardDoneInput {
  readonly lists: DoneLists;
  /** Local midnight of the running week's first day; `null` while the activity is unknown. */
  readonly weekStart: number | null;
}

const NO_DONE_INPUT: BoardDoneInput = { lists: NO_DONE, weekStart: null };

/**
 * The tree for the chosen filters. Repos keep their order; a repo without any matching item is
 * dropped only while an item filter (state, label, failing checks, text) is active, so an idle
 * repo still shows. `failing` holds the keys of the issues with failing checks, `gated` those of
 * the issues whose pull request is held or vetoed (`gatedIssues`).
 */
export function buildBoard(
  repos: readonly RepoModel[],
  f: BoardFilters,
  failing: ReadonlySet<string> = NO_FAILING,
  gated: ReadonlySet<string> = NO_FAILING,
  done: BoardDoneInput = NO_DONE_INPUT,
): Board {
  const itemFilter =
    f.states.length > 0 ||
    f.labels.length > 0 ||
    f.failing ||
    f.gated ||
    f.doneWeek ||
    f.search.trim() !== "";
  const withDone = doneShown(f, itemFilter);
  const since = f.doneWeek ? done.weekStart : null;
  let total = repos.reduce((sum, r) => sum + r.issues.length, 0);
  const out: BoardRepo[] = [];
  for (const repo of repos) {
    const key = repoKey(repo);
    if (f.repos.length > 0 && !f.repos.includes(key)) continue;
    // The quick filter shows done issues only.
    const matching = f.doneWeek
      ? []
      : repo.issues.filter((i) => issueMatches(repo, i, f, failing, gated));
    let doneGroup: BoardDone | null = null;
    if (withDone) {
      const state = done.lists.get(key);
      const open = new Set(repo.issues.map((i) => i.number));
      const all = doneItems(state, open, since);
      const items = all.filter((i) => textMatches(repo, i, f));
      // With the week, older pages hold nothing more for it.
      const more = since === null && state?.list?.more === true;
      doneGroup = { id: groupNode(key, "done"), items, more, state };
      // While a filter looks at them, the done issues read count into "n of total".
      if (itemFilter) total += all.length;
    }
    // While a filter looks at them, done issues count and keep their repo.
    const doneMatching = itemFilter && doneGroup !== null ? doneGroup.items.length : 0;
    if (itemFilter && matching.length === 0 && doneMatching === 0) continue;
    const groups = READINESS_ORDER.map((readiness) => ({
      id: groupNode(key, readiness),
      readiness,
      issues: matching.filter((i) => shownReadiness(i) === readiness),
    })).filter((g) => g.issues.length > 0);
    out.push({
      id: repoNode(key),
      key,
      repo,
      groups,
      done: doneGroup,
      shown: matching.length + doneMatching,
    });
  }
  const shown = out.reduce((sum, r) => sum + r.shown, 0);
  const filtersActive = boardFiltersActive(f);
  return { repos: out, shown, total, filtersActive, empty: filtersActive && out.length === 0 };
}

/**
 * Keys (`workerKey`) of the issues whose linked pull request is held or vetoed: what the "Held
 * merges" quick filter lists (#933).
 */
export function gatedIssues(
  repos: readonly RepoModel[],
  control: ControlState | null,
): ReadonlySet<string> {
  const keys = new Set<string>();
  if (control === null) return keys;
  for (const repo of repos) {
    for (const issue of repo.issues) {
      if (issue.pull === undefined) continue;
      const gate = gateOf(control, pullKey(repo.account_id, repo.full_name, issue.pull.number));
      if (gate !== "open") keys.add(workerKey(repo.account_id, repo.full_name, issue.number));
    }
  }
  return keys;
}

/**
 * The quick filters of the Issues page (#933): the views of the former "In progress" and
 * "Control" pages that ask something of the user, one click each. `held`: merges held or vetoed;
 * `failing`: failing checks; `blocked`, `stalled`: stuck work; `next`: ready, what the autopilot
 * takes next.
 */
export type QuickView = "held" | "failing" | "blocked" | "stalled" | "next" | "done";

export const QUICK_VIEWS: readonly QuickView[] = [
  "held",
  "failing",
  "blocked",
  "stalled",
  "next",
  "done",
];

const QUICK_STATE: Readonly<Partial<Record<QuickView, Readiness>>> = {
  blocked: "blocked",
  stalled: "stalled",
  next: "ready",
};

/**
 * The filters of quick view `view`: its one condition, the repositories chosen so far and the
 * text kept, everything else cleared.
 */
export function quickFilters(f: BoardFilters, view: QuickView): BoardFilters {
  const state = QUICK_STATE[view];
  return {
    ...emptyBoardFilters,
    repos: f.repos,
    search: f.search,
    states: state === undefined ? [] : [state],
    failing: view === "failing",
    gated: view === "held",
    // "Include done" stays as chosen; the done quick filter shows done issues anyway.
    done: f.done,
    doneWeek: view === "done",
  };
}

/** The quick view the filters are exactly, or `null` (none, or chosen by hand beyond one). */
export function activeQuick(f: BoardFilters): QuickView | null {
  if (f.labels.length > 0) return null;
  for (const view of QUICK_VIEWS) {
    const q = quickFilters(f, view);
    if (
      q.failing === f.failing &&
      q.gated === f.gated &&
      q.doneWeek === f.doneWeek &&
      q.states.length === f.states.length &&
      q.states.every((s, i) => f.states[i] === s)
    ) {
      return view;
    }
  }
  return null;
}

/**
 * How many items each quick view finds over `repos` (repository filter applied, text not):
 * `heldPulls` counts every held or vetoed pull request, also those of no listed issue, since the
 * held view lists them apart.
 */
export function quickCounts(
  repos: readonly RepoModel[],
  f: Pick<BoardFilters, "repos">,
  failing: ReadonlySet<string>,
  heldPulls: number,
  doneWeek = 0,
): Readonly<Record<QuickView, number>> {
  const shown = f.repos.length === 0 ? repos : repos.filter((r) => f.repos.includes(repoKey(r)));
  const count = (test: (repo: RepoModel, issue: IssueModel) => boolean) =>
    shown.reduce((sum, repo) => sum + repo.issues.filter((i) => test(repo, i)).length, 0);
  return {
    held: heldPulls,
    failing: count((repo, i) => failing.has(workerKey(repo.account_id, repo.full_name, i.number))),
    blocked: count((_, i) => shownReadiness(i) === "blocked"),
    stalled: count((_, i) => i.readiness === "stalled"),
    next: count((_, i) => shownReadiness(i) === "ready"),
    // Issues closed this week, from the same activity as the overview's tile (#1458).
    done: doneWeek,
  };
}

/**
 * Whether a node is open. `toggled` holds the nodes that differ from their default: the release
 * section and the "Done" groups start closed, repos and other groups open; `doneOpen` opens the
 * done groups by default (while a filter looks for done issues). While filters are active the
 * view passes a session-only set, so a search opens what it found without undoing the remembered
 * state.
 */
export function nodeOpen(id: string, toggled: ReadonlySet<string>, doneOpen = false): boolean {
  const defaultOpen = id === RELEASE_NODE ? false : isDoneNode(id) ? doneOpen : true;
  return defaultOpen !== toggled.has(id);
}

export function toggleNode(toggled: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(toggled);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  return next;
}

export const BOARD_FILTERS_KEY = "gitoodo.boardFilters";
export const BOARD_TOGGLED_KEY = "gitoodo.boardToggled";

type SessionBlock = "store_build" | "not_installed" | "not_logged_in";

export type SessionAvailability =
  | { readonly ok: true }
  | { readonly ok: false; readonly reason: SessionBlock; readonly fix: string | null };

/**
 * Whether an agent session can start with `kind`. An unknown state (list not read yet, or no row
 * for the agent) counts as available: the core still refuses with a precise reason.
 */
export function sessionAvailability(list: AgentList | null, kind: AgentKind): SessionAvailability {
  if (list === null) return { ok: true };
  if (list.store_build) return { ok: false, reason: "store_build", fix: null };
  const row = list.workers.find((w) => w.kind === kind);
  if (row === undefined || row.state === "ready") return { ok: true };
  return { ok: false, reason: row.state, fix: row.fix };
}
