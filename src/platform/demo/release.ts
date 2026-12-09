// Release planning in the browser demo (spec 10, release management rule 6): issues added,
// removed and moved between releases, releases created, edited, closed, reopened and removed in this
// tab show
// in the release view, on the board and in the milestone line, like the classifier's next poll
// would show them in the app.

import type {
  IssueModel,
  PlannedRelease,
  ReadModel,
  ReleaseFocus,
  ReleaseFocusChoice,
  ReleaseItem,
  ReleaseReport,
} from "../../core/types";
import { DEFAULT_PRIORITY_NAMES, priorityOf, priorityOfLabel } from "../../core/priority";
import { readModel, releaseReport } from "./data";

type Args = Readonly<Record<string, unknown>>;

const str = (args: Args, key: string): string => {
  const value = args[key];
  return typeof value === "string" ? value : "";
};
const keyOf = (args: Args) => `${str(args, "account")}/${str(args, "repo")}`;

/** An open release milestone of the demo. */
interface DemoRelease {
  readonly id: number;
  readonly title: string;
  readonly due?: string;
  readonly description?: string;
}

/** Where an issue was put by hand: the next release, a release by id, or none. */
type Place = "next" | "none" | number;

/** Per repo (`account/owner/name`): its open releases, unless the demo changed them. */
const releasesOf = new Map<string, DemoRelease[]>();
/** Per repo: issues placed by hand, with what the item looked like. */
const placed = new Map<string, Map<number, { place: Place; item: ReleaseItem }>>();
/** Per repo: items of the next release that left it with a cut. */
const finished = new Map<string, Set<number>>();
/** Per repo: releases closed in this tab, so "Wieder öffnen" brings them back (#1499). */
const closedOf = new Map<string, DemoRelease[]>();
let nextId = 100;
/** Per repo: the autopilot's release focus (#1442) as chosen in this tab; "next" otherwise. */
const focusOf = new Map<string, ReleaseFocusChoice>();
/** Per repo: the issues in no release may go while the focus holds (off unless set here). */
const overflowOf = new Map<string, boolean>();
/** The issues a person let start without a release, per repository. */
const admittedOf = new Map<string, Set<number>>();
/** The demo's urgent issue without a release, in a repository whose release is held. */
const URGENT_DEMO = "tools-team/prism-infra";

/**
 * What the choice means with the open releases `open` (next first), like the core's `focus`;
 * `labelled` when a next release without a version holds issues (`release:next`).
 */
function demoFocus(
  choice: ReleaseFocusChoice,
  open: readonly DemoRelease[],
  labelled = false,
  planned: readonly PlannedRelease[] = [],
  allowed = false,
): ReleaseFocus {
  const permit = allowed ? { overflow_allowed: true } : {};
  if (choice.kind === "all") return { choice, active: false, ...permit };
  const next = open[0];
  // Nothing of the focused release left to start: every member is done or waits (in progress or
  // on another issue), and the focus holds (nothing outside it starts, the next release neither,
  // unless the person allowed the issues in no release).
  const stuck = (id: number) => {
    const members = planned.find((r) => r.id === id)?.items.filter((i) => i.repo === undefined);
    return (
      members !== undefined &&
      members.length > 0 &&
      members.every(
        (i) =>
          i.state === "merged" ||
          i.state === "closed" ||
          i.state === "in-progress" ||
          (i.blockers ?? []).length > 0,
      )
    );
  };
  const held = (id: number) =>
    stuck(id) ? { held: true, ...(allowed ? { overflow: true } : {}), ...permit } : permit;
  if (choice.kind === "release") {
    const chosen = open.find((r) => r.id === choice.id);
    if (chosen !== undefined) {
      return {
        choice,
        active: true,
        release_id: chosen.id,
        title: chosen.title,
        ...held(chosen.id),
      };
    }
    if (next === undefined) return { choice, active: labelled, fallback: true, ...permit };
    return {
      choice,
      active: true,
      release_id: next.id,
      title: next.title,
      fallback: true,
      ...held(next.id),
    };
  }
  if (next === undefined) return { choice, active: labelled, ...permit };
  return {
    choice,
    active: true,
    release_id: next.id,
    title: next.title,
    ...held(next.id),
  };
}

/** The repos the demo seeds a release for; the others (every repo is listed) start with none. */
const SEEDED = 9;

/**
 * The demo's start: the first repo plans v1.4.0 and v1.5.0, the next ones one release, docs and
 * the rest none. The second repo's release is overdue, as a release whose date passed shows
 * (#1499).
 */
function seedReleases(key: string, index: number): DemoRelease[] {
  if (key.endsWith("-docs") || index >= SEEDED) return [];
  const first: DemoRelease = { id: 1, title: "v1.4.0", due: "2026-12-01" };
  if (index === 1) return [{ ...first, due: "2026-11-11" }];
  return index === 0 ? [first, { id: 2, title: "v1.5.0" }] : [first];
}

/** The demo's closed releases (#1419): the first repo has two from before, the others none. */
function closedList(key: string, index = indexOf(key)): DemoRelease[] {
  const own = closedOf.get(key);
  if (own !== undefined) return own;
  const seeded: DemoRelease[] =
    index === 0 && !key.endsWith("-docs")
      ? [
          { id: 91, title: "v1.3.0", due: "2026-10-15" },
          { id: 90, title: "v1.2.0" },
        ]
      : [];
  closedOf.set(key, seeded);
  return seeded;
}

/** Closed releases as the core lists them: the highest version first. */
function closedShown(key: string, index: number): { id: number; title: string; due?: string }[] {
  return [...closedList(key, index)]
    .sort((a, b) => {
      const [pa, pb] = [parts(a.title), parts(b.title)];
      for (let i = 0; i < Math.max(pa.length, pb.length); i += 1) {
        const d = (pb[i] ?? 0) - (pa[i] ?? 0);
        if (d !== 0) return d;
      }
      return b.id - a.id;
    })
    .map((r) => ({ id: r.id, title: r.title, ...(r.due === undefined ? {} : { due: r.due }) }));
}

function releases(key: string, index: number): DemoRelease[] {
  const own = releasesOf.get(key);
  if (own !== undefined) return own;
  const seeded = seedReleases(key, index);
  releasesOf.set(key, seeded);
  return seeded;
}

/** Major, minor, patch of a version title, for the order of the releases. */
function parts(title: string): number[] {
  return (title.match(/\d+/g) ?? []).map(Number);
}

function byVersion(a: DemoRelease, b: DemoRelease): number {
  if ((a.due !== undefined) !== (b.due !== undefined)) return a.due === undefined ? 1 : -1;
  const [pa, pb] = [parts(a.title), parts(b.title)];
  for (let i = 0; i < Math.max(pa.length, pb.length); i += 1) {
    const d = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (d !== 0) return d;
  }
  return a.id - b.id;
}

/** Open releases, the next one first. */
function ordered(key: string, index: number): DemoRelease[] {
  return [...releases(key, index)].sort(byVersion);
}

/** The items of the demo's later releases at the start: two open issues of the first repo. */
function seededLater(repo: ReadModel["repos"][number] | undefined): ReleaseItem[] {
  return (repo?.issues ?? [])
    .filter((i) => i.readiness === "ready")
    .slice(0, 2)
    .map((issue) => itemOf(issue, "milestone"));
}

/** Per issue (`account/owner/name#n`): its labels after a batch edit in this tab (#1707). */
const labelsOf = new Map<string, readonly string[]>();

/** The labels of issue `n` of repo `key`: edited in this tab, else the read model's. */
function labelsFor(key: string, n: number): readonly string[] {
  const edited = labelsOf.get(`${key}#${String(n)}`);
  if (edited !== undefined) return edited;
  const repo = readModel().repos.find((r) => `${r.account_id}/${r.full_name}` === key);
  return repo?.issues.find((i) => i.number === n)?.labels ?? [];
}

/**
 * The demo dispatcher's order of the open items (#1716): by priority, then the older issue first,
 * as the score orders them when nothing else differs. Done items have no place.
 */
function queuePlaces(items: readonly ReleaseItem[], key: string): ReadonlyMap<number, number> {
  const open = items
    .filter((i) => i.state === "open" || i.state === "in-progress")
    .map((i) => withLabels(key, i));
  const unique = [...new Map(open.map((i) => [i.number, i])).values()];
  unique.sort(
    (a, b) =>
      priorityOf(a.labels ?? [], DEFAULT_PRIORITY_NAMES) -
        priorityOf(b.labels ?? [], DEFAULT_PRIORITY_NAMES) || a.number - b.number,
  );
  return new Map(unique.map((i, index) => [i.number, index]));
}

/** An item in by priority carries `priority:p0`, as on a real forge, until a batch edits it. */
function withLabels(key: string, item: ReleaseItem): ReleaseItem {
  const labels = labelsFor(key, item.number);
  const p0 =
    item.reason === "priority" &&
    !labelsOf.has(`${key}#${String(item.number)}`) &&
    !labels.some((l) => priorityOfLabel(l, DEFAULT_PRIORITY_NAMES) !== null);
  return { ...item, labels: p0 ? [...labels, DEFAULT_PRIORITY_NAMES[0] ?? "priority:p0"] : labels };
}

/** `change_issues_labels` (#1707): the same change on every issue, one outcome each. */
function changeLabels(args: Args) {
  const key = keyOf(args);
  const change = args["change"] as { add: readonly string[]; remove: readonly string[] };
  const removed = new Set(change.remove.map((l) => l.toLowerCase()));
  return numbersOf(args).map((number) => {
    const before = labelsFor(key, number);
    const add = change.add.filter((a) => !before.some((l) => l.toLowerCase() === a.toLowerCase()));
    const remove = before.filter((l) => removed.has(l.toLowerCase()));
    labelsOf.set(`${key}#${String(number)}`, [
      ...before.filter((l) => !removed.has(l.toLowerCase())),
      ...add,
    ]);
    return { number, change: { add, remove } };
  });
}

/** `set_issues_priority` (#1707): every issue left with exactly `priority:p<level>`. */
function setPriorities(args: Args) {
  const key = keyOf(args);
  const level = Math.min(3, Math.max(0, Number(args["level"])));
  const label = DEFAULT_PRIORITY_NAMES[level] ?? `priority:p${String(level)}`;
  return numbersOf(args).map((number) => {
    const before = labelsFor(key, number);
    const remove = before.filter(
      (l) => priorityOfLabel(l, DEFAULT_PRIORITY_NAMES) !== null && l !== label,
    );
    const add = before.includes(label) ? [] : [label];
    labelsOf.set(`${key}#${String(number)}`, [
      ...before.filter((l) => !remove.includes(l)),
      ...add,
    ]);
    return { number, change: { add, remove } };
  });
}

function itemOf(issue: IssueModel, reason: ReleaseItem["reason"]): ReleaseItem {
  return {
    number: issue.number,
    title: issue.title,
    html_url: issue.html_url,
    state: issue.readiness === "in-progress" ? "in-progress" : "open",
    reason,
  };
}

function report(): ReleaseReport {
  const base = releaseReport();
  const model = readModel();
  return {
    ...base,
    repos: base.repos.map((repo, index) => {
      const key = `${repo.account_id}/${repo.full_name}`;
      const open = ordered(key, index);
      const next = open[0];
      const hand = placed.get(key) ?? new Map<number, { place: Place; item: ReleaseItem }>();
      const done = finished.get(key) ?? new Set<number>();
      const inNext = (place: Place) => place === "next" || place === next?.id;
      // The next release: the poll's items unless moved or cut, then the ones put there by hand.
      const items: ReleaseItem[] = [
        ...[...hand.values()]
          .filter((h) => inNext(h.place))
          .map((h) => ({ ...h.item, reason: next === undefined ? "label" : "milestone" }) as const),
        ...repo.release.items.filter((i) => !done.has(i.number) && !hand.has(i.number)),
      ];
      const later = seededLater(
        index === 0 ? model.repos.find((r) => `${r.account_id}/${r.full_name}` === key) : undefined,
      );
      const planned: PlannedRelease[] = open.map((r, i) => ({
        id: r.id,
        title: r.title,
        ...(r.due === undefined ? {} : { due: r.due }),
        next: i === 0,
        items:
          i === 0
            ? items
            : [
                ...[...hand.values()]
                  .filter((h) => h.place === r.id)
                  .map((h) => ({ ...h.item, reason: "milestone" as const })),
                ...(r.id === 2 ? later.filter((l) => !hand.has(l.number)) : []),
              ],
      }));
      const place = queuePlaces([...items, ...planned.flatMap((r) => r.items)], key);
      const shown = (i: ReleaseItem) => {
        const labelled = withLabels(key, i);
        const queue = place.get(i.number);
        return queue === undefined ? labelled : { ...labelled, queue };
      };
      return {
        ...repo,
        release: {
          ...repo.release,
          items: items.map(shown),
          ...(planned.length === 0
            ? {}
            : {
                releases: planned.map((r) => ({
                  ...r,
                  items: r.items.map(shown),
                })),
              }),
          focus: demoFocus(
            focusOf.get(key) ?? { kind: "next" },
            open,
            items.length > 0,
            planned,
            overflowOf.get(key) ?? false,
          ),
          ...(closedShown(key, index).length === 0 ? {} : { closed: closedShown(key, index) }),
        },
      };
    }),
  };
}

function model(): ReadModel {
  const base = readModel();
  const plans = report().repos;
  return {
    ...base,
    repos: base.repos.map((repo) => {
      const plan = plans.find(
        (p) => p.account_id === repo.account_id && p.full_name === repo.full_name,
      );
      const release = plan?.release ?? { enabled: true, items: [] };
      const next = release.releases?.find((r) => r.next === true);
      const key = `${repo.account_id}/${repo.full_name}`;
      const admitted = admittedOf.get(key);
      const urgent: number[] = [];
      const admittedReady: number[] = [];
      const mapped = {
        ...repo,
        release,
        issues: repo.issues.map((issue) => {
          const own = release.releases?.find((r) => r.items.some((i) => i.number === issue.number));
          // The milestone is what makes a member (#1530): a pulled-in issue has none of its own.
          const ownItem = own?.items.find((i) => i.number === issue.number);
          const member =
            own !== undefined && ownItem !== undefined && ownItem.reason !== "dependency";
          const titles = new Set(release.releases?.map((r) => r.title));
          const { milestone, ...rest } = issue;
          const keep = milestone !== undefined && !titles.has(milestone) ? { milestone } : {};
          const item = release.items.find((i) => i.number === issue.number);
          const title = own?.title ?? (item === undefined ? undefined : next?.title);
          // Outside the focus: a focused release that does not hold it (dependencies aside).
          const focus = release.focus;
          const focused = release.releases?.find((r) => r.id === focus?.release_id);
          // While it overflows, an issue in no release is in too.
          const free = own === undefined && item === undefined;
          const inFocus =
            focus?.active !== true ||
            (focus.overflow === true && free) ||
            (free && admitted?.has(issue.number) === true) ||
            (focused?.items.some((i) => i.number === issue.number) ?? false) ||
            ((focused === undefined || focused.next === true) && item !== undefined);
          const own_labels = labelsFor(key, issue.number);
          // The held demo repository's ready issue is urgent, so its card asks about it.
          const labels =
            repo.full_name === URGENT_DEMO && free && issue.readiness === "ready"
              ? [
                  ...own_labels.filter((l) => priorityOfLabel(l, DEFAULT_PRIORITY_NAMES) === null),
                  "priority:p1",
                ]
              : own_labels;
          if (focus?.held === true && free && issue.readiness === "ready") {
            if (admitted?.has(issue.number) === true) admittedReady.push(issue.number);
            else if (!inFocus && priorityOf(labels, DEFAULT_PRIORITY_NAMES) <= 1) {
              urgent.push(issue.number);
            }
          }
          return {
            ...rest,
            labels,
            ...(member ? { milestone: own.title } : keep),
            ...(inFocus ? {} : { outside_focus: true }),
            ...(item === undefined ? {} : { release: item.reason, next_release: true }),
            ...(title === undefined ? {} : { release_title: title }),
          };
        }),
      };
      if (release.focus?.held !== true) return mapped;
      return {
        ...mapped,
        release: {
          ...release,
          focus: {
            ...release.focus,
            urgent,
            ...(admittedReady.length > 0 ? { admitted_ready: true } : {}),
          },
        },
      };
    }),
  };
}

function numbersOf(args: Args): number[] {
  const raw = args["numbers"];
  return Array.isArray(raw) ? raw.filter((n): n is number => typeof n === "number") : [];
}

/** Puts issues at `place`; the item keeps its title and state from the board or the release. */
function place(key: string, numbers: readonly number[], to: Place): number[] {
  const hand = placed.get(key) ?? new Map<number, { place: Place; item: ReleaseItem }>();
  const repo = readModel().repos.find((r) => `${r.account_id}/${r.full_name}` === key);
  const known = report()
    .repos.find((r) => `${r.account_id}/${r.full_name}` === key)
    ?.release.releases?.flatMap((r) => r.items);
  for (const n of numbers) {
    const issue = repo?.issues.find((i) => i.number === n);
    const item =
      hand.get(n)?.item ??
      known?.find((i) => i.number === n) ??
      (issue === undefined ? undefined : itemOf(issue, "label"));
    if (item === undefined) continue;
    hand.set(n, { place: to, item: { ...item, reason: "label" } });
  }
  placed.set(key, hand);
  return [...numbers];
}

function membership(args: Args): number[] {
  return place(keyOf(args), numbersOf(args), args["include"] === true ? "next" : "none");
}

function assign(args: Args): number[] {
  const to = args["to"];
  const dest =
    typeof to === "object" && to !== null ? (to as { kind?: unknown; id?: unknown }) : {};
  const target: Place =
    dest.kind === "release" && typeof dest.id === "number"
      ? dest.id
      : dest.kind === "next"
        ? "next"
        : "none";
  return place(keyOf(args), numbersOf(args), target);
}

function indexOf(key: string): number {
  return releaseReport().repos.findIndex((r) => `${r.account_id}/${r.full_name}` === key);
}

function milestone(args: Args) {
  const key = keyOf(args);
  const next = ordered(key, indexOf(key))[0];
  return next === undefined
    ? { title: null, due: null, open: 0, ambiguous: false }
    : { title: next.title, due: next.due ?? null, open: 1, ambiguous: false };
}

function create(args: Args) {
  const key = keyOf(args);
  const title = str(args, "title").trim();
  const list = releases(key, indexOf(key));
  if (title === "" || list.some((r) => r.title.toLowerCase() === title.toLowerCase())) {
    throw new Error(`a release named ${title} exists`);
  }
  nextId += 1;
  const created = { id: nextId, title };
  releasesOf.set(key, [...list, created]);
  const next = ordered(key, indexOf(key))[0];
  return { id: created.id, title, next: next?.id === created.id, moved: [] };
}

function cut(args: Args) {
  const key = keyOf(args);
  const index = indexOf(key);
  const repo = report().repos.find((r) => `${r.account_id}/${r.full_name}` === key);
  const members = repo?.release.items ?? [];
  const labelled = members.filter((i) => i.reason === "label").map((i) => i.number);
  const done = finished.get(key) ?? new Set<number>();
  for (const item of members) done.add(item.number);
  finished.set(key, done);
  const hand = placed.get(key);
  const current = ordered(key, index)[0];
  for (const item of members) {
    const h = hand?.get(item.number);
    if (h !== undefined && (h.place === "next" || h.place === current?.id)) {
      hand?.delete(item.number);
    }
  }
  const close = args["closeMilestone"] === true && current !== undefined;
  if (close)
    releasesOf.set(
      key,
      releases(key, index).filter((r) => r.id !== current.id),
    );
  const next = str(args, "next").trim();
  if (next !== "") create({ ...args, title: next });
  return {
    unlabelled: labelled,
    milestone_closed: close ? current.title : null,
    milestone_kept: null,
    started: next === "" ? null : next,
  };
}

/** The release `milestone` of the demo with its items as the release view shows them. */
function plannedOf(args: Args): {
  key: string;
  all: readonly PlannedRelease[];
  own: PlannedRelease | undefined;
} {
  const key = keyOf(args);
  const all =
    report().repos.find((r) => `${r.account_id}/${r.full_name}` === key)?.release.releases ?? [];
  return { key, all, own: all.find((r) => r.id === args["milestone"]) };
}

const isOpen = (i: ReleaseItem) => i.state === "open" || i.state === "in-progress";

/** "Release entfernen …" (#1476): what it would do. The demo has no runs, tags or groups. */
function removePreview(args: Args) {
  const { all, own } = plannedOf(args);
  const others = all.filter((r) => r.id !== own?.id).map((r) => ({ id: r.id, title: r.title }));
  return {
    id: own?.id ?? 0,
    title: own?.title ?? "",
    next: own?.next === true,
    open: (own?.items ?? []).filter(isOpen).map((i) => ({ number: i.number, title: i.title })),
    closed: (own?.items ?? []).filter((i) => !isOpen(i)).length,
    others,
    next_after: others[0]?.title ?? null,
    refusal: own === undefined ? { reason: "not_found" } : null,
    delete_refusal: null,
    tag: null,
  };
}

function drop(args: Args) {
  const raw = args["request"];
  const request = (typeof raw === "object" && raw !== null ? raw : {}) as {
    milestone?: unknown;
    mode?: unknown;
    open_to?: { kind?: unknown; id?: unknown };
  };
  const { key, all, own } = plannedOf({ ...args, milestone: request.milestone });
  if (own === undefined) return { outcome: "refused", refusal: { reason: "not_found" } };
  const after = all.find((r) => r.id !== own.id);
  const to = request.open_to ?? {};
  const target: Place =
    to.kind === "release" && typeof to.id === "number"
      ? to.id
      : to.kind === "next"
        ? (after?.id ?? "next")
        : "none";
  const open = own.items.filter(isOpen).map((i) => i.number);
  const moved = place(key, open, target);
  const remaining = releases(key, indexOf(key));
  releasesOf.set(
    key,
    remaining.filter((r) => r.id !== own.id),
  );
  const close = request.mode === "close";
  // A closed release can be reopened (#1499).
  const kept = remaining.find((r) => r.id === own.id);
  if (close && kept !== undefined) closedOf.set(key, [...closedList(key), kept]);
  return {
    outcome: "done",
    title: own.title,
    mode: close ? "close" : "delete",
    moved,
    moved_to: typeof target === "number" ? (all.find((r) => r.id === target)?.title ?? null) : null,
    unlinked: [],
    tag_deleted: null,
    tag_failed: null,
  };
}

/** How long the demo's forge takes per issue it moves, so the row shows its steps (#1512). */
const DEMO_STEP_MS = 900;

/**
 * `release_remove` with its steps (#1512): the demo moves one issue after the other, as a slow
 * forge would, then removes the release.
 */
export async function demoRemoveRelease(
  args: Args,
  onStep: (step: unknown) => void,
  wait: (ms: number) => Promise<void> = (ms) =>
    new Promise((resolve) => {
      setTimeout(resolve, ms);
    }),
): Promise<unknown> {
  const raw = args["request"];
  const request = (typeof raw === "object" && raw !== null ? raw : {}) as { milestone?: unknown };
  const { own } = plannedOf({ ...args, milestone: request.milestone });
  const total = (own?.items ?? []).filter(isOpen).length;
  if (own !== undefined && total > 0) {
    onStep({ step: "move", done: 0, total });
    for (let done = 1; done <= total; done += 1) {
      await wait(DEMO_STEP_MS);
      onStep({ step: "move", done, total });
    }
  }
  if (own !== undefined) {
    onStep({ step: "milestone" });
    await wait(DEMO_STEP_MS);
  }
  return drop(args);
}

/** A release of the demo by id, open or closed in this tab. */
function anyRelease(key: string, id: unknown): { release: DemoRelease; open: boolean } | null {
  const open = releases(key, indexOf(key)).find((r) => r.id === id);
  if (open !== undefined) return { release: open, open: true };
  const closed = closedList(key).find((r) => r.id === id);
  return closed === undefined ? null : { release: closed, open: false };
}

/** "Bearbeiten …" (#1499): the demo's forge is a Forgejo, so a due date cannot be removed. */
function editView(args: Args) {
  const key = keyOf(args);
  const found = anyRelease(key, args["milestone"]);
  if (found === null) return null;
  const { release, open } = found;
  const all = [...releases(key, indexOf(key)), ...closedList(key)];
  return {
    id: release.id,
    title: release.title,
    due: release.due ?? null,
    description: release.description ?? "",
    open,
    group: false,
    can_clear_due: !str(args, "account").includes("forgejo"),
    taken: all.filter((r) => r.id !== release.id).map((r) => r.title),
    run: null,
  };
}

function edit(args: Args) {
  const key = keyOf(args);
  const raw = args["request"];
  const request = (typeof raw === "object" && raw !== null ? raw : {}) as {
    milestone?: unknown;
    title?: unknown;
    due?: { kind?: unknown; date?: unknown };
    description?: unknown;
    open?: unknown;
    trigger?: unknown;
    confirmed?: unknown;
  };
  const found = anyRelease(key, request.milestone);
  if (found === null) return { outcome: "refused", refusal: { reason: "not_found" } };
  // An older release reopened from the closed ones asks first when it becomes the next (#1419).
  if (request.trigger === "reopen_closed" && request.confirmed !== true && !found.open) {
    const before = ordered(key, indexOf(key))[0];
    const after = [...releases(key, indexOf(key)), found.release].sort(byVersion)[0];
    if (after?.id === found.release.id) {
      return {
        outcome: "confirm",
        warnings: [
          {
            warning: "next_changes",
            before: before?.title ?? null,
            after: after.title,
            tie: false,
          },
        ],
      };
    }
  }
  const title = typeof request.title === "string" ? request.title.trim() : found.release.title;
  const all = [...releases(key, indexOf(key)), ...closedList(key)];
  const taken = all.find(
    (r) => r.id !== found.release.id && r.title.toLowerCase() === title.toLowerCase(),
  );
  if (taken !== undefined) {
    return { outcome: "refused", refusal: { reason: "taken", title: taken.title } };
  }
  const due =
    request.due?.kind === "set" && typeof request.due.date === "string"
      ? request.due.date
      : request.due?.kind === "clear"
        ? undefined
        : found.release.due;
  const description =
    typeof request.description === "string" ? request.description : found.release.description;
  const changed: DemoRelease = {
    id: found.release.id,
    title,
    ...(due === undefined ? {} : { due }),
    ...(description === undefined ? {} : { description }),
  };
  const open = typeof request.open === "boolean" ? request.open : found.open;
  const without = (list: readonly DemoRelease[]) => list.filter((r) => r.id !== changed.id);
  releasesOf.set(
    key,
    open
      ? [...without(releases(key, indexOf(key))), changed]
      : without(releases(key, indexOf(key))),
  );
  closedOf.set(key, open ? without(closedList(key)) : [...without(closedList(key)), changed]);
  const next = ordered(key, indexOf(key))[0];
  return {
    outcome: "done",
    title,
    due: due ?? null,
    open,
    next: next?.title ?? null,
  };
}

/** The next free version: the minor after the open releases, or a patch of the next one. */
function suggest(args: Args) {
  const key = keyOf(args);
  const open = ordered(key, indexOf(key));
  const last = open[open.length - 1];
  const [major = 1, minor = 3] = last === undefined ? [] : parts(last.title);
  const version =
    args["newRelease"] === true || last === undefined
      ? `v${String(major)}.${String(minor + 1)}.0`
      : last.title;
  return {
    outcome: "suggested",
    suggestion: {
      version,
      summary: "minor because of #12, #15",
      basis: {
        kind: "raised",
        part: "minor",
        applied: "minor",
        issues: [12, 15],
        below_one: false,
      },
      last: { version: `v${String(major)}.${String(minor)}.0`, origin: "milestone" },
    },
  };
}

function setFocus(args: Args): ReleaseFocusChoice {
  const raw = args["focus"];
  const f = typeof raw === "object" && raw !== null ? (raw as Record<string, unknown>) : {};
  const choice: ReleaseFocusChoice =
    f["kind"] === "all"
      ? { kind: "all" }
      : f["kind"] === "release" && typeof f["id"] === "number"
        ? { kind: "release", id: f["id"], title: typeof f["title"] === "string" ? f["title"] : "" }
        : { kind: "next" };
  focusOf.set(keyOf(args), choice);
  return choice;
}

function admit(args: Args): void {
  const key = keyOf(args);
  admittedOf.set(key, new Set([...(admittedOf.get(key) ?? []), ...numbersOf(args)]));
}

function setOverflow(args: Args): boolean {
  const allowed = args["allowed"] === true;
  overflowOf.set(keyOf(args), allowed);
  return allowed;
}

/** The demo's streaming release commands (#1512), run by the browser platform's `invokeStream`. */
export const releaseStreams: Readonly<
  Record<string, (args: Args, onStep: (step: unknown) => void) => Promise<unknown>>
> = {
  release_remove: (args, onStep) => demoRemoveRelease(args, onStep),
};

export const releaseHandlers: Readonly<Record<string, (args: Args) => unknown>> = {
  orchestrator_read_model: () => model(),
  release_status: () => report(),
  planned_milestone: milestone,
  release_membership: membership,
  release_assign: assign,
  release_create: create,
  release_cut: cut,
  release_remove_preview: removePreview,
  release_remove: drop,
  release_edit_view: editView,
  release_edit: edit,
  version_suggest: suggest,
  set_release_focus: setFocus,
  set_release_focus_overflow: setOverflow,
  release_focus_admit: admit,
  change_issues_labels: changeLabels,
  set_issues_priority: setPriorities,
};
