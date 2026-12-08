// Figures of the fairly static pages (#1659): what the start page's statistics showed last, kept
// per page and per scope (the repos shown, the days counted) so that coming back to the page shows
// them at once while a fresh read runs in the background and replaces them. Kept in memory for the
// running window and, for pages that ask for it, in this device's local storage for the next
// start. Holds only figures the core computed (counts, durations): never a token or a forge text.
// An entry of another version or of a shape the page does not accept is dropped and read anew,
// never shown as an error. Pure apart from the guarded storage access (`createPageCache` takes
// the storage, so the tests run without a window).

/** Bumped when the stored shape changes; a store of another version is dropped as a whole. */
export const PAGE_CACHE_VERSION = 1;

/** The local-storage key of the kept figures. */
export const PAGE_CACHE_KEY = "gitoodo.pageCache";

/** Scopes kept per page: the filters a user switches between, not every one ever shown. */
export const PAGE_CACHE_SCOPES = 6;

/** Quiet time before the store is written: a burst of answers writes once. */
const WRITE_DELAY_MS = 1_000;

/** The part of `Storage` the cache uses. */
export interface CacheStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

interface Entry {
  readonly key: string;
  readonly value: unknown;
  /** Whether the entry goes into the storage too. */
  readonly persist: boolean;
}

export interface PageCache {
  /** The kept value of `page` for `key`, or `null` when none is kept or `accept` refuses it. */
  read<T>(page: string, key: string, accept: (value: unknown) => value is T): T | null;
  /**
   * Keeps `value` as the latest of `page` for `key`, the most recent scope first; `persist`
   * also keeps it for the next start (off for figures that only hold for the running window).
   */
  write(page: string, key: string, value: unknown, persist?: boolean): void;
  /** Writes what is pending to the storage now (tests; the window writes on its own). */
  flush(): void;
}

/** Parses a stored cache: pages with their entries, most recent first; anything else is dropped. */
export function parseStore(raw: string | null): Map<string, Entry[]> {
  const pages = new Map<string, Entry[]>();
  if (raw === null) return pages;
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return pages;
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) return pages;
  const { version, pages: stored } = value as Record<string, unknown>;
  if (version !== PAGE_CACHE_VERSION) return pages;
  if (typeof stored !== "object" || stored === null || Array.isArray(stored)) return pages;
  for (const [page, list] of Object.entries(stored)) {
    if (!Array.isArray(list)) continue;
    const entries: Entry[] = [];
    for (const item of list as unknown[]) {
      if (typeof item !== "object" || item === null) continue;
      const { key, value: kept } = item as Record<string, unknown>;
      if (typeof key !== "string" || kept === undefined) continue;
      entries.push({ key, value: kept, persist: true });
    }
    if (entries.length > 0) pages.set(page, entries.slice(0, PAGE_CACHE_SCOPES));
  }
  return pages;
}

/** The stored form of `pages`: only the entries meant for the next start. */
function serializeStore(pages: ReadonlyMap<string, readonly Entry[]>): string {
  const out: Record<string, { key: string; value: unknown }[]> = {};
  for (const [page, entries] of pages) {
    const kept = entries.filter((e) => e.persist).map(({ key, value }) => ({ key, value }));
    if (kept.length > 0) out[page] = kept;
  }
  return JSON.stringify({ version: PAGE_CACHE_VERSION, pages: out });
}

/**
 * A cache over `storage` (`null`: memory only). The storage is read on the first access and
 * written a moment after a change; a storage that throws (private mode, full) leaves the memory.
 */
export function createPageCache(
  storage: () => CacheStorage | null,
  schedule: (write: () => void) => void = (write) => {
    setTimeout(write, WRITE_DELAY_MS);
  },
): PageCache {
  let pages: Map<string, Entry[]> | null = null;
  let pending = false;
  let dirty = false;

  const load = (): Map<string, Entry[]> => {
    if (pages !== null) return pages;
    let raw: string | null;
    try {
      raw = storage()?.getItem(PAGE_CACHE_KEY) ?? null;
    } catch {
      raw = null;
    }
    pages = parseStore(raw);
    return pages;
  };

  const flush = () => {
    pending = false;
    if (!dirty || pages === null) return;
    dirty = false;
    try {
      storage()?.setItem(PAGE_CACHE_KEY, serializeStore(pages));
    } catch {
      // Full or blocked storage: the next start reads anew, the window keeps its memory.
    }
  };

  return {
    read<T>(page: string, key: string, accept: (value: unknown) => value is T): T | null {
      const entries = load().get(page);
      const index = entries?.findIndex((e) => e.key === key) ?? -1;
      if (entries === undefined || index < 0) return null;
      const value = entries[index]?.value;
      if (accept(value)) return value;
      // A shape of an earlier version: dropped, the page reads anew.
      const wasKept = entries[index]?.persist === true;
      entries.splice(index, 1);
      if (wasKept) {
        dirty = true;
        if (!pending) {
          pending = true;
          schedule(flush);
        }
      }
      return null;
    },
    write(page: string, key: string, value: unknown, persist = true): void {
      const all = load();
      const before = all.get(page) ?? [];
      const rest = before.filter((e) => e.key !== key);
      all.set(page, [{ key, value, persist }, ...rest].slice(0, PAGE_CACHE_SCOPES));
      // Memory-only figures change nothing stored unless they push a stored one out.
      if (!persist && !before.some((e) => e.persist)) return;
      dirty = true;
      if (!pending) {
        pending = true;
        schedule(flush);
      }
    },
    flush,
  };
}

function windowStorage(): CacheStorage | null {
  try {
    return typeof window === "undefined" ? null : window.localStorage;
  } catch {
    return null;
  }
}

/** The window's cache of page figures. */
export const pageCache: PageCache = createPageCache(windowStorage);

/** Whether `value` is an object; the start of every page's own check. */
export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Whether `value` is a finite number. */
export function isCount(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}
