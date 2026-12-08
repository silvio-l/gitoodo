// "Open the release" from an issue's release chip (#1530): the release page shows the repo's
// release opened and scrolled into view. The chip stores what to open before it switches pages;
// the tree reads it when it mounts.

import type { PlannedRelease } from "../../core/types";
import {
  parseReleaseOpen,
  RELEASE_OPEN_KEY,
  releaseBranchNode,
  releaseRepoNode,
  setReleaseOpen,
  type ReleaseOpenState,
} from "./releaseTree";

const REVEAL_KEY = "gitoodo.release.reveal";
/** A reveal older than this is stale: the person went elsewhere first. */
const REVEAL_MS = 10_000;

/**
 * The open state that shows `release` of the repo `key`: the repo and the release open, the next
 * one as any other. Returns the node to bring into view: the release.
 */
export function revealState(
  state: ReleaseOpenState,
  key: string,
  release: Pick<PlannedRelease, "id">,
): { readonly state: ReleaseOpenState; readonly node: string } {
  const node = releaseBranchNode(key, release.id);
  const open = setReleaseOpen(setReleaseOpen(state, releaseRepoNode(key), true), node, true);
  return { state: open, node };
}

/** The node a fresh reveal asks for, read without taking it (`raw` from storage). */
export function revealTarget(raw: string | null, now: number): string | null {
  if (raw === null) return null;
  try {
    const value: unknown = JSON.parse(raw);
    if (typeof value !== "object" || value === null) return null;
    const { node, at } = value as { node?: unknown; at?: unknown };
    if (typeof node !== "string" || typeof at !== "number") return null;
    return now - at <= REVEAL_MS ? node : null;
  } catch {
    return null;
  }
}

/** Stores the reveal of `release` of the repo `key` for the release page. */
export function storeReveal(key: string, release: Pick<PlannedRelease, "id">, now: number): void {
  try {
    const current = parseReleaseOpen(localStorage.getItem(RELEASE_OPEN_KEY));
    const { state, node } = revealState(current, key, release);
    localStorage.setItem(RELEASE_OPEN_KEY, JSON.stringify(state));
    sessionStorage.setItem(REVEAL_KEY, JSON.stringify({ node, at: now }));
  } catch {
    // Private mode or full storage: the page opens all the same, only not at the release.
  }
}

/** The node to bring into view on the release page now, if a chip asked for one. */
export function readReveal(now: number): string | null {
  try {
    return revealTarget(sessionStorage.getItem(REVEAL_KEY), now);
  } catch {
    return null;
  }
}
