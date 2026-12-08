// Ticking entries (#2236): the memory page and the "Remember?" cards act on the ticked entries at
// once with Remember, Remove or Change scope; the archive view deletes them for good instead of
// removing them. Kept apart from the components so the rules are tested without rendering.

import type { MemoryEntry, MemoryStatus } from "../../core/memoryApi";

export type Selection = ReadonlySet<number>;

export const NONE: Selection = new Set();

/** `id` ticked or unticked. */
export function toggle(selection: Selection, id: number): Selection {
  const next = new Set(selection);
  if (!next.delete(id)) next.add(id);
  return next;
}

/** What "Select all" shows for the entries in view: none, some or all of them ticked. */
export function allState(selection: Selection, shown: readonly number[]): "none" | "some" | "all" {
  const ticked = shown.filter((id) => selection.has(id)).length;
  if (ticked === 0) return "none";
  return ticked === shown.length ? "all" : "some";
}

/** "Select all" clicked: every entry in view ticked, or, when all were, none. */
export function toggleAll(selection: Selection, shown: readonly number[]): Selection {
  return allState(selection, shown) === "all" ? NONE : new Set(shown);
}

/** Only what is still in view stays ticked (a filter changed, an entry went). */
export function prune(selection: Selection, shown: readonly number[]): Selection {
  const kept = shown.filter((id) => selection.has(id));
  return kept.length === selection.size ? selection : new Set(kept);
}

/** The ticked ids in the order the entries are shown. */
export function ticked(selection: Selection, shown: readonly number[]): number[] {
  return shown.filter((id) => selection.has(id));
}

export type BatchAction = "remember" | "remove" | "scope" | "delete";

/**
 * The selection's actions: Remember, Remove and Change scope; in the archive view Remove gives way
 * to Delete for good, which exists nowhere else.
 */
export function batchActions(archiveView: boolean): readonly BatchAction[] {
  return archiveView ? ["remember", "scope", "delete"] : ["remember", "remove", "scope"];
}

/**
 * What Undo after Remove brings back: the entries Remove archived now. One that was archived
 * already stays archived.
 */
export function removedNow(entries: readonly MemoryEntry[], ids: readonly number[]): number[] {
  const status = new Map<number, MemoryStatus>(entries.map((e) => [e.id, e.status]));
  return ids.filter((id) => status.has(id) && status.get(id) !== "archived");
}
