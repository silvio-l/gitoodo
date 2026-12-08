import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { SEARCH_TERMS } from "./structure";
import type { BuildBudget, DiskUsage } from "../../core/types";
import { t } from "../../i18n";
import { LIMIT_FIELDS, cleanupGb, gbOf, keepFreeStatus, keepFreeStored } from "./cleanupLimits";

const here = fileURLToPath(new URL(".", import.meta.url));
const source = (name: string) => readFileSync(join(here, name), "utf8");

describe("cleanup limits on the storage page", () => {
  it("are on the storage page and no longer on the dispatcher page", () => {
    expect(source("StoragePage.tsx")).toContain("<StorageLimits");
    const limits = source("StorageLimits.tsx");
    const dispatcher = source("DispatcherPage.tsx");
    for (const field of LIMIT_FIELDS) {
      expect(limits).toContain(`"${field}"`);
      expect(dispatcher).not.toContain(field);
    }
  });

  it("are found by the search under storage", () => {
    const storage = SEARCH_TERMS.storage ?? [];
    expect(storage).toEqual(
      expect.arrayContaining([
        "storage.limitKeepFree",
        "storage.limitLeftovers",
        "storage.limitBranches",
      ]),
    );
    expect(SEARCH_TERMS.dispatcher ?? []).not.toContain("storage.limitKeepFree");
  });

  it("hold one space setting on the disk (#1809)", () => {
    expect([...LIMIT_FIELDS].sort()).toEqual([
      "keep_free_gb",
      "leftover_expiry_days",
      "remote_branch_grace_hours",
    ]);
    const limits = source("StorageLimits.tsx");
    for (const gone of ["min_free_disk", "build_budget_gb", "limitPercent", "limitBudget"]) {
      expect(limits).not.toContain(gone);
    }
  });
});

const GIB = 1024 ** 3;

function disk(free: number, copies: number): DiskUsage {
  return {
    at: 0,
    total_bytes: 500 * GIB,
    free_bytes: free * GIB,
    worktrees: 4,
    worktree_bytes: (copies - 6) * GIB,
    kept: 0,
    kept_bytes: 0,
    build_folders: 2,
    build_bytes: 6 * GIB,
    agent_bytes: 0,
    own_bytes: 0,
    other_bytes: 0,
  };
}

const text = (lines: ReturnType<typeof keepFreeStatus>) =>
  lines.map((l) => t(l.key, l.params)).join(" ");

describe("Für dich frei halten", () => {
  it("stores blank or the word for automatic as automatic, numbers as typed", () => {
    expect(keepFreeStored("", "Automatisch")).toBe("");
    expect(keepFreeStored(" automatisch ", "Automatisch")).toBe("");
    expect(keepFreeStored(" 40 ", "Automatisch")).toBe("40");
    // Not a number: the core refuses it at the field.
    expect(keepFreeStored("viel", "Automatisch")).toBe("viel");
  });

  it("names where the automatic cleanup starts and how far it frees for a fixed value", () => {
    expect(cleanupGb("10")).toEqual({ start: "20", goal: "30" });
    expect(cleanupGb("")).toBeNull();
    expect(cleanupGb("0")).toBeNull();
    expect(cleanupGb("x")).toBeNull();
  });

  it("speaks GB like the field: GiB, whole from 10 on", () => {
    expect(gbOf(165 * GIB)).toBe("165");
    expect(gbOf(2.5 * GIB)).toBe("2.5");
    expect(gbOf(-1)).toBe("0");
  });

  it("says that new workers start, with the room for builds and what stays free", () => {
    const budget: BuildBudget = { bytes: 0, used: 6 * GIB, keep_free: 15 * GIB, room: 150 * GIB };
    const lines = keepFreeStatus(disk(165, 56), budget);
    expect(lines.map((l) => l.key)).toEqual(["storage.keepFreeNow", "storage.keepFreeStart"]);
    // Measured sizes in GB (10^9 bytes), as the header writes the free space.
    expect(lines[0]?.params).toEqual({ free: "177", copies: "60" });
    // Kept free and left in the same GB, so 177 − 16 = 161 as written (#1809).
    expect(lines[1]?.params).toEqual({ room: "161", keep: "16" });
    expect(lines.some((l) => l.held === true)).toBe(false);
    expect(text(lines)).toContain("177");
  });

  it("names the waiting repositories, their need and the shortfall", () => {
    const held = [
      { repo: "acme/app", need: 12 * GIB, short: 3 * GIB },
      { repo: "acme/big", need: 40 * GIB, short: 31 * GIB },
      { repo: "acme/c", need: 40 * GIB, short: 31 * GIB },
      { repo: "acme/d", need: 40 * GIB, short: 31 * GIB },
    ];
    const lines = keepFreeStatus(disk(24, 56), {
      bytes: 0,
      used: 0,
      keep_free: 15 * GIB,
      room: 9 * GIB,
      hold: "build_space",
      held,
    });
    expect(lines.map((l) => l.key)).toEqual([
      "storage.keepFreeNow",
      "storage.keepFreeHeld",
      "storage.keepFreeHeld",
      "storage.keepFreeHeld",
      "storage.keepFreeHeldMore",
      "storage.keepFreeStays",
    ]);
    // 26 GB free − 16 kept free = 10 left; 13 − 10 = 3 missing.
    expect(lines[1]?.params).toEqual({ repo: "acme/app", need: "13", short: "3" });
    expect(lines[4]?.params).toEqual({ count: "1" });
  });

  it("names a cap from the file only while it holds workers", () => {
    const lines = keepFreeStatus(disk(300, 56), {
      bytes: 50 * GIB,
      used: 48 * GIB,
      keep_free: 15 * GIB,
      hold: "build_budget",
      held: [{ repo: "acme/app", need: 4 * GIB, short: 2 * GIB }],
    });
    expect(lines.map((l) => l.key)).toContain("storage.keepFreeCap");
  });

  it("says when nothing is kept free, and only the measurement from an older core", () => {
    const off = keepFreeStatus(disk(100, 20), { bytes: 0, used: 0, keep_free: 0 });
    expect(off.map((l) => l.key)).toEqual(["storage.keepFreeNow", "storage.keepFreeOffLine"]);
    expect(keepFreeStatus(disk(100, 20), { bytes: 92 * GIB, used: 41 * GIB })).toHaveLength(1);
    expect(keepFreeStatus(null, null)).toEqual([]);
    // Room not judged yet: what is free above the value.
    const early = keepFreeStatus(disk(100, 20), { bytes: 0, used: 0, keep_free: 15 * GIB });
    expect(early[1]?.params).toEqual({ room: "91", keep: "16" });
  });
});
