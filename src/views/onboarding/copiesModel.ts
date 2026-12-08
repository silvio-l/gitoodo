// The working-copies step (#755): which picked repos already have a checkout, which will be
// cloned, how much room the clones need, and the folder list the user builds. Pure, table-tested.

import type { CopyRepo, FoundCopy, HomeSuggest } from "../../core/api";

/** Default clone folder; on Windows `~` is the user profile folder (`%USERPROFILE%`). */
export const DEFAULT_CLONE_ROOT = "~/gitoodo/repos";

const key = (r: CopyRepo) => `${r.account}\n${r.repo}`;

/** The picked repos split into those with a checkout and those that will be cloned. */
export function plan(
  repos: readonly CopyRepo[],
  found: readonly FoundCopy[],
): { readonly found: readonly FoundCopy[]; readonly toClone: readonly CopyRepo[] } {
  const there = new Map(found.map((f) => [key(f), f]));
  const ordered = repos.flatMap((r) => {
    const f = there.get(key(r));
    return f === undefined ? [] : [f];
  });
  return { found: ordered, toClone: repos.filter((r) => !there.has(key(r))) };
}

/** Sizes in KiB per `account\nrepo`; `null` where the forge reports none. */
export type Sizes = ReadonlyMap<string, number | null>;

export function sizeKey(account: string, repo: string): string {
  return `${account}\n${repo}`;
}

/**
 * Room the clones need: the forge's repo size, which holds the whole history with every file
 * version, is the upper bound of a partial clone; repos without a size are counted apart.
 */
export function estimate(
  toClone: readonly CopyRepo[],
  sizes: Sizes,
): { readonly bytes: number; readonly unknown: number } {
  let bytes = 0;
  let unknown = 0;
  for (const r of toClone) {
    const kib = sizes.get(key(r));
    if (kib === undefined || kib === null) unknown += 1;
    else bytes += kib * 1024;
  }
  return { bytes, unknown };
}

/** The clones would leave less than a tenth of the free space, or need more than is free. */
export function tight(bytes: number, free: number | null): boolean {
  return free !== null && bytes > 0 && bytes > free * 0.9;
}

/** `folder` added to the list once; blank entries and repeats are dropped. */
export function addFolder(list: readonly string[], folder: string): string[] {
  const clean = folder.trim().replace(/[/\\]+$/, "");
  if (clean === "" || list.includes(clean)) return [...list];
  return [...list, clean];
}

/** The home scan as the step knows it: running, failed, or done (and maybe searching again). */
export type HomeScan =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | {
      readonly state: "ready";
      readonly result: HomeSuggest;
      /** The guarded folders are being searched on the user's request (#1114). */
      readonly searchingGuarded: readonly string[] | null;
    };

/**
 * What the step says about the home scan (#1114): a status line, the offer to search the folders
 * macOS guards (with why they were left out), and the folders macOS refused. The scan never ends
 * in silence: no suggestion says so, a failure says so.
 */
export function homeNotice(home: HomeScan): {
  readonly status: "searching" | "searchingGuarded" | "failed" | "none" | null;
  /** Folders the scan left out that the user may have searched (the button's subject). */
  readonly offer: readonly string[];
  readonly denied: readonly string[];
} {
  if (home.state === "loading") return { status: "searching", offer: [], denied: [] };
  if (home.state === "failed") return { status: "failed", offer: [], denied: [] };
  const { result, searchingGuarded } = home;
  if (searchingGuarded !== null) {
    return { status: "searchingGuarded", offer: [], denied: [] };
  }
  return {
    status: result.suggestions.length === 0 ? "none" : null,
    // A refused folder can be asked for again once the user allowed it in the system settings.
    offer: result.guarded.length > 0 ? result.guarded : result.denied,
    denied: result.denied,
  };
}
