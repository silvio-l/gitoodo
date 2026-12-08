// The field "Files for every worker" (#1583): what the typed text means and what is wrong with it,
// checked before it is sent, by the core's rules (`normalize_repo_files` in
// crates/core/src/inputs/named.rs). The field names the first wrong entry and why, so a refusal
// never ends in a bare "Saving failed" with a retry that cannot help.

/** Most entries the list holds (`MAX_REPO_FILES`). */
export const MAX_WORKTREE_FILES = 32;
/** Longest path the core takes, in bytes (`MAX_PATH`). */
export const MAX_WORKTREE_PATH = 300;

/** Characters the core never takes in a path: patterns, quotes, separators of other systems. */
const FORBIDDEN = /[*?[\]{}<>|"':\\#]/;

/** Why the typed list cannot be stored; `path` is the first entry that is wrong. */
export type WorktreeFilesProblem =
  | { readonly kind: "space"; readonly path: string }
  | { readonly kind: "outside"; readonly path: string }
  | { readonly kind: "git"; readonly path: string }
  | { readonly kind: "char"; readonly path: string; readonly char: string }
  | { readonly kind: "long"; readonly path: string }
  | { readonly kind: "many"; readonly count: number };

/**
 * The entries of the typed text: one per line (commas separate too), trimmed, empty ones dropped.
 * A blank inside an entry stays, so "test data" is one (refused) path, never two wrong ones.
 */
export function worktreeFileEntries(text: string): string[] {
  return text
    .split(/[,\n\r]+/)
    .map((entry) => entry.trim())
    .filter((entry) => entry !== "");
}

/** An entry as the core stores it: without `./` and a trailing `/`. */
function stored(entry: string): string {
  return (entry.startsWith("./") ? entry.slice(2) : entry).replace(/\/+$/, "");
}

/** What is wrong with one entry, or `null`. */
function entryProblem(path: string): WorktreeFilesProblem | null {
  if (new TextEncoder().encode(path).length > MAX_WORKTREE_PATH) return { kind: "long", path };
  if (/\s/.test(path)) return { kind: "space", path };
  if (/^[/~$\\]/.test(path) || path.includes("://") || /^[A-Za-z]:/.test(path)) {
    return { kind: "outside", path };
  }
  const char = FORBIDDEN.exec(path)?.[0];
  if (char !== undefined) return { kind: "char", path, char };
  if (path.startsWith("-")) return { kind: "char", path, char: "-" };
  const parts = stored(path).split("/");
  if (parts.some((part) => part.toLowerCase() === ".git")) return { kind: "git", path };
  if (parts.some((part) => part === "" || part === "." || part === "..")) {
    return { kind: "outside", path };
  }
  return null;
}

/**
 * The list to store from the typed text (cleaned like the core, each once), or the first problem.
 */
export function checkWorktreeFiles(
  text: string,
): { readonly paths: string[] } | { readonly problem: WorktreeFilesProblem } {
  const paths: string[] = [];
  for (const entry of worktreeFileEntries(text)) {
    const problem = entryProblem(entry);
    if (problem !== null) return { problem };
    const path = stored(entry);
    if (!paths.includes(path)) paths.push(path);
  }
  if (paths.length > MAX_WORKTREE_FILES) {
    return { problem: { kind: "many", count: paths.length } };
  }
  return { paths };
}

/** A long path shortened for a message: its start and its end, so the reader recognises it. */
export function shortPath(path: string, max = 60): string {
  if (path.length <= max) return path;
  const half = Math.floor((max - 1) / 2);
  return `${path.slice(0, half)}…${path.slice(path.length - half)}`;
}
