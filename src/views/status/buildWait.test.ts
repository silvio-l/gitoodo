import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import type {
  BuildBudget,
  DiskCleanup,
  DiskReport,
  DiskUsage,
  StorageOverview,
} from "../../core/types";
import { formatBytes, setLanguage, t, tp } from "../../i18n";
import { LANGS } from "../../i18n/define";
import type { HostWaitSummary } from "../dashboard/control";
import { freeSplit, keepFreeStatus } from "../settings/cleanupLimits";
import { diskMarks } from "../settings/storage";
import { FreeParts } from "../settings/StoragePage";
import { BuildWaitHelp, buildWaitCleaned } from "./BuildWaitHelp";
import { buildWaitFacts, buildWaitFigures, buildWaitFree, type BuildWaitFacts } from "./buildWait";

const GIB = 1024 ** 3;
const GB = 1e9;

type Figures = Pick<StorageOverview, "budget" | "disk" | "auto">;

const disk = (build: number): NonNullable<StorageOverview["disk"]> => ({
  at: 1,
  total_bytes: 494 * GB,
  free_bytes: 47 * GB,
  worktrees: 3,
  worktree_bytes: 10 * GB,
  kept: 0,
  kept_bytes: 0,
  build_folders: build > 0 ? 2 : 0,
  build_bytes: build,
  agent_bytes: 0,
  own_bytes: 0,
  other_bytes: 437 * GB - build,
});

const held: Figures = {
  budget: {
    bytes: 0,
    used: 4 * GIB,
    keep_free: 15 * GIB,
    room: 29 * GIB,
    held: [
      { repo: "acme/app", need: 44 * GIB, short: 15 * GIB },
      { repo: "acme/web", need: 60 * GIB, short: 31 * GIB },
    ],
  },
  disk: disk(0),
  auto: {
    running_since: null,
    total_freed: 0,
    last_run: null,
    breakdown: null,
    suggestions: [],
    repo_build: [{ path: "/Users/a/dev/x/target", item: "B1", bytes: 1.7 * GB }],
  },
};

const summary: HostWaitSummary = {
  unknown: [],
  platforms: [],
  offline: 0,
  offlineMachines: [],
  offlineCauses: {},
  diskLow: 0,
  diskMachines: [],
  buildBudget: 3,
  buildMachines: ["macstudio"],
  osMismatch: 0,
  agentMissing: 0,
  loginExpired: 0,
  unexplained: 0,
  escalated: 0,
  escalatedCalm: 0,
};

function facts(over: Partial<BuildWaitFacts> = {}): BuildWaitFacts {
  const base = buildWaitFacts(held);
  if (base === null) throw new Error("expected figures");
  return { ...base, ...over };
}

function render(f: BuildWaitFacts): string {
  return renderToStaticMarkup(
    createElement(BuildWaitHelp, {
      summary,
      facts: f,
      testId: "t",
      onOpenStorage: () => undefined,
    }),
  );
}

describe("a build that does not fit here (#1809)", () => {
  beforeEach(() => {
    setLanguage("de");
  });

  it("reads the figures of the repository that misses the least", () => {
    expect(facts()).toEqual({
      repo: "acme/app",
      more: 1,
      need: 44 * GIB,
      short: 15 * GIB,
      free: 47 * GB,
      budget: held.budget,
      own: 0,
      repos: 1.7 * GB,
    });
  });

  it("has no figures while no repository waits or before the first judgement", () => {
    expect(buildWaitFacts(null)).toBeNull();
    expect(buildWaitFacts({ ...held, budget: null })).toBeNull();
    expect(buildWaitFacts({ ...held, budget: { bytes: 0, used: 0, keep_free: 15 * GIB } })).toBe(
      null,
    );
  });

  it("takes the free space from the live reading, as the Storage page's header", () => {
    const live: DiskReport = {
      level: "ok",
      paused: 0,
      volumes: [
        {
          roles: ["worktrees"],
          path: "/Users/a",
          free_bytes: 52 * GB,
          total_bytes: 494 * GB,
          low_bytes: 15 * GIB,
          critical_bytes: 2 * GB,
          level: "ok",
          free_up_bytes: 0,
        },
      ],
    };
    expect(buildWaitFacts(held, live)?.free).toBe(52 * GB);
  });

  it("tells a cap from the file apart from the space kept free", () => {
    const budget = {
      bytes: 40 * GIB,
      used: 31 * GIB,
      keep_free: 15 * GIB,
      room: 9 * GIB,
      held: [{ repo: "acme/app", need: 20 * GIB, short: 11 * GIB }],
    };
    const capped = buildWaitFacts({ ...held, budget });
    expect(capped).not.toBeNull();
    if (capped === null) return;
    const { key, params } = buildWaitFigures(capped);
    expect(key).toBe("health.hostWaitBuildCap");
    // The room under the cap, then the same sum: build − left = missing.
    expect(params.room).toBe("10");
    expect(params.need).toBe("21");
    expect(params.short).toBe("11");
    expect(
      buildWaitFigures(facts({ budget: { ...budget, bytes: 0, keep_free: 0, held: [] } })).key,
    ).toBe("health.hostWaitBuildNoKeep");
  });

  it("says what is free, what is kept free, what is left and what is missing", () => {
    const { key, params } = buildWaitFigures(facts());
    expect(t(key, params)).toBe(
      "Der Build von acme/app braucht etwa 47 GB. Dort sind 47 GB frei; nach Abzug der 16 GB, die du für dich frei hältst, bleiben 31 GB – es fehlen 16 GB.",
    );
  });

  it("offers Gitoodo's own build output first, else the user's after a confirmation", () => {
    expect(buildWaitFree(facts({ own: 3 * GB, repos: 1.7 * GB }))).toEqual({
      kind: "own",
      bytes: 3 * GB,
    });
    expect(buildWaitFree(facts())).toEqual({ kind: "repos", bytes: 1.7 * GB });
    expect(buildWaitFree(facts({ own: 0, repos: 0 }))).toBeNull();
  });

  it("is one card with the figures and the ways out, never the vague promise", () => {
    const html = render(facts());
    expect(html).toContain(tp("health.hostWaitBuildHead", 3, { host: "macstudio" }));
    expect(html).toContain(t("health.hostWaitBuildMore", { count: "1" }));
    expect(html).toContain(t("health.hostWaitBuildFreeRepos", { size: formatBytes(1.7 * GB) }));
    expect(html).toContain("t-build-reserve");
    expect(html).not.toContain("Platz geschaffen");
    // Gitoodo's own build output goes at once, so it is the main way out.
    const own = render(facts({ own: 8.2 * GB }));
    expect(own).toContain(t("storage.diskRemoveBuild", { size: formatBytes(8.2 * GB) }));
    expect(own).not.toContain("t-build-repos");
    // Nothing to free: only the reserve is left to change.
    const none = render(facts({ own: 0, repos: 0 }));
    expect(none).not.toContain("t-build-free");
    expect(none).not.toContain("t-build-repos");
    expect(none).toContain("t-build-reserve");
  });

  it("has every text in every language", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      const html = render(facts());
      expect(html, lang).toContain("macstudio");
      expect(html, lang).toContain("acme/app");
      expect(html, lang).not.toMatch(/\{(repo|need|free|room|keep|short|host|size|count)\}/u);
    }
  });
});

describe("the figures add up as written (#1809)", () => {
  // The browser demo with `?storageHeld` (src/platform/browser.ts): 61.4 GB free, the automatic
  // 15 GiB kept free, and a build that misses 12 GiB.
  const DEMO_FREE = 61.4 * GB;
  const keep = 15 * GIB;
  const room = DEMO_FREE - keep;
  const budget: BuildBudget = {
    bytes: 0,
    used: 41.5 * GB,
    keep_free: keep,
    room,
    held: [{ repo: "acme-labs/engine", need: room + 12 * GIB, short: 12 * GIB }],
  };
  const usage: DiskUsage = {
    ...disk(23.6 * GB),
    free_bytes: DEMO_FREE,
    other_bytes: 494 * GB - DEMO_FREE - 10 * GB - 23.6 * GB,
  };
  const demo: Figures = { ...held, budget, disk: usage };

  /** A figure as the language writes it, back to a number. */
  const value = (text: string | undefined): number =>
    Number(
      (text ?? "")
        .replace(/[^\d.,]/gu, "")
        .replace(/\./gu, "")
        .replace(",", "."),
    );
  /** In English the decimal sign is the point. */
  const valueEn = (text: string | undefined): number =>
    Number((text ?? "").replace(/[^\d.]/gu, ""));

  /** The value cell of one row of the free space's rows on the Storage page. */
  function row(html: string, id: string): string | undefined {
    const at = html.indexOf(`data-testid="settings-storage-free-${id}"`);
    if (at < 0) return undefined;
    return /storage-sub__value">([^<]+)</u.exec(html.slice(at))?.[1];
  }

  for (const lang of ["de", "en"] as const) {
    it(`free − kept free = left and build − left = missing on the page and the card (${lang})`, () => {
      setLanguage(lang);
      const num = lang === "de" ? value : valueEn;
      // The page: the "Free" total and its rows.
      const split = freeSplit(DEMO_FREE, budget);
      const page = renderToStaticMarkup(
        createElement(FreeParts, { marks: diskMarks(usage, budget), split }),
      );
      const freeTotal = num(formatBytes(DEMO_FREE));
      const reserve = num(row(page, "reserve"));
      const left = num(row(page, "room"));
      const build = num(row(page, "need"));
      const missing = num(/storage-sub__note--short">([^<]+)</u.exec(page)?.[1]);
      expect([freeTotal, reserve, left, build, missing]).toEqual([61, 16, 45, 58, 13]);
      expect(freeTotal - reserve).toBe(left);
      expect(build - left).toBe(missing);

      // The card: the same figures in its sentence.
      const facts = buildWaitFacts(demo);
      expect(facts).not.toBeNull();
      if (facts === null) return;
      const { key, params } = buildWaitFigures(facts);
      const html = renderToStaticMarkup(
        createElement(BuildWaitHelp, {
          summary,
          facts,
          testId: "t",
          onOpenStorage: () => undefined,
        }),
      );
      expect(html).toContain(t(key, params));
      expect(num(params.free)).toBe(freeTotal);
      expect(num(params.free) - num(params.keep)).toBe(num(params.room));
      expect(num(params.need) - num(params.room)).toBe(num(params.short));
      expect([params.keep, params.room, params.need, params.short].map(num)).toEqual([
        reserve,
        left,
        build,
        missing,
      ]);

      // The status line under "Für dich frei halten" says the same.
      const lines = keepFreeStatus(usage, budget).map((line) => t(line.key, line.params));
      expect(lines.join(" ")).toContain(t("storage.keepFreeStays", { keep: params.keep }));
      expect(lines.join(" ")).toContain(
        t("storage.keepFreeHeld", {
          repo: "acme-labs/engine",
          need: params.need,
          short: params.short,
        }),
      );
    });
  }

  it("keeps the sums with one decimal on a nearly full disk", () => {
    setLanguage("de");
    const free = 7.34 * GB;
    const small: BuildBudget = {
      bytes: 0,
      used: 0,
      keep_free: 5 * GIB,
      room: free - 5 * GIB,
      held: [{ repo: "o/x", need: 4 * GIB, short: 4 * GIB - (free - 5 * GIB) }],
    };
    const split = freeSplit(free, small);
    expect(split).toEqual({ digits: 1, free: 7.3, keep: 5.4, room: 1.9, cap: false });
    const f = buildWaitFacts({ ...held, budget: small, disk: { ...usage, free_bytes: free } });
    if (f === null) throw new Error("expected figures");
    const { params } = buildWaitFigures(f);
    expect(params).toMatchObject({
      free: "7,3",
      keep: "5,4",
      room: "1,9",
      need: "4,3",
      short: "2,4",
    });
  });

  it("never shows nothing missing while the build waits", () => {
    // The reading moved on since the dispatcher judged: the build is what is left plus its gap.
    const f = buildWaitFacts({
      ...held,
      budget: { ...budget, held: [{ repo: "o/x", need: 40 * GB, short: 2 * GB }] },
      disk: usage,
    });
    if (f === null) throw new Error("expected figures");
    const { params } = buildWaitFigures(f);
    expect(params).toMatchObject({ room: "45", need: "47", short: "2" });
  });
});

describe("what the clean-up for the waiting builds freed (#1804)", () => {
  const cleanup = (over: Partial<DiskCleanup>): DiskCleanup => ({
    running: false,
    done_for: "ok",
    at: 100,
    freed_bytes: 0,
    ...over,
  });

  it("says what went once the pass for the builds ran, and nothing before", () => {
    const ran = cleanup({ build_held: true, build_done: true, freed_bytes: 9 });
    expect(buildWaitCleaned(ran)).toEqual({ freed: 9 });
    expect(buildWaitCleaned(cleanup({ build_held: true, build_done: true }))).toEqual({ freed: 0 });
    expect(buildWaitCleaned(cleanup({ build_held: true }))).toBeNull();
    expect(buildWaitCleaned(cleanup({ build_held: true, build_done: true, at: 0 }))).toBeNull();
    // An older dispatcher, or no wait: no line.
    expect(buildWaitCleaned(cleanup({}))).toBeNull();
    expect(buildWaitCleaned(undefined)).toBeNull();
  });

  it("has its sentences in every language", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      expect(t("health.hostWaitBuildCleaned", { size: "9 GB" })).toContain("9 GB");
      expect(t("health.hostWaitBuildCleanedNothing")).not.toBe(
        "health.hostWaitBuildCleanedNothing",
      );
      expect(tp("health.noteBuildCleaning", 3)).not.toContain("health.");
    }
    setLanguage("de");
  });
});
