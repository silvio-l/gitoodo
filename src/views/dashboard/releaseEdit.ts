// Planning the next release from the app (spec 10): what may be added, how the bar splits, when a
// release can be closed, the name the next one gets, and the changes the classifier has not
// polled yet. Pure, so every rule is tested without the UI.

import type { ReleaseDestination } from "../../core/api";
import type { IssueModel, PlannedRelease, ReleaseReason, RepoModel } from "../../core/types";
import type { ReleaseProgress, ReleaseRepoView } from "./release";
import { openPulled } from "./releaseMembers";
import { NO_FILTER, pickFacts, pickList } from "./releasePick";

/** How many candidates the add dialog lists at once; the search and filters narrow the rest. */
export const CANDIDATE_LIMIT = 50;

/** Widths of the bar in whole percent: finished, in progress, open; they add up to 100. */
export interface ProgressSegments {
  readonly done: number;
  readonly inProgress: number;
  readonly open: number;
}

export function progressSegments(progress: ReleaseProgress): ProgressSegments {
  const { total, done, counts } = progress;
  if (total === 0) return { done: 0, inProgress: 0, open: 0 };
  const donePct = Math.round((done / total) * 100);
  const inProgress = Math.min(100 - donePct, Math.round((counts["in-progress"] / total) * 100));
  return { done: donePct, inProgress, open: 100 - donePct - inProgress };
}

/** A release can be closed once it has items and every one of them is finished. */
export function canCut(repo: ReleaseRepoView): boolean {
  // An open pulled-in issue holds the close too (core's `plan_cut`), though it does not count.
  return (
    repo.progress.total > 0 &&
    repo.progress.done === repo.progress.total &&
    openPulled(repo.items) === 0
  );
}

/**
 * Whether an issue's release cannot be changed by hand: p0 stays in the next release by rule.
 * Everything else, a dependency too, opens the release choice.
 */
export function fixedReason(reason: ReleaseReason | undefined): boolean {
  return reason === "priority";
}

/** Words a version may start with (`Version 2`, `release-1.4`), like `forge::release`. */
const VERSION_WORDS = ["version", "release", "build", "ver"];

/**
 * Whether `title` is a version and so may name a release (`forge::release::release_version`):
 * `v1.4.0`, `1.4`, `2026.11`, `Version 2`, `v2.0.0-rc.1`; never `Sprint 5` or `next`.
 */
export function isVersionTitle(title: string): boolean {
  let rest = title.trim();
  let prefixed = false;
  const lower = rest.toLowerCase();
  const word = VERSION_WORDS.find(
    (w) => lower.startsWith(w) && [" ", "-", "_"].includes(rest.charAt(w.length)),
  );
  if (word !== undefined) {
    rest = rest.slice(word.length + 1).trimStart();
    prefixed = true;
  } else if (/^[vV]\d/.test(rest)) {
    rest = rest.slice(1);
    prefixed = true;
  }
  const match = /^[\d.]*/.exec(rest);
  const core = match?.[0] ?? "";
  const suffix = rest.slice(core.length);
  const parts = core.split(".");
  if (parts.length > 4 || parts.some((part) => part === "" || part.length > 9)) return false;
  if (suffix === "") return true;
  const tail = suffix.startsWith("-") || suffix.startsWith("+") ? suffix.slice(1) : null;
  if (tail === null || tail === "") return false;
  const valid = tail.split(/[.+-]/).every((id) => /^[A-Za-z0-9]+$/.test(id));
  return valid && (parts.length >= 2 || prefixed);
}

/** Where an issue can go in the release choice (rule 6); `ReleaseDestination` as a key. */
export type ReleaseChoiceKey = "next" | "none" | `release:${string}`;

export interface ReleaseChoiceOption {
  readonly key: ReleaseChoiceKey;
  readonly destination: ReleaseDestination;
  /** The version, or `null` for "next release without a version" and "no release". */
  readonly title: string | null;
  /** The next release. */
  readonly next: boolean;
}

/**
 * The options of the release choice: every open release (the next one first), "next release"
 * while it has no version yet, and "no release".
 */
export function releaseChoices(releases: readonly PlannedRelease[]): ReleaseChoiceOption[] {
  const out: ReleaseChoiceOption[] = releases.map((r) => ({
    key: `release:${String(r.id)}`,
    destination: { kind: "release", id: r.id },
    title: r.title,
    next: r.next === true,
  }));
  if (!releases.some((r) => r.next === true)) {
    out.unshift({ key: "next", destination: { kind: "next" }, title: null, next: true });
  }
  out.push({ key: "none", destination: { kind: "none" }, title: null, next: false });
  return out;
}

/**
 * The place of an option in the repo's release order (#2046): 0 for the next release, then the
 * later ones as `releases` lists them; `null` for "no release" and a release that is not open.
 */
export function choiceRank(
  releases: readonly PlannedRelease[],
  option: ReleaseChoiceOption,
): number | null {
  const { destination } = option;
  if (destination.kind === "none") return null;
  if (destination.kind === "next") return 0;
  const release = releases.find((r) => r.id === destination.id);
  if (release === undefined) return null;
  if (release.next === true) return 0;
  return releases.filter((r) => r.next !== true).indexOf(release) + 1;
}

/**
 * The releases "Issues hinzufügen" adds to (#1683): every open release, the next one first, and
 * the next release without a version while none is the next. Never "no release": the dialog
 * lists issues outside every release already.
 */
export function addChoices(releases: readonly PlannedRelease[]): ReleaseChoiceOption[] {
  return releaseChoices(releases).filter((o) => o.key !== "none");
}

/** The option the add dialog starts at: the release asked for while it is open, else the next. */
export function addChoice(
  options: readonly ReleaseChoiceOption[],
  release: number | null,
): ReleaseChoiceKey {
  const asked =
    release === null ? undefined : options.find((o) => o.key === `release:${String(release)}`);
  return asked?.key ?? options.find((o) => o.next)?.key ?? options[0]?.key ?? "next";
}

/**
 * The option a new task's release field shows for the draft's `key` (#1825): the key while it is
 * offered, else the next release. `next` (the default of a new draft) stands for the next release
 * whatever it is called, so a task goes into it unless a person picks another one or none.
 */
export function taskChoice(options: readonly ReleaseChoiceOption[], key: string): ReleaseChoiceKey {
  const own = key === "next" ? undefined : options.find((o) => o.key === key);
  return own?.key ?? options.find((o) => o.next)?.key ?? "none";
}

/**
 * The option an issue is at now: its release by title, else the next release when it is in its
 * scope, else none.
 */
export function currentChoice(
  releases: readonly PlannedRelease[],
  title: string | undefined,
  inNext: boolean,
): ReleaseChoiceKey {
  const own = title === undefined ? undefined : releases.find((r) => r.title === title);
  if (own !== undefined) return `release:${String(own.id)}`;
  if (!inNext) return "none";
  const next = releases.find((r) => r.next === true);
  return next === undefined ? "next" : `release:${String(next.id)}`;
}

export interface Candidates {
  readonly shown: readonly IssueModel[];
  /** Matching issues beyond the limit. */
  readonly more: number;
}

/**
 * Open issues of a repo that are not in a release yet and match `query` (words of the title, or
 * the number with or without `#`), most important first (the board's score). The add dialog uses
 * `pickList` with its filters and sorting.
 */
export function releaseCandidates(
  issues: readonly IssueModel[],
  members: ReadonlySet<number>,
  query: string,
  limit = CANDIDATE_LIMIT,
): Candidates {
  const list = pickList(pickFacts(issues, ""), members, { ...NO_FILTER, query }, "score", limit);
  return { shown: list.shown.map((f) => f.issue), more: list.more };
}

/** How long a change waits for the classifier's poll before the report alone counts. */
export const PENDING_MS = 3 * 60_000;

/**
 * The open releases a new task of `repo` can go into (#1461), next first; `null` while the repo
 * plans no releases, so the dialog offers no choice.
 */
export function plannedReleases(
  models: readonly RepoModel[],
  account: string,
  repo: string,
): readonly PlannedRelease[] | null {
  const release = models.find((m) => m.account_id === account && m.full_name === repo)?.release;
  if (release?.enabled !== true) return null;
  return release.releases ?? [];
}
