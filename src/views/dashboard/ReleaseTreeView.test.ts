// The release tree (release tree): each repository's open releases and its issues in no release as
// one tree, collapsed by default, with the same buttons at the end of every node.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { IssueModel, ReleaseItem, ReleaseItemState, RepoRelease } from "../../core/types";
import { DEFAULT_PRIORITY_NAMES } from "../../core/priority";
import { setLanguage } from "../../i18n";
import { releaseViewState, type ReleaseRepoView } from "./release";
import type { TreeBatch } from "./ReleaseBatchBar";
import {
  RELEASE_OPEN_KEY,
  releaseBranchNode,
  releaseLooseNode,
  releaseRepoNode,
  withLoose,
} from "./releaseTree";
import { ReleaseActivityBar, ReleaseTreeView, withAutopilot } from "./ReleaseView";

// The sidebar's structure: no groups, no favourites; the repos stand flat in their own order.
vi.mock("../sidebar/workspace", async () => {
  const { emptyModel } = await import("../../core/repoGroups");
  const model = emptyModel();
  return {
    useWorkspace: () => ({ model, repos: [], accountLabels: new Map(), prefs: { favorites: [] } }),
  };
});

type Props = Parameters<typeof ReleaseTreeView>[0];

function item(number: number, state: ReleaseItemState = "open"): ReleaseItem {
  return { number, title: `Issue ${String(number)}`, html_url: "u", state, reason: "milestone" };
}

function issue(number: number): IssueModel {
  return {
    number,
    title: `Loose ${String(number)}`,
    html_url: "u",
    labels: [],
    readiness: "ready",
    dependencies: [],
    score: 0,
  } as unknown as IssueModel;
}

function views(...repos: RepoRelease[]): readonly ReleaseRepoView[] {
  const state = releaseViewState({ polled_at: "t", repos });
  if (state.kind !== "ready") throw new Error(state.kind);
  return state.repos;
}

/** o/app plans v1.4.0 (next: #1, #2) and v1.5.0 (#3); #5 is in no release. */
function planned(): ReleaseRepoView {
  const [view] = views({
    account_id: "acc",
    full_name: "o/app",
    release: {
      enabled: true,
      items: [item(1), item(2, "in-progress")],
      releases: [
        { id: 1, title: "v1.4.0", next: true, due: "2026-12-01", items: [item(1), item(2)] },
        { id: 2, title: "v1.5.0", items: [item(3)] },
      ],
    },
  });
  if (view === undefined) throw new Error("no view");
  return withLoose(view, [1, 2, 3, 5].map(issue));
}

/** o/plain plans nothing; its issues #7 and #8 stand right below it. */
function plain(): ReleaseRepoView {
  const [view] = views({
    account_id: "acc",
    full_name: "o/plain",
    release: { enabled: true, items: [] },
  });
  if (view === undefined) throw new Error("no view");
  return withLoose(view, [issue(7), issue(8)]);
}

const batch: TreeBatch = {
  narrowing: false,
  scoped: false,
  sort: "queue",
  names: DEFAULT_PRIORITY_NAMES,
  shows: (_repo, i) => i.state === "open" || i.state === "in-progress",
  labelsOf: (_repo, i) => i.labels ?? [],
  isSelected: () => false,
  onSelect: () => undefined,
  onSelectAll: () => undefined,
  onClear: () => false,
};

/** Every action a no-op; the lists the tree asks for are empty. */
const manage = new Proxy(
  {},
  {
    get: (_target, name) =>
      name === "sessionOf" ? () => null : String(name).endsWith("Of") ? () => [] : () => undefined,
  },
) as Props["actions"]["manage"];

const actions: Props["actions"] = {
  onAdd: () => undefined,
  onCut: () => undefined,
  onName: () => undefined,
  onFocus: () => undefined,
  workOf: () => null,
  focusSaving: () => false,
  pausedOf: () => null,
  onStart: () => undefined,
  manage,
  milestones: 0,
};

function render(repos: readonly ReleaseRepoView[], extra: Partial<Props["actions"]> = {}): string {
  return renderToStaticMarkup(
    createElement(ReleaseTreeView, {
      repos,
      onOpen: () => undefined,
      actions: { ...actions, ...extra },
      batch,
    }),
  );
}

/** The tree's rows in document order: `level node`. */
function rows(html: string): string[] {
  return [
    ...html.matchAll(/role="treeitem"[^>]*?aria-level="(\d+)"[^>]*?data-node="([^"]+)"/g),
  ].map((m) => `${m[1] ?? ""} ${m[2] ?? ""}`);
}

let stored: Record<string, string> = {};

beforeEach(() => {
  stored = {};
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => stored[k] ?? null,
    setItem: (k: string, v: string) => {
      stored[k] = v;
    },
    removeItem: (k: string) => {
      Reflect.deleteProperty(stored, k);
    },
  });
  setLanguage("en");
});

afterEach(() => {
  vi.unstubAllGlobals();
  setLanguage("en");
});

const open = (...ids: string[]) => {
  stored[RELEASE_OPEN_KEY] = JSON.stringify(Object.fromEntries(ids.map((id) => [id, true])));
};

describe("the release tree", () => {
  it("starts with every repository closed: no release and no issue shows", () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 10, 28, 12));
    const html = render([planned()]);
    vi.useRealTimers();
    expect(html).toContain('role="tree"');
    expect(rows(html)).toEqual([`1 ${releaseRepoNode("acc/o/app")}`]);
    expect(html).toMatch(/aria-expanded="false"[^>]*data-node="release-repo:acc\/o\/app"/);
    // Releases and issues of the repo in one line, its buttons at the end. Beside the next
    // release's bar every other count names its place, and the bar's release its due date
    // (#2670); the tooltip breaks the open work down.
    expect(html).toContain(
      "2 releases · +1 in no release · +1 in later releases" +
        '<span class="release-row__part" data-testid="release-pulse-due-o-app">due 1 Dec</span>',
    );
    expect(html).toContain(
      'title="v1.4.0: 1 open, 1 in progress\nv1.5.0: 1 open, 0 in progress\nNo release: 1 open, 0 in progress"',
    );
    expect(html).toContain('data-testid="release-settings-o-app"');
    expect(html).toContain('data-testid="release-new-o-app"');
    expect(html).toContain('data-testid="release-add-o-app"');
  });

  it("says on the closed row since when the release is overdue (#2670)", () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 11, 5, 12));
    try {
      const html = render([planned()]);
      expect(html).toContain(
        '<span class="release-row__part release-row__part--overdue" data-testid="release-pulse-due-o-app">overdue since 1 Dec</span>',
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows the release forecast on the closed row and on the release (#2671)", () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date(2026, 10, 28, 12));
    try {
      const base = planned();
      const forecast = {
        kind: "range",
        earliest: "2026-11-30",
        likely: "2026-12-03",
        latest: "2026-12-06",
        remaining: 2,
        closed: 40,
        days: 28,
      } as const;
      const view: ReleaseRepoView = {
        ...base,
        releases: (base.releases ?? []).map((r) => (r.next === true ? { ...r, forecast } : r)),
      };
      const closed = render([view]);
      // Likely after the due date (1 Dec): marked like an overdue date.
      expect(closed).toMatch(
        /class="release-row__part release-row__part--overdue" title="Likely done between 30 Nov and 6 Dec, most likely on 3 Dec\.\nThat is after the due date\.[^"]*" data-testid="release-pulse-forecast-o-app">likely 3 Dec</,
      );
      open(releaseRepoNode("acc/o/app"));
      expect(render([view])).toContain('data-testid="release-forecast-o-app-1">likely 3 Dec<');
    } finally {
      vi.useRealTimers();
    }
  });

  it("lists the open releases, the next first, and then the issues in no release", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([planned()]);
    expect(rows(html)).toEqual([
      `1 ${releaseRepoNode("acc/o/app")}`,
      `2 ${releaseBranchNode("acc/o/app", 1)}`,
      `2 ${releaseBranchNode("acc/o/app", 2)}`,
      `2 ${releaseLooseNode("acc/o/app")}`,
    ]);
    // The releases stay closed until opened themselves.
    expect(html).not.toContain("Issue 1");
    expect(html).toContain("No release");
    expect(html).toContain(">active<");
  });

  it("gives every node the same buttons at its end: session place, ▷ and …", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([planned()]);
    for (const id of ["o-app-1", "o-app-2", "o-app-none"]) {
      expect(html).toContain(`data-testid="release-focus-${id}"`);
      expect(html).toContain(`data-testid="release-menu-${id}"`);
    }
    // ▷ is marked on the release the autopilot works on only.
    expect(html.match(/data-pressed="true"/g)).toHaveLength(1);
    expect(html).toMatch(/data-pressed="true"[^>]*data-testid="release-focus-o-app-1"/);
  });

  it("shows a release's issues and the issues in no release once opened, one level deeper", () => {
    open(
      releaseRepoNode("acc/o/app"),
      releaseBranchNode("acc/o/app", 2),
      releaseLooseNode("acc/o/app"),
    );
    const html = render([planned()]);
    expect(rows(html)).toEqual([
      `1 ${releaseRepoNode("acc/o/app")}`,
      `2 ${releaseBranchNode("acc/o/app", 1)}`,
      `2 ${releaseBranchNode("acc/o/app", 2)}`,
      "3 release-item:acc/o/app#3",
      `2 ${releaseLooseNode("acc/o/app")}`,
      "3 release-item:acc/o/app#5",
    ]);
  });

  it("lists the issues of a repository without a release directly, without a lone node", () => {
    open(releaseRepoNode("acc/o/plain"));
    const html = render([plain()]);
    expect(rows(html)).toEqual([
      `1 ${releaseRepoNode("acc/o/plain")}`,
      "2 release-item:acc/o/plain#7",
      "2 release-item:acc/o/plain#8",
    ]);
    expect(html).not.toContain('data-testid="release-loose-');
  });

  it("keeps one tab stop: the first row", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([planned()]);
    expect(html.match(/role="treeitem"[^>]*tabindex="0"/g)).toHaveLength(1);
    expect(html).toMatch(/tabindex="0"[^>]*data-node="release-repo:acc\/o\/app"/);
  });
});

// Every repository of the sidebar is listed, with or without autopilot; one without has its
// releases, issues and menus, but no autopilot controls (docs/orchestrator/release.md).
describe("a repository without autopilot", () => {
  /** o/app as the core reports a repo without autopilot: observed, with its open issues. */
  function off(): ReleaseRepoView {
    const [view] = views({
      account_id: "acc",
      full_name: "o/app",
      state: "observed",
      issues: [issue(5)],
      release: {
        enabled: true,
        items: [item(1), item(2, "in-progress")],
        releases: [{ id: 1, title: "v1.4.0", next: true, items: [item(1), item(2)] }],
        focus: { choice: { kind: "next" }, active: true },
      },
    });
    if (view === undefined) throw new Error("no view");
    return withLoose(withAutopilot(view, undefined), view.issues ?? null);
  }

  it("is listed with its releases, its issues in no release and its menus", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([off()]);
    expect(rows(html)).toEqual([
      `1 ${releaseRepoNode("acc/o/app")}`,
      `2 ${releaseBranchNode("acc/o/app", 1)}`,
      `2 ${releaseLooseNode("acc/o/app")}`,
    ]);
    expect(html).toContain('data-testid="release-new-o-app"');
    expect(html).toContain('data-testid="release-add-o-app"');
    expect(html).toContain('data-testid="release-menu-o-app-1"');
    expect(html).toContain('data-testid="release-menu-o-app-none"');
  });

  it("shows no ▷, no active mark and no focus line", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([off()]);
    expect(html).not.toContain('data-testid="release-focus-');
    expect(html).not.toContain(">active<");
    expect(html).not.toContain("release-focus-line");
    expect(html).not.toContain("release-focus-all");
  });

  it("follows the stored autopilot before the next poll has it", () => {
    const [view] = views({
      account_id: "acc",
      full_name: "o/app",
      state: "observed",
      release: { enabled: true, items: [] },
    });
    if (view === undefined) throw new Error("no view");
    expect(withAutopilot(view, "active").autopilotOff).toBeUndefined();
    expect(withAutopilot(view, "active").autopilotPaused).toBeUndefined();
    expect(withAutopilot(view, "paused").autopilotOff).toBeUndefined();
    expect(withAutopilot(view, "paused").autopilotPaused).toBe(true);
    expect(withAutopilot(planned(), "observed").autopilotOff).toBe(true);
    expect(withAutopilot(planned(), "observed").autopilotPaused).toBeUndefined();
    expect(withAutopilot(planned(), "off").focus).toBeUndefined();
    expect(withAutopilot(planned(), undefined)).toEqual(planned());
  });
});

describe("the next release on a closed repository", () => {
  /** o/app's next release v2.0.0: #1 merged, #2 in progress, #3 and #4 open. */
  function underway(): ReleaseRepoView {
    const [view] = views({
      account_id: "acc",
      full_name: "o/app",
      release: {
        enabled: true,
        items: [item(1, "merged"), item(2, "in-progress"), item(3), item(4)],
        releases: [{ id: 1, title: "v2.0.0", next: true, items: [] }],
      },
    });
    if (view === undefined) throw new Error("no view");
    return withLoose(view, []);
  }

  it("shows its version, a bar, the share done and done/total on the repo row", () => {
    const html = render([underway()]);
    expect(html).toContain('data-testid="release-pulse-o-app"');
    expect(html).toContain("release-row--pulse");
    expect(html).toMatch(/release-pulse__title" title="v2\.0\.0">v2\.0\.0</);
    expect(html).toMatch(
      /role="progressbar"[^>]*aria-valuenow="25"[^>]*aria-valuetext="1 of 4 done"/,
    );
    // Done fills a quarter, the issue in progress the next quarter.
    expect(html).toContain("inline-size:25%");
    expect(html).toContain(">25%<");
    expect(html).toContain(">1/4<");
    // Screen readers hear it with the row.
    expect(html).toMatch(
      /aria-labelledby="release-o-app-name release-o-app-pulse release-o-app-summary"/,
    );
  });

  it("leaves the bar to the release's own node once the repository is open", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([underway()]);
    expect(html).not.toContain('data-testid="release-pulse-o-app"');
    expect(html).toContain('data-testid="release-progress-o-app-1"');
  });

  it("shows nothing for a repository without a release", () => {
    expect(render([plain()])).not.toContain("release-pulse");
  });

  it("says the share in the person's language", () => {
    setLanguage("de");
    expect(render([underway()])).toMatch(/>25\s%</u);
  });
});

describe("a release completed with the autopilot paused", () => {
  const paused = { version: "v1.3.0", run: "run-1", busy: false };

  it("offers to start the next release where it was active", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([planned()], { pausedOf: () => paused });
    expect(html).toContain('data-testid="release-paused-o-app-1"');
    expect(html).toContain("Autopilot paused after v1.3.0");
    expect(html).toMatch(/data-testid="release-start-o-app-1"[^>]*>.*Start v1\.4\.0/);
    // Not "active" while it waits for the person; the row names the pause instead.
    expect(html).not.toContain('data-testid="release-active-o-app-1"');
    expect(html).toMatch(/aria-labelledby="[^"]*release-o-app-1-paused"/);
    // Once only: not on the repo row, not on the later release.
    expect(html.match(/data-testid="release-paused-/g)).toHaveLength(1);
  });

  it("says when it is switched on again", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([planned()], { pausedOf: () => ({ ...paused, busy: true }) });
    expect(html).toMatch(/data-testid="release-start-o-app-1"[^>]*aria-disabled="true"/);
    expect(html).toContain("Switching on");
  });

  it("starts with every issue on the repo row when no release is worked on", () => {
    const repo: ReleaseRepoView = {
      ...planned(),
      focus: { choice: { kind: "all" }, active: false },
    };
    const html = render([repo], { pausedOf: () => paused });
    expect(html).toContain('data-testid="release-paused-o-app"');
    expect(html).toContain("Start with all issues");
    expect(html.match(/data-testid="release-paused-/g)).toHaveLength(1);
  });

  it("shows nothing while the autopilot runs", () => {
    open(releaseRepoNode("acc/o/app"));
    const html = render([planned()]);
    expect(html).not.toContain("release-paused-");
    expect(html).toContain('data-testid="release-active-o-app-1"');
  });
});

describe("live autopilot activity and per-issue status (#2412)", () => {
  it("marks a paused repository on its row and drops the active pill from its release", () => {
    open(releaseRepoNode("acc/o/app"));
    const pausedRepo = withAutopilot(planned(), "paused");
    const html = render([pausedRepo]);
    expect(html).toContain('data-testid="release-repo-paused-o-app"');
    expect(html).toContain(">paused<");
    expect(html).toMatch(/aria-labelledby="[^"]*release-o-app-autopilot-paused/);
    expect(html).not.toContain('data-testid="release-active-o-app-1"');
  });

  it("renders per-issue live status under the title and in the accessible label", () => {
    open(releaseRepoNode("acc/o/app"), releaseBranchNode("acc/o/app", 1));
    const html = render([planned()], {
      statusOf: (_repo, i) =>
        i.number === 1
          ? { text: "Waiting for triage (up next)", tone: "triage" }
          : { text: "Claude Code running here · for 10 min", tone: "active" },
    });
    expect(html).toContain('data-testid="release-status-o-app-1"');
    expect(html).toContain("release-row__status--triage");
    expect(html).toContain("Waiting for triage (up next)");
    expect(html).toContain('data-testid="release-status-o-app-2"');
    expect(html).toContain("release-row__status--active");
    expect(html).toContain("Claude Code running here · for 10 min");
    expect(html).toMatch(/aria-label="[^"]*Waiting for triage \(up next\)/);
  });

  it("renders the background activity strip with machines, items and navigation links", () => {
    const html = renderToStaticMarkup(
      createElement(ReleaseActivityBar, {
        background: {
          headline: "Workers: 2 of 4 · 2 free",
          tone: "active",
          machines: [
            { name: "macstudio", text: "macstudio: 1/2", tone: "muted" },
            { name: "hpbox", text: "hpbox: offline", tone: "waiting" },
          ],
          items: [
            { id: "workers-active", text: "Active: whispaste #2288", tone: "active" },
            { id: "workers-winding-down", text: "Finishing: gitoodo #2412 (hpbox)", tone: "muted" },
          ],
          needsStatus: true,
        },
        onSessions: () => undefined,
        onStatus: () => undefined,
      }),
    );
    expect(html).toContain('data-testid="release-activity"');
    expect(html).toContain("Workers: 2 of 4 · 2 free");
    expect(html).toContain("macstudio: 1/2");
    expect(html).toContain("hpbox: offline");
    expect(html).toContain('data-testid="release-activity-item-workers-active"');
    expect(html).toContain("Active: whispaste #2288");
    expect(html).toContain("Finishing: gitoodo #2412 (hpbox)");
    expect(html).toContain('data-testid="release-activity-sessions"');
    expect(html).toContain('data-testid="release-activity-status"');

    const calm = renderToStaticMarkup(
      createElement(ReleaseActivityBar, {
        background: {
          headline: "Workers: 1 of 4 · 3 free",
          tone: "active",
          machines: [],
          items: [],
          needsStatus: false,
        },
        onSessions: () => undefined,
        onStatus: () => undefined,
      }),
    );
    expect(calm).toContain('data-testid="release-activity-sessions"');
    expect(calm).not.toContain('data-testid="release-activity-status"');
  });
});
