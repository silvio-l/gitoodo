// The files of an answer (#2196) until it is sent. Kept in memory per issue, not in the stored
// draft: they can be large, and a sent answer that failed comes back with them while the app runs.
// The limits and kinds are those of a new task (`taskFiles.ts`, crates/core/src/task_files.rs).

import type { TaskFileInput } from "../../core/api";
import type { ItemRef } from "../../state/router";
import type { TaskFile } from "../overview/taskFiles";

const held = new Map<string, readonly TaskFile[]>();

function key(item: ItemRef): string {
  return `${item.account}/${item.repo}#${String(item.number)}`;
}

export function loadFiles(item: ItemRef): readonly TaskFile[] {
  return held.get(key(item)) ?? [];
}

export function saveFiles(item: ItemRef, files: readonly TaskFile[]): void {
  if (files.length === 0) held.delete(key(item));
  else held.set(key(item), files);
}

export function clearFiles(item: ItemRef): void {
  held.delete(key(item));
}

/** What the core takes of each file: the id, the name and the bytes in base64. */
export function fileArgs(files: readonly TaskFile[]): readonly TaskFileInput[] {
  return files.map(({ id, name, data }) => ({ id, name, data }));
}
