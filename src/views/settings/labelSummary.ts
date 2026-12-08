// Label preview before a setup writes to a forge (#591): per repo, which existing labels are used
// as they are, which legacy names are renamed (#567) and which catalog labels are created. Pure
// logic; the preview itself is read by the core (`activation_preview`), nothing here writes.

import type { ActivationPreview } from "../../core/api";

/** Rename outcome of a legacy name whose catalog name already exists (core `EXISTS`). */
export const LABEL_EXISTS = "exists";

/** What a setup does to the labels of one repo. */
export interface LabelSummary {
  /** Catalog labels the repo already has under their own name: used as they are. */
  readonly keep: readonly string[];
  /** Legacy names renamed to their catalog name; issues and pull requests keep them. */
  readonly rename: readonly { readonly existing: string; readonly catalog: string }[];
  /**
   * Legacy names whose catalog name exists as well, or is taken by an earlier legacy name of the
   * same catalog label: nothing is renamed or merged, both stay.
   * Named so the user sees the pair instead of finding it later.
   */
  readonly both: readonly { readonly existing: string; readonly catalog: string }[];
  /** Catalog labels the repo does not have yet: created. */
  readonly create: readonly string[];
}

export function summarize(preview: Pick<ActivationPreview, "mapped" | "to_create">): LabelSummary {
  // A catalog name is taken by a label of that name or by the first legacy name renamed to it;
  // a later legacy name of the same catalog label stays beside it (core `migrate_labels`).
  const taken = new Set(preview.mapped.filter((m) => !m.rename).map((m) => m.catalog));
  const rename: { existing: string; catalog: string }[] = [];
  const both: { existing: string; catalog: string }[] = [];
  for (const { existing, catalog, rename: renamed } of preview.mapped) {
    if (!renamed) continue;
    (taken.has(catalog) ? both : rename).push({ existing, catalog });
    taken.add(catalog);
  }
  return {
    keep: preview.mapped.filter((m) => !m.rename).map((m) => m.existing),
    rename,
    both,
    create: [...preview.to_create],
  };
}

/** Whether the setup changes nothing in the repo's labels. */
export function unchanged(summary: LabelSummary): boolean {
  return summary.rename.length === 0 && summary.create.length === 0;
}

/** Counts over several repos, for the one-line overview above the per-repo details. */
export function totals(summaries: readonly LabelSummary[]): {
  readonly keep: number;
  readonly rename: number;
  readonly both: number;
  readonly create: number;
} {
  let keep = 0;
  let rename = 0;
  let both = 0;
  let create = 0;
  for (const s of summaries) {
    keep += s.keep.length;
    rename += s.rename.length;
    both += s.both.length;
    create += s.create.length;
  }
  return { keep, rename, both, create };
}

/** A preview per repo key: read, failed, or still missing (`undefined`). */
export type PreviewCache = Readonly<Record<string, LabelSummary | "failed">>;

/** Keys still to read: neither in the cache nor already being read. */
export function toRead(
  keys: readonly string[],
  cache: PreviewCache,
  reading: ReadonlySet<string>,
): string[] {
  return [...new Set(keys)].filter((k) => cache[k] === undefined && !reading.has(k));
}

/** The cache without the failed entries, so a retry reads them again. */
export function dropFailed(cache: PreviewCache): PreviewCache {
  return Object.fromEntries(Object.entries(cache).filter(([, v]) => v !== "failed"));
}

/**
 * Runs `task` for every item with at most `limit` at once, so a long repo list neither waits for
 * each preview in turn nor sends dozens of requests at the same moment.
 */
export async function eachLimited<T>(
  items: readonly T[],
  limit: number,
  task: (item: T) => Promise<void>,
): Promise<void> {
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const item = items[next++] as T;
      await task(item);
    }
  };
  await Promise.all(Array.from({ length: Math.max(1, Math.min(limit, items.length)) }, worker));
}
