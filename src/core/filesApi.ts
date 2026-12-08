// File browser of a repository's working copy (#2057): typed wrappers around the
// `repo_browse_*` commands (src-tauri/src/repo_browse.rs). A refused step is an answer
// (`failed` with its reason), not an error; only a broken call rejects.

import { invoke, type CommandArgs } from "../platform/platform";
import { reportInvokeError } from "./log";

/** `crates/core/src/repo_browse.rs` `EntryKind`. */
type EntryKind = "dir" | "file" | "link";

/** `LinkTo`: what a link leads to; `missing` when its target is gone or the links go in a circle. */
type LinkTo = "dir" | "file" | "missing";

export interface FileEntry {
  readonly name: string;
  readonly kind: EntryKind;
  /** Bytes, files and links to files only. */
  readonly size?: number;
  /** Links only: the absolute path the link leads to. */
  readonly target?: string;
  /** Links only: what lies at `target`. */
  readonly to?: LinkTo;
}

export interface FileListing {
  /** Folders first, then files and links, each by name. */
  readonly entries: readonly FileEntry[];
  /** Entries left out beyond the core's limit. */
  readonly more: number;
  /** Where the folder really lies when a link on its path leads there: then only for viewing. */
  readonly target?: string;
}

export interface TextFile {
  readonly content: string;
  /** What a save or delete checks against: the file as it was opened. */
  readonly revision: string;
  /** Where the file really lies when a link on its path leads there: then only for viewing. */
  readonly target?: string;
}

/** `BrowseError`: why the core refused a step. */
export type BrowseReason =
  "outside" | "link" | "missing" | "exists" | "too_large" | "binary" | "changed" | "io";

export type BrowseReply<T> =
  | { readonly kind: "ok"; readonly value: T }
  | { readonly kind: "failed"; readonly reason: BrowseReason }
  /** No working copy of the repository on this computer. */
  | { readonly kind: "no_copy" };

/** Which repository's working copy. */
export interface CopyRef {
  readonly account: string;
  readonly repo: string;
}

async function call<T>(command: string, args: CommandArgs): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/** Folder of the working copy; `""` without one. */
export function browseRoot(copy: CopyRef): Promise<string> {
  return call("repo_browse_root", { ...copy });
}

/** Entries of the folder `path` (`""` for the top of the working copy). */
export function browseList(copy: CopyRef, path: string): Promise<BrowseReply<FileListing>> {
  return call("repo_browse_list", { ...copy, path });
}

export function browseRead(copy: CopyRef, path: string): Promise<BrowseReply<TextFile>> {
  return call("repo_browse_read", { ...copy, path });
}

/** Saves `content` when the file is still at `revision`; answers the new revision. */
export function browseSave(
  copy: CopyRef,
  path: string,
  content: string,
  revision: string,
): Promise<BrowseReply<string>> {
  return call("repo_browse_save", { ...copy, path, content, revision });
}

/** Creates the empty file `path`; answers its revision. */
export function browseCreate(copy: CopyRef, path: string): Promise<BrowseReply<string>> {
  return call("repo_browse_create", { ...copy, path });
}

/** Deletes the file `path` when it is still at `revision`. */
export function browseDelete(
  copy: CopyRef,
  path: string,
  revision: string,
): Promise<BrowseReply<null>> {
  return call("repo_browse_delete", { ...copy, path, revision });
}
