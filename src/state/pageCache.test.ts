import { describe, expect, it } from "vitest";
import {
  PAGE_CACHE_KEY,
  PAGE_CACHE_SCOPES,
  PAGE_CACHE_VERSION,
  createPageCache,
  isCount,
  isRecord,
  parseStore,
  type CacheStorage,
} from "./pageCache";

function memoryStorage(initial: string | null = null): CacheStorage & { value: string | null } {
  const store = {
    value: initial,
    getItem: (key: string) => (key === PAGE_CACHE_KEY ? store.value : null),
    setItem: (key: string, value: string) => {
      if (key === PAGE_CACHE_KEY) store.value = value;
    },
    removeItem: () => {
      store.value = null;
    },
  };
  return store;
}

const isNumber = (value: unknown): value is number => isCount(value);
const now = (write: () => void) => {
  write();
};

describe("page cache (#1659)", () => {
  it("shows a page's last figures per scope and keeps them for the next start", () => {
    const storage = memoryStorage();
    const cache = createPageCache(() => storage, now);
    expect(cache.read("overview", "a", isNumber)).toBeNull();
    cache.write("overview", "a", 3);
    cache.write("overview", "b", 5);
    expect(cache.read("overview", "a", isNumber)).toBe(3);
    expect(cache.read("overview", "b", isNumber)).toBe(5);
    // Another page with the same scope keeps its own figures.
    expect(cache.read("release", "a", isNumber)).toBeNull();
    const next = createPageCache(() => storage, now);
    expect(next.read("overview", "a", isNumber)).toBe(3);
  });

  it("replaces a scope's figures with the fresh read", () => {
    const cache = createPageCache(() => null, now);
    cache.write("overview", "a", 3);
    cache.write("overview", "a", 4);
    expect(cache.read("overview", "a", isNumber)).toBe(4);
  });

  it("keeps a few scopes per page, the most recent ones", () => {
    const cache = createPageCache(() => null, now);
    for (let i = 0; i <= PAGE_CACHE_SCOPES; i += 1) cache.write("overview", `s${String(i)}`, i);
    expect(cache.read("overview", "s0", isNumber)).toBeNull();
    expect(cache.read("overview", `s${String(PAGE_CACHE_SCOPES)}`, isNumber)).toBe(
      PAGE_CACHE_SCOPES,
    );
  });

  it("keeps memory-only figures out of the storage", () => {
    const storage = memoryStorage();
    const cache = createPageCache(() => storage, now);
    cache.write("status", "a", 1, false);
    expect(cache.read("status", "a", isNumber)).toBe(1);
    expect(storage.value).toBeNull();
    cache.write("overview", "a", 2);
    expect(parseStore(storage.value).has("status")).toBe(false);
  });

  it("drops a damaged store or one of another version and reads anew", () => {
    for (const raw of [
      "{",
      "[]",
      JSON.stringify({
        version: PAGE_CACHE_VERSION + 1,
        pages: { overview: [{ key: "a", value: 1 }] },
      }),
      JSON.stringify({ version: PAGE_CACHE_VERSION, pages: [] }),
    ]) {
      const cache = createPageCache(() => memoryStorage(raw), now);
      expect(cache.read("overview", "a", isNumber)).toBeNull();
    }
  });

  it("drops a kept value of a shape the page no longer accepts", () => {
    const storage = memoryStorage(
      JSON.stringify({
        version: PAGE_CACHE_VERSION,
        pages: { overview: [{ key: "a", value: "old" }, { key: 7 }, { key: "b", value: 2 }] },
      }),
    );
    const cache = createPageCache(() => storage, now);
    expect(cache.read("overview", "a", isNumber)).toBeNull();
    expect(cache.read("overview", "b", isNumber)).toBe(2);
    expect(
      parseStore(storage.value)
        .get("overview")
        ?.map((e) => e.key),
    ).toEqual(["b"]);
  });

  it("keeps working in memory when the storage throws", () => {
    const broken: CacheStorage = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("full");
      },
      removeItem: () => undefined,
    };
    const cache = createPageCache(() => broken, now);
    cache.write("overview", "a", 1);
    expect(cache.read("overview", "a", isNumber)).toBe(1);
  });

  it("writes a burst of figures once", () => {
    const storage = memoryStorage();
    const writes: (() => void)[] = [];
    const cache = createPageCache(
      () => storage,
      (write) => writes.push(write),
    );
    cache.write("overview", "a", 1);
    cache.write("overview", "a", 2);
    expect(writes).toHaveLength(1);
    expect(storage.value).toBeNull();
    cache.flush();
    expect(parseStore(storage.value).get("overview")?.[0]?.value).toBe(2);
  });

  it("checks shapes", () => {
    expect(isRecord({})).toBe(true);
    expect(isRecord([])).toBe(false);
    expect(isCount(Number.NaN)).toBe(false);
  });
});
