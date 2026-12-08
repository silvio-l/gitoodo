// The one release element of a release row (#1499): "v1.5.5 · due 11 Nov · 12 open". For
// the person a release is one thing; that the forge keeps it as a milestone is said only where
// the forge matters (the element's tooltip, forge errors). The element opens the release's menu
// (edit, close, remove, the autopilot's choice); edits show at once and roll back on failure.

import { closedMilestone, type ReleaseRun } from "../../core/releaseRun";
import type {
  PlannedRelease,
  ReleaseFocus,
  ReleaseFocusChoice,
  ReleaseItem,
} from "../../core/types";
import { formatDate, formatDayMonth, t, tp } from "../../i18n";
import { releaseProgress, type ReleaseRepoView } from "./release";
import { PENDING_MS } from "./releaseEdit";

/** The due date as the element says it. */
export type DueState =
  | { readonly kind: "none" }
  | { readonly kind: "due"; readonly date: Date }
  | { readonly kind: "overdue"; readonly date: Date };

/** `YYYY-MM-DD` as a local date, `null` when it is none. */
function localDate(due: string | null | undefined): Date | null {
  if (due === null || due === undefined) return null;
  const at = Date.parse(`${due}T00:00:00`);
  return Number.isNaN(at) ? null : new Date(at);
}

/** Overdue from the day after the due date: on the day itself it is still due. */
export function dueState(due: string | null | undefined, now: Date): DueState {
  const date = localDate(due);
  if (date === null) return { kind: "none" };
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  return date < today ? { kind: "overdue", date } : { kind: "due", date };
}

/** "11. Nov." in the current year, "11. Nov. 2027" otherwise. */
export function shortDate(date: Date, now: Date): string {
  return date.getFullYear() === now.getFullYear() ? formatDayMonth(date) : formatDate(date);
}

/** The parts of the element after the version: the due date and the open issues. */
export function chipParts(
  due: string | null | undefined,
  open: number | null,
  now: Date,
): readonly string[] {
  const parts: string[] = [];
  const state = dueState(due, now);
  if (state.kind === "due") parts.push(t("releaseMenu.due", { date: shortDate(state.date, now) }));
  if (state.kind === "overdue") {
    parts.push(t("releaseMenu.overdue", { date: shortDate(state.date, now) }));
  }
  if (open !== null) parts.push(tp("releaseMenu.open", open));
  return parts;
}

/** A date `days` after `now` as `YYYY-MM-DD`, the suggestion of "Datum verschieben". */
export function isoDay(now: Date, days = 0): string {
  const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() + days);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${String(d.getFullYear())}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** A release edited in this view and not yet seen in the report: what it shows meanwhile. */
export interface ReleaseOverlay {
  readonly title?: string;
  /** `null`: the due date was removed. */
  readonly due?: string | null;
  /** Removed or closed: gone from the view until reopened. */
  readonly closed?: boolean;
  /** Where its open issues went when it went (#1512): a release id, the next release or none. */
  readonly moved?: { readonly numbers: readonly number[]; readonly to: number | "next" | "none" };
  /** Reopened (#1512): shown again until the report has it. */
  readonly restore?: PlannedRelease;
  /** When the forge confirmed it (ms); `PENDING_MS` later the report alone counts. */
  readonly saved?: number;
}

/** `account/repo#id`, the key of [`ReleaseOverlay`]s. */
export function overlayKey(repoKey: string, id: number): string {
  return `${repoKey}#${String(id)}`;
}

/** The repo key and release id of an overlay key. */
function keyParts(key: string): { readonly repo: string; readonly id: number } {
  const at = key.lastIndexOf("#");
  return { repo: key.slice(0, at), id: Number(key.slice(at + 1)) };
}

/** Adds `extra` to `items`, each number once. */
function joined(items: readonly ReleaseItem[], extra: readonly ReleaseItem[]): ReleaseItem[] {
  const known = new Set(items.map((i) => i.number));
  return [...items, ...extra.filter((i) => !known.has(i.number))];
}

/**
 * The repos with the edits made in the app applied, so they show at once and stay until the
 * classifier's report has them (#1512): the report lags behind the forge until its next poll of
 * the repo, which can take minutes. An edit the report shows has no effect any more; after
 * `PENDING_MS` the report alone counts. A gone release takes its open issues to where they went;
 * when it was the next one, the release after it becomes next.
 */
export function withOverlays(
  repos: readonly ReleaseRepoView[],
  all: ReadonlyMap<string, ReleaseOverlay>,
  now: number,
): readonly ReleaseRepoView[] {
  const live = [...all].filter(([, o]) => o.saved === undefined || now - o.saved <= PENDING_MS);
  if (live.length === 0) return repos;
  return repos.map((repo) => {
    const own = new Map(
      live
        .filter(([key]) => keyParts(key).repo === repo.key)
        .map(([key, o]) => [keyParts(key).id, o]),
    );
    if (own.size === 0) return repo;
    const read = repo.releases ?? [];
    const restored = [...own].flatMap(([id, o]) =>
      o.restore === undefined || read.some((r) => r.id === id) ? [] : [o.restore],
    );
    const gone = read.filter(
      (r) => own.get(r.id)?.closed === true && own.get(r.id)?.restore === undefined,
    );
    // A closed release reopened here leaves the closed ones at once (#1419).
    const closed = (repo.closed ?? []).filter((c) => own.get(c.id)?.restore === undefined);
    if (
      restored.length === 0 &&
      gone.length === 0 &&
      closed.length === (repo.closed ?? []).length &&
      !read.some((r) => {
        const o = own.get(r.id);
        return o !== undefined && (o.title !== undefined || o.due !== undefined);
      })
    ) {
      return repo;
    }
    const goneIds = new Set(gone.map((r) => r.id));
    const nextGone = read.some((r) => r.next === true && goneIds.has(r.id));
    let releases: PlannedRelease[] = [...read, ...restored.map((r) => ({ ...r, next: false }))]
      .filter((r) => !goneIds.has(r.id))
      .map((r) => {
        const o = own.get(r.id);
        if (o === undefined || (o.title === undefined && o.due === undefined)) return r;
        const due = o.due === undefined ? r.due : (o.due ?? undefined);
        return {
          id: r.id,
          ...(r.next === undefined ? {} : { next: r.next }),
          items: r.items,
          title: o.title ?? r.title,
          ...(due === undefined ? {} : { due }),
        };
      });
    let items: readonly ReleaseItem[] = repo.items;
    if (nextGone) {
      const [first, ...rest] = releases;
      releases = first === undefined ? [] : [{ ...first, next: true }, ...rest];
      items = first?.items ?? [];
    }
    // The open issues of a gone release show where they went.
    for (const release of gone) {
      const moved = own.get(release.id)?.moved;
      if (moved === undefined || moved.to === "none") continue;
      const numbers = new Set(moved.numbers);
      const went = release.items.filter((i) => numbers.has(i.number));
      const target =
        moved.to === "next" ? (releases.find((r) => r.next === true)?.id ?? null) : moved.to;
      releases = releases.map((r) =>
        r.id === target ? { ...r, items: joined(r.items, went) } : r,
      );
      if (target === null || releases.some((r) => r.id === target && r.next === true)) {
        items = joined(items, went);
      }
    }
    // The autopilot worked on a release that went: it works on what the core picks next.
    const focus =
      repo.focus?.release_id !== undefined && goneIds.has(repo.focus.release_id)
        ? {
            ...focusFor(repo.focus.choice, releases),
            ...(repo.focus.overflow_allowed === undefined
              ? {}
              : { overflow_allowed: repo.focus.overflow_allowed }),
          }
        : repo.focus;
    const shown: ReleaseRepoView = {
      key: repo.key,
      accountId: repo.accountId,
      fullName: repo.fullName,
      items,
      progress: items === repo.items ? repo.progress : releaseProgress(items),
      ...(focus === undefined ? {} : { focus }),
      ...(closed.length === 0 ? {} : { closed }),
    };
    return releases.length === 0 ? shown : { ...shown, releases };
  });
}

/**
 * `all` with a closed overlay for every release whose run closed its milestone, so a completed
 * release leaves the view as soon as its run says so, not with the classifier's next poll (which
 * can take a minute or more). The overlay holds while the run is listed; by then the report has
 * the release closed. An overlay made in this view for the same release stays as it is.
 */
export function runOverlays(
  runs: readonly ReleaseRun[],
  all: ReadonlyMap<string, ReleaseOverlay>,
): ReadonlyMap<string, ReleaseOverlay> {
  const closed = runs.filter(closedMilestone).map((run) => {
    const repo = `${run.event.account}/${run.event.repo}`;
    return overlayKey(repo, run.event.milestone.id);
  });
  const added = closed.filter((key) => !all.has(key));
  if (added.length === 0) return all;
  const out = new Map(all);
  for (const key of added) out.set(key, { closed: true });
  return out;
}

/**
 * The autopilot's choice for a repo made in this view (#1512), before the classifier's report
 * has it. The row and the menu read the same repo focus, so they never disagree.
 */
export interface FocusOverlay {
  readonly choice: ReleaseFocusChoice;
  /** When it was stored (ms); absent while it is being saved. */
  readonly saved?: number;
}

/** What `choice` means with the open releases `releases` (next first), as the core works it out. */
export function focusFor(
  choice: ReleaseFocusChoice,
  releases: readonly PlannedRelease[],
): ReleaseFocus {
  if (choice.kind === "all") return { choice, active: false };
  const next = releases.find((r) => r.next === true);
  const chosen = choice.kind === "release" ? releases.find((r) => r.id === choice.id) : next;
  const target = chosen ?? next;
  if (target === undefined) return { choice, active: false };
  return {
    choice,
    active: true,
    release_id: target.id,
    title: target.title,
    ...(chosen === undefined ? { fallback: true } : {}),
  };
}

/**
 * The repos with the autopilot choices of this view applied: a choice holds until the report
 * shows it, or `PENDING_MS` after it was stored.
 */
export function withFocus(
  repos: readonly ReleaseRepoView[],
  all: ReadonlyMap<string, FocusOverlay>,
  now: number,
): readonly ReleaseRepoView[] {
  if (all.size === 0) return repos;
  return repos.map((repo) => {
    const o = all.get(repo.key);
    if (o === undefined || (o.saved !== undefined && now - o.saved > PENDING_MS)) return repo;
    const read = repo.focus?.choice ?? { kind: "next" };
    if (sameChoice(read, o.choice) && o.saved !== undefined) return repo;
    return { ...repo, focus: focusFor(o.choice, repo.releases ?? []) };
  });
}

function sameChoice(a: ReleaseFocusChoice, b: ReleaseFocusChoice): boolean {
  return a.kind === b.kind && (a.kind !== "release" || (b.kind === "release" && a.id === b.id));
}
