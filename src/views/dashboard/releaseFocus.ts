// The autopilot's release focus (#1442, `docs/orchestrator/release.md`, "Release focus"): which
// release of a repository it starts new workers on. One choice per repository — the next
// release (default), one chosen release, or everything — set beside the release in the release
// view and in the repository's settings; the queue says what waits outside it.

import type {
  PlannedRelease,
  ReleaseFocus,
  ReleaseFocusChoice,
  ReleaseItem,
  RepoModel,
} from "../../core/types";
import type { ReleaseDestination } from "../../core/api";
import { t, tp } from "../../i18n";
import { READINESS_LABEL } from "./boardLabels";
import { heldRoots, type HeldRoot } from "./heldRoots";

/** How many root blockers the queue lists under a held release; the rest is counted. */
const HELD_ROOTS = 3;

/** One entry of the choice: its value for the select and what it stores. */
export interface FocusOption {
  readonly value: string;
  readonly label: string;
  readonly choice: ReleaseFocusChoice;
}

/** The select's value of a stored choice. */
export function focusValue(choice: ReleaseFocusChoice): string {
  if (choice.kind === "release") return `release:${String(choice.id)}`;
  return choice.kind;
}

/**
 * The choices for a repository with its open releases `releases` (next first): the next
 * release, each later one by its version, everything. A chosen release that is no longer open
 * stays listed (marked), so the select never shows a value it does not have.
 */
export function focusOptions(
  releases: readonly PlannedRelease[],
  current: ReleaseFocusChoice,
): readonly FocusOption[] {
  const next = releases.find((r) => r.next === true);
  const options: FocusOption[] = [
    {
      value: "next",
      label:
        next === undefined
          ? t("releaseFocus.next")
          : t("releaseFocus.nextNamed", { title: next.title }),
      choice: { kind: "next" },
    },
  ];
  for (const r of releases) {
    if (r.next === true) continue;
    options.push({
      value: `release:${String(r.id)}`,
      label: t("releaseFocus.only", { title: r.title }),
      choice: { kind: "release", id: r.id, title: r.title },
    });
  }
  if (current.kind === "release" && !releases.some((r) => r.id === current.id)) {
    options.push({
      value: focusValue(current),
      label: t("releaseFocus.gone", { title: current.title === "" ? "?" : current.title }),
      choice: current,
    });
  }
  options.push({ value: "all", label: t("releaseFocus.all"), choice: { kind: "all" } });
  return options;
}

/**
 * One sentence on what the focus means now, for the hint under the choice; `null` when nothing
 * is worth saying beyond the choice itself.
 */
export function focusNote(focus: ReleaseFocus | undefined): string | null {
  if (focus === undefined) return null;
  if (focus.unknown === true) return t("releaseFocus.unknown");
  if (focus.fallback === true) {
    return focus.title === undefined
      ? t("releaseFocus.fallbackNone")
      : t("releaseFocus.fallback", { title: focus.title });
  }
  if (focus.choice.kind !== "all" && !focus.active) return t("releaseFocus.noRelease");
  if (focus.held === true) {
    return focus.overflow === true
      ? t("releaseFocus.heldOverflow", { title: focusShort(focus) })
      : t("releaseFocus.held", { title: focusShort(focus) });
  }
  return null;
}

/** The short name of what the autopilot works on, e.g. "v1.5.5", "next release", "all issues". */
export function focusShort(focus: ReleaseFocus | undefined): string {
  if (focus?.active !== true) return t("releaseFocus.shortAll");
  return focus.title ?? t("releaseFocus.shortNext");
}

/** What the queue says about issues the focus leaves waiting; `null` when none does. */
export interface FocusWait {
  /** Ready issues that wait outside the focus. */
  readonly waiting: number;
  /** The focused release when one repository is in view, else `null`. */
  readonly title: string | null;
  /** Repositories in view whose focus leaves issues waiting. */
  readonly repos: number;
}

/** Counts the ready issues the release focus leaves waiting in `repos` (#1442). */
export function focusWait(repos: readonly RepoModel[]): FocusWait | null {
  // The same issues the queue would list without the focus (`repoQueue` in workerGrid.ts).
  const counts = repos
    .filter((r) => r.release?.focus?.active === true)
    .map((repo) => ({
      repo,
      waiting: repo.issues.filter(
        (i) =>
          i.readiness === "ready" &&
          i.outside_focus === true &&
          (i.lease ?? null) === null &&
          i.triage_waiting === undefined,
      ).length,
    }))
    .filter((c) => c.waiting > 0);
  const waiting = counts.reduce((sum, c) => sum + c.waiting, 0);
  if (waiting === 0) return null;
  const only = counts.length === 1 ? counts[0] : undefined;
  return {
    waiting,
    title: only === undefined ? null : focusShort(only.repo.release?.focus),
    repos: counts.length,
  };
}

/** One root blocker as the queue shows it under a held release. */
interface HeldRootView {
  readonly number: number;
  readonly title: string;
  readonly url: string;
  /** What it waits for itself, in plain words; `null` when nothing is known. */
  readonly state: string | null;
  /** "holds up 21 more"; `null` when nobody waits on it. */
  readonly holds: string | null;
}

/** The urgent issues without a release a held focus asks the person about. */
interface HeldUrgentView {
  readonly account: string;
  readonly repo: string;
  /** "2 urgent issues wait without a release". */
  readonly title: string;
  /** "Add to v1.0". */
  readonly include: string;
  /** Where "include" puts them. */
  readonly destination: ReleaseDestination;
  /** Every one of them: both choices act on all. */
  readonly numbers: readonly number[];
  /** The first [`HELD_ROOTS`] of them. */
  readonly shown: readonly {
    readonly number: number;
    readonly title: string;
    readonly url: string;
  }[];
  readonly more: string | null;
}

function heldUrgent(repo: RepoModel, focus: ReleaseFocus): HeldUrgentView | null {
  const numbers = new Set(focus.urgent ?? []);
  const issues = repo.issues.filter(
    (i) => numbers.has(i.number) && (i.lease ?? null) === null && i.triage_waiting === undefined,
  );
  if (issues.length === 0) return null;
  const rest = issues.length - HELD_ROOTS;
  return {
    account: repo.account_id,
    repo: repo.full_name,
    title: tp("releaseFocus.urgentTitle", issues.length),
    include: t("releaseFocus.urgentInclude", { title: focusShort(focus) }),
    destination:
      focus.release_id === undefined ? { kind: "next" } : { kind: "release", id: focus.release_id },
    numbers: issues.map((i) => i.number),
    shown: issues
      .slice(0, HELD_ROOTS)
      .map((i) => ({ number: i.number, title: i.title, url: i.html_url })),
    more: rest > 0 ? tp("releaseFocus.rootMore", rest) : null,
  };
}

/** The queue's card for a repository whose focus holds ([`focusHeld`]). */
export interface FocusHeldView {
  readonly key: string;
  /** The repository, when several are in view; else `null`. */
  readonly repo: string | null;
  /** "v1.0: nothing can start". */
  readonly title: string;
  /** What the autopilot does now: it stops, or it takes the issues in no release. */
  readonly sentence: string;
  /** The autopilot takes the issues in no release meanwhile (the person allowed it). */
  readonly overflow: boolean;
  /** Urgent issues without a release to decide about; `null` when none waits. */
  readonly urgent: HeldUrgentView | null;
  /** The first [`HELD_ROOTS`] root blockers. */
  readonly roots: readonly HeldRootView[];
  /** "+2 more" for the roots not listed; `null` when every one is. */
  readonly more: string | null;
}

/** What root `root` of `repo` waits for itself, in plain words. */
function rootState(repo: RepoModel, root: HeldRoot): string | null {
  const list = (numbers: readonly number[]) => numbers.map((n) => `#${String(n)}`).join(", ");
  if (root.cycle.length > 0) return t("releaseFocus.rootCycle", { list: list(root.cycle) });
  if (root.outside.length > 0) return t("releaseFocus.rootOutside", { list: list(root.outside) });
  const readiness = repo.issues.find((i) => i.number === root.item.number)?.readiness;
  if (readiness !== undefined && readiness !== "ready") return t(READINESS_LABEL[readiness]);
  return root.item.state === "in-progress" ? t(READINESS_LABEL["in-progress"]) : null;
}

/**
 * The queue's cards for repositories in `repos` whose focus holds: nothing in it can start, and
 * nothing outside it starts either (the user's rule) unless the person allowed the issues in no
 * release; with the few issues that hold the release up (its root blockers, not every edge),
 * the repository named when several are in view.
 */
export function focusHeld(repos: readonly RepoModel[]): readonly FocusHeldView[] {
  return repos.flatMap((r) => {
    const focus = r.release?.focus;
    if (focus?.active !== true || focus.held !== true) return [];
    const overflow = focus.overflow === true;
    const roots = heldRoots(focusItems(r));
    const shown = roots.slice(0, HELD_ROOTS);
    const rest = roots.length - shown.length;
    return [
      {
        key: `${r.account_id}/${r.full_name}`,
        repo: repos.length > 1 ? r.full_name : null,
        title: t("releaseFocus.heldTitle", { title: focusShort(focus) }),
        sentence: overflow
          ? t("releaseFocus.heldOverflows")
          : focus.admitted_ready === true
            ? t("releaseFocus.heldAdmitted")
            : t("releaseFocus.heldStops"),
        overflow,
        urgent: heldUrgent(r, focus),
        roots: shown.map((root) => ({
          number: root.item.number,
          title: root.item.title,
          url: root.item.html_url,
          state: rootState(r, root),
          holds: root.holds === 0 ? null : tp("releaseFocus.rootHolds", root.holds),
        })),
        more: rest > 0 ? tp("releaseFocus.rootMore", rest) : null,
      },
    ];
  });
}

/** What the row of a repository's release knows for [`focusRowLine`]. */
export interface FocusRow {
  readonly focus: ReleaseFocus | undefined;
  /** Every member of the release the focus works on is done. */
  readonly done: boolean;
  /** The release after it, which the autopilot works on once it is closed; `null`: none. */
  readonly later: string | null;
  /** What its open issues wait for ([`blockedText`]); `null`: nothing. */
  readonly blocked: string | null;
}

/**
 * The line under a repository's release when its focus lets nothing start, so the person sees
 * why the autopilot stands still and how it goes on: a done release names the release after it
 * (or all issues), a held one what its open issues wait for. `null` while work can start.
 */
export function focusRowLine(row: FocusRow): string | null {
  const focus = row.focus;
  if (focus?.active !== true || focus.unknown === true) return null;
  const title = focusShort(focus);
  if (row.done) {
    return row.later === null
      ? t("releaseFocus.doneAll", { title })
      : t("releaseFocus.doneNext", { title, next: row.later });
  }
  if (focus.held !== true) return null;
  const held =
    focus.overflow === true
      ? t("releaseFocus.queueHeldOverflow", { title })
      : t("releaseFocus.queueHeld", { title });
  return row.blocked === null ? held : `${held} · ${row.blocked}`;
}

/** The tag of a worker, or of an issue being worked on, outside the release focus. */
export interface FocusTag {
  readonly label: string;
  /** Why it is outside and what follows, for the tooltip and the accessible name. */
  readonly hint: string;
}

/**
 * The tag for a worker on issue `number` of `repo` that the focus leaves out (it started before
 * the focus took effect, or a person started it): `null` without an active, readable focus and
 * for the issues in it, its dependencies in no release too.
 */
export function focusTag(repo: RepoModel | undefined, number: number): FocusTag | null {
  const focus = repo?.release?.focus;
  if (repo === undefined || focus?.active !== true || focus.unknown === true) return null;
  const issue = repo.issues.find((i) => i.number === number);
  if (issue?.outside_focus !== true) return null;
  return {
    label: t("releaseFocus.tagOutside"),
    hint: t("releaseFocus.tagOutsideHint", {
      number: `#${String(number)}`,
      title: focusShort(focus),
    }),
  };
}

/** The open members of the release `focus` works on, from the repository's release plan. */
function focusItems(repo: RepoModel): readonly ReleaseItem[] {
  const release = repo.release;
  const id = release?.focus?.release_id;
  if (release === undefined || id === undefined) return [];
  const planned = release.releases?.find((r) => r.id === id);
  if (planned !== undefined) return planned.items;
  return release.releases === undefined ||
    release.releases.some((r) => r.next === true && r.id === id)
    ? release.items
    : [];
}

/**
 * Why a focus with nothing to start has nothing to start: the few issues that hold it up
 * ([`blockedText`]), so a stuck release never looks stuck without a reason. `null` when no open
 * issue of the release waits on another.
 */
export function focusBlocked(repo: RepoModel): string | null {
  return blockedText(focusItems(repo));
}

/**
 * Why a release's open issues `items` cannot start, in a few words: the issues that hold it up
 * ([`heldRoots`]), at most [`HELD_ROOTS`] of them and the rest counted, not every edge of the
 * graph; `null` when none does.
 */
export function blockedText(items: readonly ReleaseItem[]): string | null {
  const roots = heldRoots(items);
  if (roots.length === 0) return null;
  const list = roots
    .slice(0, HELD_ROOTS)
    .map((root) => `#${String(root.item.number)}`)
    .join(", ");
  const rest = roots.length - HELD_ROOTS;
  return t("releaseFocus.blocked", {
    list: rest > 0 ? `${list} ${tp("releaseFocus.rootMore", rest)}` : list,
  });
}

/** The queue's line for [`focusWait`]. */
export function focusWaitText(wait: FocusWait): string {
  return wait.title === null
    ? tp("releaseFocus.queueRepos", wait.waiting, { repos: wait.repos })
    : tp("releaseFocus.queueOne", wait.waiting, { title: wait.title });
}
