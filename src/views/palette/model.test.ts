import { describe, expect, it } from "vitest";
import { repoKey, type RepoInfo } from "../../core/repoGroups";
import type { RepoState } from "../../core/api";
import type { IssueRow, PullStatus, QuestionEntry, SnapshotEvent } from "../../core/types";
import {
  GROUP_LIMIT,
  flatHits,
  paletteEntries,
  paletteIndex,
  searchPalette,
  stepActive,
  type PaletteData,
  type PaletteEntry,
  type PaletteText,
} from "./model";

const TEXT: PaletteText = {
  session: (number, title) => `Session #${String(number)}${title === "" ? "" : ` · ${title}`}`,
  issue: "Issue",
  pull: "PR",
  question: "Asked of me",
  newTask: (repo) => `New task in ${repo}`,
  pause: (repo) => `Pause the autopilot for ${repo}`,
  resume: (repo) => `Resume the autopilot for ${repo}`,
  autopilotWords: "autopilot",
  view: (tab) => `View ${tab}`,
  openSettings: "Open settings",
  shortcuts: "Show keyboard shortcuts",
  appAction: "Gitoodo app",
};

function repo(account: string, fullName: string, state: RepoState = "active"): RepoInfo {
  const [owner = "", name = ""] = fullName.split("/");
  return {
    key: repoKey(account, fullName),
    account,
    forge: "forge.example.org",
    kind: "gitea",
    owner,
    name,
    fullName,
    state,
    activity: null,
  };
}

function issue(number: number, title: string, labels: string[] = []): IssueRow {
  return {
    number,
    title,
    html_url: `https://forge.example.org/x/${String(number)}`,
    status: { status: "open", source: "derived" },
    stale: false,
    last_movement: "2026-11-01T00:00:00Z",
    labels,
  };
}

function pull(number: number, title: string): PullStatus {
  return {
    number,
    title,
    html_url: `https://forge.example.org/p/${String(number)}`,
    linked_issues: [],
    checks: "success",
    mergeable: "yes",
  };
}

function question(repoName: string, number: number, title: string): QuestionEntry {
  return {
    repo: repoName,
    number,
    title,
    url: "",
    last_commenter: "maintainer",
    waiting_since: "2026-11-01T00:00:00Z",
    blocks: [],
    kind: "issue",
    body: "",
    comments: [],
  };
}

function snapshot(
  account: string,
  rows: SnapshotEvent["dashboard"],
  questions: QuestionEntry[] = [],
): SnapshotEvent {
  return {
    account,
    questions,
    dashboard: rows,
    error: null,
    repos: rows.map((row) => row.full_name),
    synced: true,
  };
}

const BASE: PaletteData = {
  repos: [
    repo("acc", "team/web"),
    repo("acc", "team/api", "paused"),
    repo("acc", "team/docs", "observed"),
  ],
  accountLabels: new Map([["acc", "Work"]]),
  snapshots: [
    snapshot(
      "acc",
      [
        {
          full_name: "team/web",
          counts: [],
          pulls: [pull(14, "Faster start page")],
          issues: [issue(12, "Login fails on Safari", ["bug"])],
        },
      ],
      [question("team/web", 9, "Which colour for the logo?")],
    ),
  ],
  readModel: [
    {
      account_id: "acc",
      full_name: "team/api",
      state: "paused",
      issues: [
        {
          number: 3,
          title: "Rate limit headers",
          html_url: "",
          labels: [],
          readiness: "ready",
          dependencies: [],
          cycle: false,
          score: 0,
        },
      ],
    },
  ],
  running: ["acc/team/web#12"],
  orchestrator: true,
};

function ids(entries: readonly PaletteEntry[]): string[] {
  return entries.map((entry) => entry.id);
}

describe("palette entries (#1570)", () => {
  const entries = paletteEntries(BASE, TEXT);

  it("lists repositories, sessions, issues and pull requests, questions and actions", () => {
    expect(ids(entries.filter((e) => e.group === "repos"))).toEqual([
      "repo-acc/team/web",
      "repo-acc/team/api",
      "repo-acc/team/docs",
    ]);
    const session = entries.find((e) => e.group === "sessions");
    expect(session?.label).toBe("Session #12 · Login fails on Safari");
    expect(session?.target).toEqual({ kind: "session", key: "acc/team/web", number: 12 });
    expect(ids(entries.filter((e) => e.group === "items"))).toEqual([
      "item-acc/team/web#12",
      "item-acc/team/web#14",
      "item-acc/team/api#3",
    ]);
    expect(entries.find((e) => e.id === "item-acc/team/web#14")?.detail).toBe("team/web · PR");
    expect(entries.find((e) => e.group === "questions")?.target).toEqual({
      kind: "question",
      account: "acc",
      repo: "team/web",
      number: 9,
    });
  });

  it("offers pausing an active repository and resuming a paused one, never adopting one", () => {
    const autopilot = entries.filter((e) => e.target.kind === "autopilot");
    expect(autopilot.map((e) => e.label)).toEqual([
      "Pause the autopilot for team/web",
      "Resume the autopilot for team/api",
    ]);
    // Direct mode has no autopilot, and no chat view.
    const direct = paletteEntries({ ...BASE, orchestrator: false }, TEXT);
    expect(direct.some((e) => e.target.kind === "autopilot")).toBe(false);
    expect(direct.some((e) => e.id === "view-chat")).toBe(false);
    expect(entries.some((e) => e.id === "view-chat")).toBe(true);
  });

  it("offers a new task in every repository", () => {
    expect(entries.filter((e) => e.target.kind === "newTask")).toHaveLength(3);
  });
});

describe("palette search (#1570)", () => {
  const index = paletteIndex(paletteEntries(BASE, TEXT));

  it("lists sessions, questions and the app's actions while the field is empty", () => {
    const groups = searchPalette(index, "").map((s) => s.group);
    expect(groups).toEqual(["sessions", "questions", "actions"]);
    const actions = searchPalette(index, "").find((s) => s.group === "actions");
    expect(actions?.hits.every((hit) => hit.target.kind !== "newTask")).toBe(true);
  });

  it("groups the hits in a fixed order, every word must match", () => {
    const sections = searchPalette(index, "web");
    expect(sections.map((s) => s.group)).toEqual([
      "repos",
      "sessions",
      "items",
      "questions",
      "actions",
    ]);
    expect(ids(searchPalette(index, "safari login").flatMap((s) => s.hits))).toEqual([
      "session-acc/team/web#12",
      "item-acc/team/web#12",
    ]);
    expect(searchPalette(index, "nothing like this")).toEqual([]);
  });

  it("finds an issue by its number and its labels, ignoring case and accents", () => {
    expect(ids(searchPalette(index, "#14").flatMap((s) => s.hits))).toEqual([
      "item-acc/team/web#14",
    ]);
    expect(ids(searchPalette(index, "BUG").flatMap((s) => s.hits))).toContain(
      "item-acc/team/web#12",
    );
    expect(ids(searchPalette(index, "colóur").flatMap((s) => s.hits))).toEqual([
      "question-acc/team/web#9",
    ]);
  });

  it("puts label prefixes first within a group", () => {
    const actions = searchPalette(index, "pause").find((s) => s.group === "actions");
    expect(actions?.hits[0]?.id).toBe("autopilot-acc/team/web");
  });

  it("adds the settings hits it is given as their own group", () => {
    const setting: PaletteEntry = {
      id: "setting-theme",
      group: "settings",
      label: "Appearance",
      detail: "General",
      target: { kind: "settings", page: "entry:theme" },
    };
    const sections = searchPalette(index, "appear", [setting]);
    expect(sections.map((s) => s.group)).toEqual(["settings"]);
    // Not while the field is empty.
    expect(searchPalette(index, "", [setting]).some((s) => s.group === "settings")).toBe(false);
  });

  it("caps each group and says how many more there are", () => {
    const many = paletteIndex(
      paletteEntries(
        { ...BASE, repos: Array.from({ length: 20 }, (_, i) => repo("acc", `team/r${String(i)}`)) },
        TEXT,
      ),
    );
    const repos = searchPalette(many, "team/r").find((s) => s.group === "repos");
    expect(repos?.hits).toHaveLength(GROUP_LIMIT);
    expect(repos?.more).toBe(20 - GROUP_LIMIT);
  });

  it("walks the options with the arrow keys, wrapping at both ends", () => {
    expect(stepActive(-1, 3, "ArrowDown")).toBe(0);
    expect(stepActive(2, 3, "ArrowDown")).toBe(0);
    expect(stepActive(0, 3, "ArrowUp")).toBe(2);
    expect(stepActive(0, 20, "PageDown")).toBe(GROUP_LIMIT);
    expect(stepActive(19, 20, "PageDown")).toBe(19);
    expect(stepActive(3, 20, "PageUp")).toBe(0);
    expect(stepActive(0, 0, "ArrowDown")).toBe(-1);
    expect(flatHits(searchPalette(index, "web")).length).toBeGreaterThan(3);
  });
});

describe("palette speed (#1570)", () => {
  it("answers in under 50 ms with 50 repositories and 24 sessions", () => {
    const repos = Array.from({ length: 50 }, (_, i) =>
      repo("acc", `team${String(i % 7)}/repo-${String(i)}`),
    );
    const rows = repos.map((r, i) => ({
      full_name: r.fullName,
      counts: [],
      pulls: Array.from({ length: 10 }, (_, n) => pull(500 + n, `Pull ${String(n)} of ${r.name}`)),
      issues: Array.from({ length: 40 }, (_, n) =>
        issue(n + 1, `Issue ${String(n)} about área ${String(i)}`, ["bug", "priority:p2"]),
      ),
    }));
    const questions = repos.flatMap((r) => [question(r.fullName, 1, `Question in ${r.name}`)]);
    const running = repos.slice(0, 24).map((r) => `${r.key}#1`);
    const data: PaletteData = {
      ...BASE,
      repos,
      snapshots: [snapshot("acc", rows, questions)],
      readModel: [],
      running,
    };
    const index = paletteIndex(paletteEntries(data, TEXT));
    expect(index.entries.length).toBeGreaterThan(2500);
    expect(searchPalette(index, "").find((s) => s.group === "sessions")?.more).toBe(
      24 - GROUP_LIMIT,
    );
    // Every keystroke of a typical query, as typing it would ask.
    const query = "repo-4 issue 3 area";
    const start = performance.now();
    for (let end = 1; end <= query.length; end++) searchPalette(index, query.slice(0, end));
    const perKey = (performance.now() - start) / query.length;
    expect(perKey).toBeLessThan(50);
  });
});
