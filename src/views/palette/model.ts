// Jump palette (#1570): one field over repositories, running sessions, issues and pull requests,
// the questions for the person, the settings and quick actions. The entries come from what the
// app already holds (snapshots, the orchestrator's read model, the workers it saw), so typing
// asks no forge. Pure, so the tests need no DOM; texts come in through `PaletteText`.

import type { RepoState } from "../../core/api";
import { repoKey, type RepoInfo } from "../../core/repoGroups";
import type { RepoModel, SnapshotEvent } from "../../core/types";
import type { RepoSection } from "../settings/structure";
import type { TabView } from "../../state/router";

/** The groups of hits, in the order the palette lists them. */
const PALETTE_GROUPS = ["repos", "sessions", "items", "questions", "settings", "actions"] as const;

export type PaletteGroup = (typeof PALETTE_GROUPS)[number];

/** Most hits one group lists; more words narrow it. */
export const GROUP_LIMIT = 6;

/** What choosing a hit does. */
export type PaletteTarget =
  | { readonly kind: "repo"; readonly key: string }
  /** A worker's session on the issue, opened large on its repository's page. */
  | { readonly kind: "session"; readonly key: string; readonly number: number }
  /** An issue or pull request in its sheet on its repository's page. */
  | { readonly kind: "item"; readonly key: string; readonly number: number }
  /** A question for the person, in its detail. */
  | {
      readonly kind: "question";
      readonly account: string;
      readonly repo: string;
      readonly number: number;
    }
  /** A settings page id (`entryLink`). */
  | { readonly kind: "settings"; readonly page: `entry:${string}` }
  | {
      readonly kind: "repoSettings";
      readonly account: string;
      readonly repo: string;
      readonly section: RepoSection;
    }
  | { readonly kind: "support" }
  | { readonly kind: "newTask"; readonly key: string }
  /** Pauses an active repository or lets a paused one work again. */
  | {
      readonly kind: "autopilot";
      readonly account: string;
      readonly repo: string;
      readonly state: RepoState;
    }
  | { readonly kind: "view"; readonly tab: TabView }
  | { readonly kind: "openSettings" }
  | { readonly kind: "shortcuts" };

export interface PaletteEntry {
  /** Unique among all entries; the option's id and test id part. */
  readonly id: string;
  readonly group: PaletteGroup;
  readonly label: string;
  /** Where it is or what it is: the second line of the hit. */
  readonly detail: string;
  /** Further words that find it. */
  readonly keywords?: string;
  readonly target: PaletteTarget;
  /** Listed while the field is still empty: what is most likely wanted next. */
  readonly idle?: boolean;
}

/** The texts the entries need, in the shown language. */
export interface PaletteText {
  readonly session: (number: number, title: string) => string;
  readonly issue: string;
  readonly pull: string;
  readonly question: string;
  readonly newTask: (repo: string) => string;
  readonly pause: (repo: string) => string;
  readonly resume: (repo: string) => string;
  /** Words that find the autopilot actions beyond their label. */
  readonly autopilotWords: string;
  readonly view: (tab: TabView) => string;
  readonly openSettings: string;
  readonly shortcuts: string;
  /** Second line of the global actions. */
  readonly appAction: string;
}

/** What the entries are built from: the read state the views share. */
export interface PaletteData {
  readonly repos: readonly RepoInfo[];
  /** Account id → the label the person gave it. */
  readonly accountLabels: ReadonlyMap<string, string>;
  readonly snapshots: readonly SnapshotEvent[];
  readonly readModel: readonly RepoModel[];
  /** Issue keys (`account/owner/name#n`) a worker works on right now. */
  readonly running: Iterable<string>;
  /** Orchestrator mode: the chat view and the autopilot actions exist. */
  readonly orchestrator: boolean;
}

/** The issue key `account/owner/name#n` → repo key and number; `null` for anything else. */
function splitKey(key: string): { readonly repo: string; readonly number: number } | null {
  const hash = key.lastIndexOf("#");
  if (hash <= 0) return null;
  const number = Number(key.slice(hash + 1));
  return Number.isInteger(number) && number > 0 ? { repo: key.slice(0, hash), number } : null;
}

const TABS: readonly TabView[] = ["home", "dashboard", "questions", "chat"];

/** Every entry the palette can find, in a stable order. */
export function paletteEntries(data: PaletteData, text: PaletteText): PaletteEntry[] {
  const byKey = new Map(data.repos.map((repo) => [repo.key, repo]));
  const nameOf = (key: string) => byKey.get(key)?.fullName ?? key;
  const repos: PaletteEntry[] = [];
  const actions: PaletteEntry[] = [];
  for (const repo of data.repos) {
    const where = data.accountLabels.get(repo.account) ?? repo.forge;
    repos.push({
      id: `repo-${repo.key}`,
      group: "repos",
      label: repo.fullName,
      detail: where,
      keywords: `${repo.forge} ${repo.account}`,
      target: { kind: "repo", key: repo.key },
    });
    actions.push({
      id: `new-${repo.key}`,
      group: "actions",
      label: text.newTask(repo.fullName),
      detail: where,
      target: { kind: "newTask", key: repo.key },
    });
    if (data.orchestrator && (repo.state === "active" || repo.state === "paused")) {
      actions.push({
        id: `autopilot-${repo.key}`,
        group: "actions",
        label: repo.state === "active" ? text.pause(repo.fullName) : text.resume(repo.fullName),
        detail: where,
        keywords: text.autopilotWords,
        target: {
          kind: "autopilot",
          account: repo.account,
          repo: repo.fullName,
          state: repo.state,
        },
      });
    }
  }

  // Issues and pull requests: the dashboard rows of the snapshots, then what only the read model
  // knows (an orchestrated repo without dashboard rows yet). One entry per issue or pull request.
  const items: PaletteEntry[] = [];
  const titles = new Map<string, string>();
  const seen = new Set<string>();
  const addItem = (
    key: string,
    number: number,
    title: string,
    pull: boolean,
    labels: readonly string[] | undefined,
  ) => {
    const id = `${key}#${String(number)}`;
    if (seen.has(id)) return;
    seen.add(id);
    titles.set(id, title);
    items.push({
      id: `item-${id}`,
      group: "items",
      label: `#${String(number)} ${title}`,
      detail: `${nameOf(key)} · ${pull ? text.pull : text.issue}`,
      ...(labels !== undefined && labels.length > 0 ? { keywords: labels.join(" ") } : {}),
      target: { kind: "item", key, number },
    });
  };
  for (const snap of data.snapshots) {
    for (const row of snap.dashboard) {
      const key = repoKey(snap.account, row.full_name);
      for (const issue of row.issues ?? []) {
        addItem(key, issue.number, issue.title, false, issue.labels);
      }
      for (const pull of row.pulls) addItem(key, pull.number, pull.title, true, pull.labels);
    }
  }
  for (const repo of data.readModel) {
    const key = repoKey(repo.account_id, repo.full_name);
    for (const issue of repo.issues) {
      addItem(key, issue.number, issue.title, false, issue.labels);
    }
  }

  const sessions: PaletteEntry[] = [];
  for (const issueKey of data.running) {
    const split = splitKey(issueKey);
    if (split === null) continue;
    const title = titles.get(issueKey) ?? "";
    sessions.push({
      id: `session-${issueKey}`,
      group: "sessions",
      label: text.session(split.number, title),
      detail: nameOf(split.repo),
      keywords: `#${String(split.number)}`,
      target: { kind: "session", key: split.repo, number: split.number },
      idle: true,
    });
  }

  const questions: PaletteEntry[] = [];
  for (const snap of data.snapshots) {
    for (const question of snap.questions) {
      questions.push({
        id: `question-${snap.account}/${question.repo}#${String(question.number)}`,
        group: "questions",
        label: question.title,
        detail: `${question.repo} #${String(question.number)}`,
        keywords: text.question,
        target: {
          kind: "question",
          account: snap.account,
          repo: question.repo,
          number: question.number,
        },
        idle: true,
      });
    }
  }

  const app: PaletteEntry[] = [
    ...TABS.filter((tab) => tab !== "chat" || data.orchestrator).map((tab): PaletteEntry => ({
      id: `view-${tab}`,
      group: "actions",
      label: text.view(tab),
      detail: text.appAction,
      target: { kind: "view", tab },
      idle: true,
    })),
    {
      id: "open-settings",
      group: "actions",
      label: text.openSettings,
      detail: text.appAction,
      target: { kind: "openSettings" },
      idle: true,
    },
    {
      id: "shortcuts",
      group: "actions",
      label: text.shortcuts,
      detail: text.appAction,
      target: { kind: "shortcuts" },
      idle: true,
    },
  ];

  return [...repos, ...sessions, ...items, ...questions, ...app, ...actions];
}

/** Lower case without diacritics, as the settings search folds (`structure.ts`). */
function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase();
}

function wordsOf(query: string): string[] {
  return fold(query)
    .split(/\s+/u)
    .filter((word) => word.length > 0);
}

interface Indexed {
  readonly entry: PaletteEntry;
  readonly label: string;
  readonly labelWords: readonly string[];
  readonly haystack: string;
}

/** The entries with their folded texts, built once per open, so a keystroke only compares. */
export interface PaletteIndex {
  readonly entries: readonly Indexed[];
}

export function paletteIndex(entries: readonly PaletteEntry[]): PaletteIndex {
  return {
    entries: entries.map((entry) => {
      const label = fold(entry.label);
      return {
        entry,
        label,
        labelWords: label.split(/[\s\-–/&·#:]+/u).filter((part) => part.length > 0),
        haystack: `${label} ${fold(entry.detail)} ${fold(entry.keywords ?? "")}`,
      };
    }),
  };
}

/** Rank: 0 label starts with the first word, 1 a label word does, 2 anywhere else; null: no hit. */
function rank(item: Indexed, words: readonly string[]): number | null {
  for (const word of words) if (!item.haystack.includes(word)) return null;
  const first = words[0] ?? "";
  if (item.label.startsWith(first)) return 0;
  if (item.labelWords.some((part) => part.startsWith(first))) return 1;
  return 2;
}

export interface PaletteSection {
  readonly group: PaletteGroup;
  readonly hits: readonly PaletteEntry[];
  /** Hits beyond `GROUP_LIMIT` the group leaves out. */
  readonly more: number;
}

/**
 * The hits for `query`, grouped in `PALETTE_GROUPS` order, best first within a group and at most
 * `GROUP_LIMIT` each. Every word of the query must occur. An empty query lists the idle entries.
 * `settings` are the settings hits (`findSettings`), already ranked by the settings search.
 */
export function searchPalette(
  index: PaletteIndex,
  query: string,
  settings: readonly PaletteEntry[] = [],
): PaletteSection[] {
  const words = wordsOf(query);
  const found = new Map<PaletteGroup, { entry: PaletteEntry; rank: number; at: number }[]>();
  index.entries.forEach((item, at) => {
    const hit = words.length === 0 ? (item.entry.idle === true ? 0 : null) : rank(item, words);
    if (hit === null) return;
    const list = found.get(item.entry.group);
    const row = { entry: item.entry, rank: hit, at };
    if (list === undefined) found.set(item.entry.group, [row]);
    else list.push(row);
  });
  if (words.length > 0 && settings.length > 0) {
    found.set(
      "settings",
      settings.map((entry, at) => ({ entry, rank: 0, at })),
    );
  }
  return PALETTE_GROUPS.flatMap((group) => {
    const list = found.get(group);
    if (list === undefined || list.length === 0) return [];
    list.sort((a, b) => a.rank - b.rank || a.at - b.at);
    return [
      {
        group,
        hits: list.slice(0, GROUP_LIMIT).map((row) => row.entry),
        more: Math.max(0, list.length - GROUP_LIMIT),
      },
    ];
  });
}

/** The hits in list order: the arrow keys walk through them across the groups. */
export function flatHits(sections: readonly PaletteSection[]): PaletteEntry[] {
  return sections.flatMap((section) => section.hits);
}

/** The option the arrow keys reach from `at` (`-1`: none yet), wrapping at both ends. */
export function stepActive(at: number, count: number, key: string): number {
  if (count === 0) return -1;
  switch (key) {
    case "ArrowDown":
      return at < 0 || at >= count - 1 ? 0 : at + 1;
    case "ArrowUp":
      return at <= 0 ? count - 1 : at - 1;
    case "PageDown":
      return Math.min(count - 1, Math.max(0, at) + GROUP_LIMIT);
    case "PageUp":
      return Math.max(0, at - GROUP_LIMIT);
    default:
      return at;
  }
}
