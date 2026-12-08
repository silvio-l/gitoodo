// A release the person removes, closes or reopens (#1512): the row says at once that it runs,
// after a moment how far it is, and the release goes from the view when the forge confirmed it,
// without waiting for the classifier's next poll. A failure brings the row back as it was and
// says what happened. Pure, so every rule is tested without the UI.

import type {
  ReleaseDestination,
  ReleaseRemoval,
  ReleaseRemoveProgress,
  ReleaseRemoveRequest,
} from "../../core/api";
import type { PlannedRelease } from "../../core/types";
import { t, tp } from "../../i18n";
import type { ReleaseOverlay } from "./releaseChip";

/** What runs on a release row. */
export interface RowWork {
  readonly kind: "remove" | "close" | "reopen";
  /** When it started (ms). */
  readonly started: number;
  /** The last step the core reported; `null` before the first. */
  readonly progress: ReleaseRemoveProgress | null;
}

/** `all` with `key` starting `kind` at `now`. */
export function startWork(
  all: ReadonlyMap<string, RowWork>,
  key: string,
  kind: RowWork["kind"],
  now: number,
): ReadonlyMap<string, RowWork> {
  return new Map(all).set(key, { kind, started: now, progress: null });
}

/** `all` with the step the core reported for `key`. */
export function stepWork(
  all: ReadonlyMap<string, RowWork>,
  key: string,
  progress: ReleaseRemoveProgress,
): ReadonlyMap<string, RowWork> {
  const work = all.get(key);
  return work === undefined ? all : new Map(all).set(key, { ...work, progress });
}

/** `all` without `key`: done, refused or failed, the row is as the report and overlays say. */
export function endWork(
  all: ReadonlyMap<string, RowWork>,
  key: string,
): ReadonlyMap<string, RowWork> {
  if (!all.has(key)) return all;
  const rest = new Map(all);
  rest.delete(key);
  return rest;
}

/** A short wait says only that it runs; a longer one names the steps. */
export const STEPS_AFTER_MS = 2_500;

/** What the row says while `work` runs: "Wird entfernt …", later "Issues verschieben 3 von 4 · Release löschen". */
export function workText(work: RowWork, now: number): string {
  const head = t(
    work.kind === "remove"
      ? "releaseRemove.busy"
      : work.kind === "close"
        ? "releaseRemove.closing"
        : "releaseRemove.reopening",
  );
  const { progress } = work;
  if (progress === null || now - work.started < STEPS_AFTER_MS) return head;
  const last = t(work.kind === "close" ? "releaseRemove.stepClose" : "releaseRemove.stepDelete");
  switch (progress.step) {
    case "move":
      return `${t("releaseRemove.stepMove", { done: progress.done, total: progress.total })} · ${last}`;
    case "unlink":
      return `${t("releaseRemove.stepUnlink", { done: progress.done, total: progress.total })} · ${last}`;
    case "milestone":
      return `${last} …`;
    case "tag":
      return `${t("releaseRemove.stepTag")} …`;
  }
}

/** Where the open issues of a removal go, as an overlay keeps it. */
function placeOf(to: ReleaseDestination): number | "next" | "none" {
  if (to.kind === "release") return to.id;
  return to.kind;
}

/** The view's overlay once the forge confirmed a removal: gone, its open issues where they went. */
export function removedOverlay(
  removal: Extract<ReleaseRemoval, { outcome: "done" }>,
  request: ReleaseRemoveRequest,
  now: number,
): ReleaseOverlay {
  return {
    closed: true,
    moved: { numbers: removal.moved, to: placeOf(request.open_to) },
    saved: now,
  };
}

/** The view's overlay once a closed release was reopened: back, without the issues that left it. */
export function reopenedOverlay(
  release: PlannedRelease,
  moved: readonly number[],
  now: number,
): ReleaseOverlay {
  const gone = new Set(moved);
  return {
    restore: { ...release, next: false, items: release.items.filter((i) => !gone.has(i.number)) },
    saved: now,
  };
}

/** What a failed removal says: what failed and, honestly, what was done already. */
export function removalFailedText(
  title: string,
  mode: "delete" | "close",
  progress: ReleaseRemoveProgress | null,
): string {
  const head = t(mode === "close" ? "releaseRemove.failedClose" : "releaseRemove.failedRemove", {
    title,
  });
  // Moves go first; once the milestone step began, every issue had moved.
  const moved =
    progress === null
      ? 0
      : progress.step === "move"
        ? progress.done
        : progress.step === "unlink"
          ? 0
          : null;
  if (moved === 0) return head;
  return moved === null ? head : `${head} ${tp("releaseRemove.failedMoved", moved)}`;
}
