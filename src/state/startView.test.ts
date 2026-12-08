import { afterEach, describe, expect, it } from "vitest";
import type { AccountConfig, ReleaseReport, RepoModel, SnapshotEvent } from "../core/types";
import { formatEarlier, setLanguage } from "../i18n";
import { shownReleases } from "../views/dashboard/release";
import { releasesToStore } from "./releaseMemory";
import { composeStartView, earlierRepos, parseStartView, START_VIEW_VERSION } from "./startView";

const account = {
  id: "a",
  kind: "gitea",
  label: "Forge",
  base_url: "https://git.example.org",
  login: "alex",
  // Fields the window may carry that never belong in the stored view.
  token: "should-not-be-stored",
  worker_token_hint: "x",
} as unknown as AccountConfig;

const synced: SnapshotEvent = {
  account: "a",
  questions: [],
  dashboard: [{ full_name: "o/r" } as unknown as SnapshotEvent["dashboard"][number]],
  error: "a moment's error",
  repos: ["o/r", "o/s"],
  synced: true,
};

const model = {
  account_id: "a",
  full_name: "o/r",
  state: "active",
  issues: [],
  secret_extra: "dropped",
} as unknown as RepoModel;

/** When the releases from earlier were read: 23 Nov 2026, 14:32 local time. */
const READ_AT = new Date(2026, 10, 23, 14, 32).getTime();

const report = {
  polled_at: "2026-11-23T13:32:00Z",
  repos: [
    {
      account_id: "a",
      full_name: "o/r",
      release: { enabled: true, items: [], releases: [{ title: "v1.2.0" }] },
      secret_extra: "dropped",
    },
    { account_id: "gone", full_name: "o/gone", release: { enabled: true, items: [] } },
  ],
} as unknown as ReleaseReport;

function compose() {
  return composeStartView({
    accounts: [account],
    snapshots: [
      synced,
      // Not synced and nothing shown: an empty account must not be stored as "empty".
      { ...synced, account: "a", dashboard: [], synced: false },
      // An account removed meanwhile.
      { ...synced, account: "gone" },
    ],
    readModel: [model, { ...model, account_id: "gone" }],
    counts: { questions: 2, total: 2, unseen: 0 },
    releases: { at: READ_AT, report },
  });
}

describe("start view (#940)", () => {
  it("survives the round trip through storage", () => {
    const stored = JSON.parse(JSON.stringify({ ...compose(), savedAt: 42 })) as unknown;
    const view = parseStartView(stored);
    expect(view).not.toBeNull();
    expect(view?.savedAt).toBe(42);
    expect(view?.accounts.map((a) => a.id)).toEqual(["a"]);
    expect(view?.snapshots).toHaveLength(1);
    expect(view?.snapshots[0]?.repos).toEqual(["o/r", "o/s"]);
    expect(view?.counts?.questions).toBe(2);
    expect(earlierRepos(view, "a")).toEqual(["o/r", "o/s"]);
    expect(earlierRepos(view, "other")).toBeNull();
  });

  it("stores no token, no extra field and no error of the moment", () => {
    const text = JSON.stringify(compose());
    expect(text).not.toContain("should-not-be-stored");
    expect(text).not.toContain("token");
    expect(text).not.toContain("secret_extra");
    expect(text).not.toContain("a moment's error");
    expect(text).not.toContain("gone");
  });

  it("drops a damaged, foreign or empty view whole", () => {
    const good = { ...compose(), savedAt: 1 };
    expect(parseStartView(null)).toBeNull();
    expect(parseStartView("x")).toBeNull();
    expect(parseStartView({ ...good, version: START_VIEW_VERSION + 1 })).toBeNull();
    expect(parseStartView({ ...good, savedAt: "now" })).toBeNull();
    expect(parseStartView({ ...good, accounts: [] })).toBeNull();
    expect(parseStartView({ ...good, snapshots: [{ account: 1 }] })).toBeNull();
    expect(parseStartView({ ...good, counts: { questions: "2" } })).toBeNull();
  });
});

describe("releases from earlier (#1694)", () => {
  afterEach(() => {
    setLanguage("system");
  });

  it("stores the releases of known accounts with their own time, and reads them back", () => {
    const view = parseStartView(JSON.parse(JSON.stringify({ ...compose(), savedAt: 42 })));
    expect(view?.releases?.at).toBe(READ_AT);
    expect(view?.releases?.report.repos.map((r) => r.full_name)).toEqual(["o/r"]);
    expect(JSON.stringify(view)).not.toContain("secret_extra");
    // A view from before releases were stored still loads, without them.
    const older: Record<string, unknown> = { ...compose(), savedAt: 1 };
    delete older["releases"];
    expect(parseStartView(older)?.releases).toBeNull();
    // Malformed releases drop the view whole.
    expect(parseStartView({ ...compose(), savedAt: 1, releases: { at: "x" } })).toBeNull();
    expect(
      parseStartView({ ...compose(), savedAt: 1, releases: { at: 1, report: { repos: [1] } } }),
    ).toBeNull();
  });

  it("keeps the releases from earlier when this session read none", () => {
    const earlier = { at: 1, report };
    const fresh = { at: 2, report };
    expect(releasesToStore(null, earlier)).toBe(earlier);
    expect(releasesToStore(fresh, earlier)).toBe(fresh);
    expect(releasesToStore(null, null)).toBeNull();
  });

  it("shows the releases from earlier with their time until fresh ones arrive", () => {
    const earlier = composeStartView({
      accounts: [account],
      snapshots: [],
      readModel: [],
      counts: null,
      releases: { at: READ_AT, report },
    }).releases;
    for (const kind of ["loading", "busy"] as const) {
      const shown = shownReleases({ kind }, earlier);
      expect(shown.earlierAt).toBe(READ_AT);
      expect(shown.view.kind).toBe("ready");
    }
    const fresh = { kind: "empty", polledAt: null } as const;
    expect(shownReleases(fresh, earlier)).toEqual({ view: fresh, earlierAt: null });
    expect(shownReleases({ kind: "loading" }, null).earlierAt).toBeNull();
  });

  it("names the time from earlier in local time, with the day before today", () => {
    setLanguage("de");
    const sameDay = new Date(2026, 10, 23, 20, 0).getTime();
    expect(formatEarlier(READ_AT, sameDay)).toBe("14:32");
    const nextDay = new Date(2026, 10, 24, 9, 0).getTime();
    expect(formatEarlier(READ_AT, nextDay)).toContain("23.");
    expect(formatEarlier(READ_AT, nextDay)).toContain("14:32");
    expect(formatEarlier(READ_AT, new Date(2027, 0, 2).getTime())).toContain("2026");
  });
});
