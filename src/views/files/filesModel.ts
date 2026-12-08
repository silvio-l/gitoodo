// File browser of a repository's working copy (#2057): paths, the trail above the shown folder,
// the checks of a new file's name and the words for a refused step. Pure model: no markup.
// Paths are relative to the working copy, with `/` between parts and `""` for its top.

import type { BrowseReason, FileEntry } from "../../core/filesApi";
import type { MessageKey } from "../../i18n";

/** `name` inside the folder `dir`. */
export function childPath(dir: string, name: string): string {
  return dir === "" ? name : `${dir}/${name}`;
}

/** The folder that holds `path`; `""` at the top. */
export function parentOf(path: string): string {
  const cut = path.lastIndexOf("/");
  return cut < 0 ? "" : path.slice(0, cut);
}

/** The last part of `path`. */
export function nameOf(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

/** The folders from the top down to `dir`, each with its path; the top itself is not listed. */
export function crumbs(dir: string): readonly { readonly name: string; readonly path: string }[] {
  if (dir === "") return [];
  const parts = dir.split("/");
  return parts.map((name, index) => ({ name, path: parts.slice(0, index + 1).join("/") }));
}

export type NameProblem = "empty" | "slash" | "reserved" | "taken";

/** What keeps `name` from being a new file in a folder holding `entries`; `null` when none. */
export function nameProblem(name: string, entries: readonly FileEntry[]): NameProblem | null {
  const clean = name.trim();
  if (clean === "") return "empty";
  if (clean.includes("/") || clean.includes("\\")) return "slash";
  if (clean === "." || clean === ".." || clean.toLowerCase() === ".git") return "reserved";
  if (entries.some((entry) => entry.name === clean)) return "taken";
  return null;
}

export const NAME_PROBLEM_TEXT: Readonly<Record<NameProblem, MessageKey>> = {
  empty: "files.nameEmpty",
  slash: "files.nameSlash",
  reserved: "files.nameReserved",
  taken: "files.nameTaken",
};

export const REASON_TEXT: Readonly<Record<BrowseReason, MessageKey>> = {
  outside: "files.reasonOutside",
  link: "files.reasonLink",
  missing: "files.reasonMissing",
  exists: "files.reasonExists",
  too_large: "files.reasonTooLarge",
  binary: "files.reasonBinary",
  changed: "files.reasonChanged",
  io: "files.reasonIo",
};

/** What choosing a listed entry does: open a folder, open a file, or nothing (a broken link). */
export type EntryOpen = "dir" | "file" | null;

/** How the entry opens; a link opens like what it leads to. */
export function entryOpens(entry: FileEntry): EntryOpen {
  if (entry.kind !== "link") return entry.kind;
  return entry.to === "dir" || entry.to === "file" ? entry.to : null;
}

/** An opened text file: what the disk has (`saved`) and what the editor holds (`draft`). */
export interface OpenFile {
  readonly path: string;
  readonly saved: string;
  readonly draft: string;
  readonly revision: string;
  /** Where the file really lies when a link led there; it is then only for viewing. */
  readonly target?: string;
}

/** Whether the editor holds changes the disk does not have. */
export function isDirty(file: OpenFile | null): boolean {
  return file !== null && file.draft !== file.saved;
}

/** The file after a save of `content` that the core answered with `revision`. */
export function afterSave(file: OpenFile, content: string, revision: string): OpenFile {
  return { ...file, saved: content, revision };
}

/** Lines of `text`, for the editor's status line. */
export function lineCount(text: string): number {
  if (text === "") return 1;
  let lines = 1;
  for (const char of text) if (char === "\n") lines += 1;
  return lines;
}
