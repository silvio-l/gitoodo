// Checkout files of a repository: git-ignored files (`.env`, keystores) every worktree gets as a
// private copy. A source on this computer and a target in the repository; the settings only ever
// show the paths. What the working copy suggests is only taken once the user adds it.

import type { CheckoutFile, CheckoutFileProposal } from "../../core/api";

/** Most entries the core keeps. */
export const MAX_CHECKOUT_FILES = 32;

/** Why a typed entry cannot be added; `path` is the part that is wrong. */
export type CheckoutFileProblem =
  | { readonly kind: "source"; readonly path: string }
  | { readonly kind: "parent"; readonly path: string }
  | { readonly kind: "target"; readonly path: string }
  | { readonly kind: "twice"; readonly path: string }
  | { readonly kind: "many" };

/** An absolute path on this computer, or one in the home folder (`~/…`). */
function absolute(path: string): boolean {
  return (
    path.startsWith("/") ||
    path.startsWith("~/") ||
    /^[A-Za-z]:[\\/]/.test(path) ||
    path.startsWith("\\\\")
  );
}

/** Whether a path climbs out with `..`. */
function climbs(path: string): boolean {
  return path.split(/[\\/]/).some((part) => part === "..");
}

/** A target as the core keeps it: without `./` and trailing `/`; empty is the repository root. */
export function normalTarget(target: string): string {
  let path = target.trim();
  while (path.startsWith("./")) path = path.slice(2);
  path = path.replace(/\/+$/, "");
  return path === "." ? "" : path;
}

/** A source without blanks around it and without a trailing `/` (the root itself stays). */
function normalSource(source: string): string {
  const path = source.trim();
  return path.length > 1 ? path.replace(/\/+$/, "") : path;
}

/** The same entry: the same source to the same target. */
function same(a: CheckoutFile, b: CheckoutFile): boolean {
  return a.source === b.source && normalTarget(a.target) === normalTarget(b.target);
}

/**
 * The typed entry as the list to store with it, or the first problem: the source absolute or in
 * the home folder, nothing climbing out with `..`, the target inside the repository.
 */
export function addTyped(
  files: readonly CheckoutFile[],
  source: string,
  target: string,
): { readonly files: CheckoutFile[] } | { readonly problem: CheckoutFileProblem } {
  const entry = { source: normalSource(source), target: normalTarget(target) };
  if (!absolute(entry.source)) return { problem: { kind: "source", path: entry.source } };
  if (climbs(entry.source)) return { problem: { kind: "parent", path: entry.source } };
  if (climbs(entry.target)) return { problem: { kind: "parent", path: entry.target } };
  if (absolute(entry.target) || /^[~$\\]/.test(entry.target) || /^[A-Za-z]:/.test(entry.target)) {
    return { problem: { kind: "target", path: entry.target } };
  }
  if (files.some((file) => same(file, entry))) {
    return { problem: { kind: "twice", path: entry.source } };
  }
  if (files.length >= MAX_CHECKOUT_FILES) return { problem: { kind: "many" } };
  return { files: [...files, entry] };
}

/** The proposals not set up yet: no configured entry has their target or their source. */
export function openProposals(
  files: readonly CheckoutFile[],
  proposals: readonly CheckoutFileProposal[],
): CheckoutFileProposal[] {
  const targets = new Set(files.map((file) => normalTarget(file.target)));
  const sources = new Set(files.map((file) => file.source));
  return proposals.filter(
    (proposal) => !targets.has(normalTarget(proposal.target)) && !sources.has(proposal.source),
  );
}

/**
 * The list with the confirmed proposals added after the configured ones, each once, at most
 * `MAX_CHECKOUT_FILES`; the proposal's `link` is not stored.
 */
export function addProposals(
  files: readonly CheckoutFile[],
  proposals: readonly CheckoutFileProposal[],
): CheckoutFile[] {
  const next: CheckoutFile[] = [...files];
  for (const proposal of openProposals(files, proposals)) {
    if (next.length >= MAX_CHECKOUT_FILES) break;
    const entry = { source: proposal.source, target: normalTarget(proposal.target) };
    if (!next.some((file) => same(file, entry) || file.target === entry.target)) next.push(entry);
  }
  return next;
}

/** The list without the entry at `index`. */
export function removeAt(files: readonly CheckoutFile[], index: number): CheckoutFile[] {
  return files.filter((_, at) => at !== index);
}

/** Whether a configured source is among the ones missing on this computer. */
export function isMissing(file: CheckoutFile, missing: readonly string[]): boolean {
  return missing.includes(file.source) || missing.includes(normalSource(file.source));
}

/** The target as shown: its path, or `root` (the translated "repository root") when empty. */
export function targetLabel(target: string, root: string): string {
  const path = normalTarget(target);
  return path === "" ? root : path;
}

/**
 * Words in a command name that says it only fetches local files (`checkout-secrets`): the same
 * list as `FETCH_WORDS` in `crates/core/src/checkout_files.rs`, which a test keeps equal.
 */
export const FETCH_WORDS: readonly string[] = [
  "secret",
  "checkout",
  "dotenv",
  "credential",
  "env-file",
  "envfile",
];

/**
 * Whether the command `tool` only fetches files the repository's checkout files provide, so a
 * `tool:` label for it waits for those files, not for an install (`fetch_only` in the core).
 */
export function fetchOnly(tool: string): boolean {
  const name = tool.toLowerCase();
  return FETCH_WORDS.some((word) => name.includes(word));
}
