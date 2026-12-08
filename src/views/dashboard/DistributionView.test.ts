// Distribution subpage render tests (#2364): active repositories only, three-step precedence
// toggles with aria-pressed, live share preview, fallback note and empty state.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { RepoWeight } from "../../core/api";
import { emptyModel, type RepoInfo } from "../../core/repoGroups";
import type { ControlState, DispatcherStatusReply } from "../../core/types";
import { setLanguage, t, tp } from "../../i18n";
import { DistributionView } from "./DistributionView";

vi.mock("../../i18n", async (actual) => {
  const real = await actual<typeof import("../../i18n")>();
  return {
    ...real,
    useLanguage: () => "de" as const,
  };
});

let mockReady: string[] = [];
let mockRunning: string[] = [];
let mockOutsideFocus: string[] = [];
let mockRepos: readonly RepoInfo[] = [];
let mockWeights: ReadonlyMap<string, RepoWeight> = new Map();
let mockReply: DispatcherStatusReply | null = null;
let mockControl: ControlState | null = null;

vi.mock("../sidebar/workspace", () => ({
  useWorkspace: () => ({
    model: emptyModel(),
    accountLabels: new Map([
      ["acc", "Forge A"],
      ["other", "Forge B"],
    ]),
    readModel: mockRepos.map((r) => ({
      account_id: r.account,
      full_name: r.fullName,
      issues: mockReady.includes(r.key)
        ? [{ readiness: "ready", outside_focus: mockOutsideFocus.includes(r.key) }]
        : [],
    })),
    workers: { seen: new Map(mockRunning.map((key) => [key + "#1", { repo: key }])) },
    repos: mockRepos,
    weights: mockWeights,
    prefs: { favorites: [] },
  }),
}));

vi.mock("../shell/useDispatcherStatus", () => ({
  useDispatcherStatus: () => ({ reply: mockReply }),
}));

vi.mock("../../state/halt", async (actual) => {
  const real = await actual<typeof import("../../state/halt")>();
  return {
    ...real,
    useControlState: () => mockControl,
  };
});

function repo(fullName: string, state: RepoInfo["state"]): RepoInfo {
  const [owner = "o", name = fullName] = fullName.split("/");
  return {
    key: `acc/${fullName}`,
    account: "acc",
    forge: "forgejo.example.test",
    kind: "gitea",
    owner,
    name,
    fullName,
    state,
    activity: null,
  };
}

function runningReply(max_workers: number): DispatcherStatusReply {
  return {
    state: "running",
    status: {
      usage: {
        five_hour: null,
        seven_day: null,
        models: {},
        updated_at: null,
        stale: false,
        source: null,
      },
      threshold_percent: 90,
      throttled: false,
      locked_until: null,
      workers: 0,
      max_workers,
      queued: 0,
    },
  };
}

afterEach(() => {
  setLanguage("de");
  mockRepos = [];
  mockReady = [];
  mockRunning = [];
  mockOutsideFocus = [];
  mockWeights = new Map();
  mockReply = null;
  mockControl = null;
});

describe("DistributionView (#2364)", () => {
  it("renders only active repositories with three-step toggles and live share preview", () => {
    setLanguage("de");
    mockRepos = [
      repo("kiezwerk/pegelstand", "active"),
      repo("kiezwerk/radkeller", "active"),
      repo("kiezwerk/hofladen", "active"),
      repo("kiezwerk/archiv", "paused"),
    ];
    mockWeights = new Map<string, RepoWeight>([
      ["acc/kiezwerk/pegelstand", "high"],
      ["acc/kiezwerk/hofladen", "low"],
    ]);
    mockReady = mockRepos.map((r) => r.key);
    mockReply = runningReply(8);

    const html = renderToStaticMarkup(createElement(DistributionView));
    expect(html).toContain(tp("weight.activeRepos", 3));
    expect(html).toContain(tp("weight.availableSlots", 8));
    expect(html).not.toContain("kiezwerk/archiv");
    expect(html).not.toContain("distribution-fallback-note");
    expect(html).toContain("~4 von 8 Plätzen");
    expect(html).toContain("~2 von 8 Plätzen");
    expect(html).toContain("~1 von 8 Plätzen");
    expect(html).toContain('aria-pressed="true" data-level="high"');
    expect(html).toContain('aria-pressed="true" data-level="normal"');
    expect(html).toContain('aria-pressed="true" data-level="low"');
    expect(html).toContain(t("weight.switchLabel", { repo: "kiezwerk/pegelstand" }));
  });

  it("identifies same-name repositories visibly and in each switch", () => {
    const first = repo("team/app", "active");
    mockRepos = [first, { ...first, key: "other/team/app", account: "other" }];
    const html = renderToStaticMarkup(createElement(DistributionView));
    for (const label of ["Forge A", "Forge B"]) {
      expect(html).toContain(`>${label}<`);
      expect(html).toContain(t("weight.switchLabel", { repo: `team/app (${label})` }));
    }
  });

  it("shares capacity among startable and running work only", () => {
    mockRepos = ["ready", "running", "outside", "idle"].map((name) =>
      repo(`team/${name}`, "active"),
    );
    mockReady = ["acc/team/ready", "acc/team/outside"];
    mockOutsideFocus = ["acc/team/outside"];
    mockRunning = ["acc/team/running"];
    mockReply = runningReply(8);
    const html = renderToStaticMarkup(createElement(DistributionView));
    for (const [name, share] of [
      ["ready", 4],
      ["running", 4],
      ["outside", 0],
      ["idle", 0],
    ]) {
      expect(html).toContain(
        `data-testid="distribution-share-team-${name}">~${share} von 8 Plätzen`,
      );
    }
  });

  it("shows the fallback note when the dispatcher is offline and empty state when none is active", () => {
    setLanguage("en");
    mockRepos = [repo("harborlight/tidewatch", "observed")];
    mockReply = { state: "offline", status: null };
    mockControl = { paused: false, held: [], vetoed: [], max_workers: 6 };

    const html = renderToStaticMarkup(createElement(DistributionView));
    expect(html).toContain("0 active repositories");
    expect(html).toContain("6 available slots");
    expect(html).toContain("distribution-fallback-note");
    expect(html).toContain("distribution-empty");
  });
});
