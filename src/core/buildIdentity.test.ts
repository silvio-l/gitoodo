import { describe, expect, it } from "vitest";
import {
  builtAt,
  channelOf,
  detailsText,
  footerVersion,
  formatBuildTime,
  fullCommit,
  isDevBuild,
  shortCommit,
} from "./buildIdentity";
import type { BuildIdentity } from "./types";

const FULL = "1a2b3c4d5e6f708192a3b4c5d6e7f80912a3b4c5";

const current: BuildIdentity = {
  version: "0.1.0",
  commit: "1a2b3c4d5-dirty",
  commit_full: FULL,
  dirty: true,
  built_at: "2026-11-16T09:41:07Z",
  variant: "store",
  test_access: false,
  os: "macos",
  arch: "aarch64",
};

/** A build from before the About page: short commit and variant only. */
const older: BuildIdentity = { version: "0.0.9", commit: "9f8e7d6c5", variant: "direct" };

describe("status bar", () => {
  it("shows only the plain version, without commit or dirty mark", () => {
    expect(footerVersion(current)).toBe("0.1.0");
    expect(footerVersion(older)).toBe("0.0.9");
  });
});

describe("commit", () => {
  it("shows the full hash and a short display without the dirty mark", () => {
    expect(fullCommit(current)).toBe(FULL);
    expect(shortCommit(current)).toBe("1a2b3c4d5");
    expect(isDevBuild(current)).toBe(true);
  });

  it("falls back to the short commit of older builds", () => {
    expect(fullCommit(older)).toBe("9f8e7d6c5");
    expect(shortCommit(older)).toBe("9f8e7d6c5");
    expect(isDevBuild(older)).toBe(false);
    expect(isDevBuild({ ...older, commit: "9f8e7d6c5-dirty" })).toBe(true);
  });

  it("has none without Git metadata", () => {
    expect(fullCommit({ ...older, commit: "unknown" })).toBeNull();
    expect(shortCommit({ ...older, commit: "unknown", commit_full: "unknown" })).toBeNull();
  });

  it("keeps a distributor's own commit label as it is", () => {
    const own = { ...older, commit: "release-7", commit_full: "release-7" };
    expect(shortCommit(own)).toBe("release-7");
  });
});

describe("channel", () => {
  it("names direct, Mac App Store, MSIX and other store builds", () => {
    expect(channelOf({ ...current, variant: "direct" })).toBe("direct");
    expect(channelOf(current)).toBe("mas");
    expect(channelOf({ ...current, os: "windows" })).toBe("msix");
    expect(channelOf({ ...current, os: "other" })).toBe("store");
    expect(channelOf({ ...older, variant: "store" })).toBe("store");
  });
});

describe("build time", () => {
  it("reads UTC ISO-8601", () => {
    expect(builtAt(current)?.toISOString()).toBe("2026-11-16T09:41:07.000Z");
  });

  it("is unknown for older builds and unreadable values, never a crash", () => {
    expect(builtAt(older)).toBeNull();
    expect(builtAt({ ...current, built_at: null })).toBeNull();
    expect(builtAt({ ...current, built_at: "" })).toBeNull();
    expect(builtAt({ ...current, built_at: "16.11.2026" })).toBeNull();
    expect(builtAt({ ...current, built_at: "2026-13-45T99:00:00Z" })).toBeNull();
    expect(builtAt({ ...current, built_at: "2026-11-16T09:41:07+01:00" })).toBeNull();
  });

  const at = new Date("2026-11-16T09:41:07Z");

  it("formats in the UI language and the given time zone, with the zone named", () => {
    const berlin = formatBuildTime(at, "de-DE", "Europe/Berlin");
    expect(berlin).toContain("16. November 2026");
    expect(berlin).toContain("10:41");
    expect(berlin).toMatch(/MEZ|GMT\+1/);
    const london = formatBuildTime(at, "en-GB", "Europe/London");
    expect(london).toContain("16 November 2026");
    expect(london).toContain("09:41");
    expect(london).toMatch(/GMT|UTC/);
    const tokyo = formatBuildTime(at, "en-GB", "Asia/Tokyo");
    expect(tokyo).toContain("18:41");
    expect(tokyo).toMatch(/GMT\+9|JST/);
  });

  it("moves the date across midnight in the user's zone", () => {
    const late = new Date("2026-11-16T23:30:00Z");
    expect(formatBuildTime(late, "de-DE", "Europe/Berlin")).toContain("17. November 2026");
    expect(formatBuildTime(late, "es-ES", "America/New_York")).toContain("16 de noviembre de 2026");
  });
});

describe("details for a bug report", () => {
  it("lists version, full commit, UTC build time, variant and system", () => {
    expect(detailsText(current)).toBe(
      [
        "Gitoodo 0.1.0",
        `Commit: ${FULL} (dirty)`,
        "Built: 2026-11-16T09:41:07Z",
        "Variant: mas",
        "OS: macos aarch64",
      ].join("\n"),
    );
  });

  it("marks a test-access build and says unknown for what an older build lacks", () => {
    expect(detailsText({ ...current, dirty: false, test_access: true, os: "windows" })).toContain(
      "Variant: msix, test-access",
    );
    expect(detailsText(older)).toBe(
      [
        "Gitoodo 0.0.9",
        "Commit: 9f8e7d6c5",
        "Built: unknown",
        "Variant: direct",
        "OS: unknown",
      ].join("\n"),
    );
  });

  it("never copies anything beyond its five fields", () => {
    const leaky = {
      ...current,
      token: "ghp_secretsecretsecret",
      account: "silvio@forge.example",
      path: "/Users/someone/.config/gitoodo",
    } as BuildIdentity;
    const text = detailsText(leaky);
    expect(text).not.toMatch(/ghp_|secret|@|\/Users|\.config|forge\.example/);
    expect(text.split("\n").map((line) => line.split(" ")[0])).toEqual([
      "Gitoodo",
      "Commit:",
      "Built:",
      "Variant:",
      "OS:",
    ]);
  });
});
