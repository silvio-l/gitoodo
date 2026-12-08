// Typed triggers of the orchestrator chat composer (#432): `/` commands, `#` issues and pull
// requests, `@` repositories and files. Pure logic: where a trigger sits in the draft, which
// suggestions match, and how references are expanded into unambiguous text before sending.
// Data comes only from what the app already holds (snapshots, hosts, cached file lists).

import { WAITING_PROMPT } from "../../core/builtinPrompts";
import type { IssueState, SnapshotEvent } from "../../core/types";

/** One open issue or pull request as the suggestions show it. */
export interface ItemInfo {
  readonly number: number;
  readonly title: string;
  readonly kind: "issue" | "pull";
  /** The issue's status, `open` for a pull request. */
  readonly state: IssueState;
}

export interface RepoInfo {
  readonly account: string;
  /** `owner/name`. */
  readonly fullName: string;
  readonly items: readonly ItemInfo[];
}

/** Files of one working copy: absolute `root` (empty without a clone) and tracked paths. */
export interface RepoFileList {
  readonly root: string;
  readonly files: readonly string[];
}

/** A command the chat agent itself offers (its own slash commands or skills), when known. */
export interface AgentCommand {
  readonly name: string;
  readonly description: string;
}

/** What the argument of a Gitoodo command suggests. */
export type ArgKind = "target" | "milestone" | "repo" | "scope";

/** Group a Gitoodo command is listed under: look at things, steer them, or the chat itself. */
export type CommandSection = "overview" | "control" | "chat";

export interface CommandSpec {
  readonly name: string;
  readonly arg: ArgKind | null;
  /** Runs in the app instead of being sent. */
  readonly local: boolean;
  readonly section: CommandSection;
}

/** Gitoodo's own commands, in the order the list shows them (sections stay together). */
export const COMMANDS: readonly CommandSpec[] = [
  { name: "status", arg: "target", local: false, section: "overview" },
  { name: "doctor", arg: null, local: true, section: "overview" },
  { name: "questions", arg: "repo", local: false, section: "overview" },
  { name: "release", arg: "milestone", local: false, section: "overview" },
  { name: "pause", arg: "repo", local: false, section: "control" },
  { name: "resume", arg: "repo", local: false, section: "control" },
  { name: "context", arg: "scope", local: true, section: "chat" },
  { name: "model", arg: null, local: false, section: "chat" },
  { name: "help", arg: null, local: true, section: "chat" },
];

/** The section of Gitoodo command `name`; `null` for an agent's own command. */
export function commandSection(name: string): CommandSection | null {
  return COMMANDS.find((c) => c.name === name)?.section ?? null;
}

/** The argument of `/context` that widens the chat back to every repository. */
export const SCOPE_ALL_ARG = "all";

/** Most suggestions one list shows; typing narrows it further. */
const MAX_SUGGESTIONS = 50;

export type Trigger =
  | {
      readonly kind: "command";
      readonly start: number;
      readonly end: number;
      readonly query: string;
    }
  | {
      readonly kind: "argument";
      readonly start: number;
      readonly end: number;
      readonly command: string;
      readonly query: string;
    }
  | {
      readonly kind: "issue";
      readonly start: number;
      readonly end: number;
      /** Typed repository qualifier (`repo#…`), `null` for a bare `#…`. */
      readonly repo: string | null;
      readonly query: string;
    }
  | {
      readonly kind: "mention";
      readonly start: number;
      readonly end: number;
      readonly query: string;
    };

const SPACE = /\s/;
const REPO_QUALIFIED = /^([\w.-]+(?:\/[\w.-]+)?)#(\S*)$/;

/** End of the token that continues at `caret` (up to the next whitespace). */
function tokenEnd(text: string, caret: number): number {
  let end = caret;
  while (end < text.length && !SPACE.test(text.charAt(end))) end += 1;
  return end;
}

/** The trigger the caret is in, or `null`. */
export function parseTrigger(text: string, caret: number): Trigger | null {
  const before = text.slice(0, caret);
  const lineStart = before.lastIndexOf("\n") + 1;
  const line = before.slice(lineStart);
  const end = tokenEnd(text, caret);

  const arg = /^(\s*)\/([a-z]+)[ \t]+(\S*)$/.exec(line);
  if (arg !== null) {
    const [, , command = "", query = ""] = arg;
    if (COMMANDS.some((c) => c.name === command && c.arg !== null)) {
      return { kind: "argument", start: caret - query.length, end, command, query };
    }
    return null;
  }
  const cmd = /^(\s*)\/(\S*)$/.exec(line);
  if (cmd !== null) {
    const [, indent = "", query = ""] = cmd;
    return { kind: "command", start: lineStart + indent.length, end, query };
  }

  let tokenStart = caret;
  while (tokenStart > 0 && !SPACE.test(text.charAt(tokenStart - 1))) tokenStart -= 1;
  const token = text.slice(tokenStart, caret);
  if (token.startsWith("#")) {
    return { kind: "issue", start: tokenStart, end, repo: null, query: token.slice(1) };
  }
  if (token.startsWith("@")) {
    return { kind: "mention", start: tokenStart, end, query: token.slice(1) };
  }
  const qualified = REPO_QUALIFIED.exec(token);
  if (qualified !== null) {
    const [, repo = "", query = ""] = qualified;
    return { kind: "issue", start: tokenStart, end, repo, query };
  }
  return null;
}

/** Repositories with their open issues and pull requests from the sync snapshots. */
export function reposFromSnapshots(snapshots: readonly SnapshotEvent[]): readonly RepoInfo[] {
  const seen = new Map<string, RepoInfo>();
  for (const snapshot of snapshots) {
    for (const row of snapshot.dashboard) {
      const items: ItemInfo[] = [
        ...(row.issues ?? []).map((i) => ({
          number: i.number,
          title: i.title,
          kind: "issue" as const,
          state: i.status.status,
        })),
        ...row.pulls.map((p) => ({
          number: p.number,
          title: p.title,
          kind: "pull" as const,
          state: "open" as const,
        })),
      ].sort((a, b) => b.number - a.number);
      seen.set(`${snapshot.account}\n${row.full_name}`, {
        account: snapshot.account,
        fullName: row.full_name,
        items,
      });
    }
    for (const name of snapshot.repos ?? []) {
      const key = `${snapshot.account}\n${name}`;
      if (!seen.has(key)) seen.set(key, { account: snapshot.account, fullName: name, items: [] });
    }
  }
  return [...seen.values()].sort((a, b) => a.fullName.localeCompare(b.fullName));
}

function shortName(fullName: string): string {
  return fullName.slice(fullName.lastIndexOf("/") + 1);
}

/** How a repository is written in the draft: its name, or `owner/name` when that is ambiguous. */
export function repoLabel(repo: RepoInfo, repos: readonly RepoInfo[]): string {
  const name = shortName(repo.fullName).toLowerCase();
  const twins = new Set(
    repos.filter((r) => shortName(r.fullName).toLowerCase() === name).map((r) => r.fullName),
  );
  return twins.size > 1 ? repo.fullName : shortName(repo.fullName);
}

/** The repository `name` (full or unambiguous short name) means, or `null`. */
export function findRepo(name: string, repos: readonly RepoInfo[]): RepoInfo | null {
  const wanted = name.toLowerCase();
  const full = repos.find((r) => r.fullName.toLowerCase() === wanted);
  if (full !== undefined) return full;
  const short = repos.filter((r) => shortName(r.fullName).toLowerCase() === wanted);
  const names = new Set(short.map((r) => r.fullName));
  return names.size === 1 ? (short[0] ?? null) : null;
}

/** Most candidates a notice about an unknown or ambiguous repository names. */
const MAX_CANDIDATES = 3;

/** Edit distance between `a` and `b` (insertions, deletions, substitutions). */
function editDistance(a: string, b: string): number {
  let prev = Array.from({ length: b.length + 1 }, (_, j) => j);
  for (let i = 1; i <= a.length; i += 1) {
    const row = [i];
    for (let j = 1; j <= b.length; j += 1) {
      const cost = a.charAt(i - 1) === b.charAt(j - 1) ? 0 : 1;
      row.push(Math.min((prev[j] ?? 0) + 1, (row[j - 1] ?? 0) + 1, (prev[j - 1] ?? 0) + cost));
    }
    prev = row;
  }
  return prev[b.length] ?? 0;
}

/** What a typed repository name resolves to: one repository, several, or none (with near names). */
export type RepoLookup =
  | { readonly kind: "found"; readonly repo: RepoInfo }
  /** The short name exists under several owners; `candidates` are their full names. */
  | { readonly kind: "ambiguous"; readonly candidates: readonly string[] }
  /** No repository has that name; `candidates` are the closest full names, best first. */
  | { readonly kind: "unknown"; readonly candidates: readonly string[] };

/** Resolves `name` like [`findRepo`] and says why it fails, naming up to three candidates. */
export function lookupRepo(name: string, repos: readonly RepoInfo[]): RepoLookup {
  const repo = findRepo(name, repos);
  if (repo !== null) return { kind: "found", repo };
  const wanted = name.toLowerCase();
  const names = [...new Set(repos.map((r) => r.fullName))];
  const twins = names.filter((n) => shortName(n).toLowerCase() === wanted);
  if (twins.length > 1) {
    return { kind: "ambiguous", candidates: [...twins].sort((a, b) => a.localeCompare(b)) };
  }
  // A candidate contains the typed text or is a few typos away from its short or full name.
  const limit = Math.max(1, Math.floor(wanted.length / 3));
  const scored = names
    .map((n) => {
      const full = n.toLowerCase();
      const short = shortName(full);
      const contains =
        (wanted.length >= 3 && full.includes(wanted)) ||
        (short.length >= 3 && wanted.includes(short));
      const distance = Math.min(editDistance(wanted, short), editDistance(wanted, full));
      return { name: n, score: contains ? 0 : distance };
    })
    .filter((c) => c.score <= limit)
    .sort((a, b) => a.score - b.score || a.name.localeCompare(b.name));
  return { kind: "unknown", candidates: scored.slice(0, MAX_CANDIDATES).map((c) => c.name) };
}

/** Every word of `query` occurs in one of `fields` (case-insensitive); an empty query matches. */
function matchesWords(query: string, ...fields: readonly string[]): boolean {
  const hay = fields.join(" ").toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter((w) => w !== "")
    .every((w) => hay.includes(w));
}

/** An item matches by number prefix (`12` finds #12, #120) or by the words of its title. */
export function matchesItem(query: string, item: ItemInfo): boolean {
  const q = query.trim();
  if (/^\d+$/.test(q)) return String(item.number).startsWith(q);
  return matchesWords(q, item.title);
}

export type Suggestion =
  | {
      readonly type: "command";
      readonly id: string;
      readonly group: "gitoodo" | "agent";
      readonly name: string;
      /** Shown as the description of an agent command; Gitoodo commands are translated. */
      readonly description: string;
      readonly insert: string;
      readonly reopen: boolean;
    }
  | {
      readonly type: "argument";
      readonly id: string;
      readonly value: string;
      readonly detail: "repo" | "host" | "milestone" | "all";
      readonly insert: string;
      readonly reopen: false;
    }
  | {
      readonly type: "repo";
      readonly id: string;
      readonly repo: RepoInfo;
      readonly label: string;
      readonly insert: string;
      readonly reopen: true;
    }
  | {
      readonly type: "item";
      readonly id: string;
      readonly repo: RepoInfo;
      readonly item: ItemInfo;
      readonly insert: string;
      readonly reopen: false;
    }
  | {
      readonly type: "file";
      readonly id: string;
      readonly repo: RepoInfo;
      readonly path: string;
      readonly insert: string;
      readonly reopen: false;
    };

export interface SuggestContext {
  readonly repos: readonly RepoInfo[];
  /** Full name of the repository the chat is focused on, if any. */
  readonly focus: string | null;
  readonly hosts: readonly string[];
  readonly milestones: readonly string[];
  readonly agentCommands: readonly AgentCommand[];
  /** Cached working-copy files per full name; a missing entry is not loaded yet. */
  readonly files: Readonly<Record<string, RepoFileList>>;
}

function focusRepo(ctx: SuggestContext): RepoInfo | null {
  if (ctx.focus === null) return null;
  return ctx.repos.find((r) => r.fullName === ctx.focus) ?? null;
}

function commandSuggestions(query: string, ctx: SuggestContext): Suggestion[] {
  const q = query.toLowerCase();
  const own: Suggestion[] = COMMANDS.filter((c) => c.name.startsWith(q)).map((c) => ({
    type: "command",
    id: `command-${c.name}`,
    group: "gitoodo",
    name: c.name,
    description: "",
    insert: c.arg === null ? `/${c.name}` : `/${c.name} `,
    reopen: c.arg !== null,
  }));
  const agent: Suggestion[] = ctx.agentCommands
    .filter((c) => c.name.toLowerCase().includes(q))
    .map((c) => ({
      type: "command",
      id: `agent-${c.name}`,
      group: "agent",
      name: c.name,
      description: c.description,
      insert: `/${c.name} `,
      reopen: false,
    }));
  return [...own, ...agent];
}

function repoArgs(ctx: SuggestContext, query: string): Suggestion[] {
  return ctx.repos
    .map((r) => repoLabel(r, ctx.repos))
    .filter((label) => matchesWords(query, label))
    .map((label) => ({
      type: "argument",
      id: `arg-repo-${label}`,
      value: label,
      detail: "repo",
      insert: `${label} `,
      reopen: false,
    }));
}

function argumentSuggestions(command: string, query: string, ctx: SuggestContext): Suggestion[] {
  const spec = COMMANDS.find((c) => c.name === command);
  switch (spec?.arg) {
    case "target":
      return [
        ...repoArgs(ctx, query),
        ...ctx.hosts
          .filter((h) => matchesWords(query, h))
          .map((h): Suggestion => ({
            type: "argument",
            id: `arg-host-${h}`,
            value: h,
            detail: "host",
            insert: `${h} `,
            reopen: false,
          })),
      ];
    case "milestone":
      return ctx.milestones
        .filter((m) => matchesWords(query, m))
        .map((m) => ({
          type: "argument",
          id: `arg-milestone-${m}`,
          value: m,
          detail: "milestone",
          insert: `${m} `,
          reopen: false,
        }));
    case "repo":
      return repoArgs(ctx, query);
    case "scope":
      return [
        ...(matchesWords(query, SCOPE_ALL_ARG)
          ? [
              {
                type: "argument",
                id: "arg-all",
                value: SCOPE_ALL_ARG,
                detail: "all",
                insert: `${SCOPE_ALL_ARG} `,
                reopen: false,
              } as const,
            ]
          : []),
        ...repoArgs(ctx, query),
      ];
    default:
      return [];
  }
}

function itemSuggestion(repo: RepoInfo, item: ItemInfo, ctx: SuggestContext): Suggestion {
  const prefix = repo.fullName === ctx.focus ? "" : repoLabel(repo, ctx.repos);
  return {
    type: "item",
    id: `item-${repo.fullName}-${String(item.number)}`,
    repo,
    item,
    insert: `${prefix}#${String(item.number)} `,
    reopen: false,
  };
}

function issueSuggestions(
  repoName: string | null,
  query: string,
  ctx: SuggestContext,
): Suggestion[] {
  if (repoName !== null) {
    const repo = findRepo(repoName, ctx.repos);
    if (repo === null) return [];
    return repo.items.filter((i) => matchesItem(query, i)).map((i) => itemSuggestion(repo, i, ctx));
  }
  const focus = focusRepo(ctx);
  const pool = focus === null ? ctx.repos : [focus];
  const items = pool.flatMap((repo) =>
    repo.items.filter((i) => matchesItem(query, i)).map((i) => itemSuggestion(repo, i, ctx)),
  );
  const repos: Suggestion[] = ctx.repos
    .filter((r) => r.fullName !== ctx.focus && matchesWords(query, r.fullName))
    .map((r) => {
      const label = repoLabel(r, ctx.repos);
      return {
        type: "repo",
        id: `repo-${r.fullName}`,
        repo: r,
        label,
        insert: `${label}#`,
        reopen: true,
      };
    });
  return [...items, ...repos];
}

/** Splits a mention into a repository and a path when it starts with a known repository. */
function splitMention(
  query: string,
  repos: readonly RepoInfo[],
): { readonly repo: RepoInfo; readonly path: string } | null {
  const parts = query.split("/");
  if (parts.length >= 3) {
    const repo = findRepo(`${parts[0] ?? ""}/${parts[1] ?? ""}`, repos);
    if (repo !== null) return { repo, path: parts.slice(2).join("/") };
  }
  if (parts.length >= 2) {
    const repo = findRepo(parts[0] ?? "", repos);
    if (repo !== null) return { repo, path: parts.slice(1).join("/") };
  }
  return null;
}

function fileSuggestions(repo: RepoInfo, query: string, ctx: SuggestContext): Suggestion[] {
  const list = ctx.files[repo.fullName];
  if (list === undefined) return [];
  const label = repoLabel(repo, ctx.repos);
  const q = query.toLowerCase();
  return list.files
    .filter((p) => q === "" || p.toLowerCase().includes(q))
    .slice(0, MAX_SUGGESTIONS)
    .map((path) => ({
      type: "file",
      id: `file-${repo.fullName}-${path}`,
      repo,
      path,
      insert: `@${label}/${path} `,
      reopen: false,
    }));
}

function mentionSuggestions(query: string, ctx: SuggestContext): Suggestion[] {
  const split = splitMention(query, ctx.repos);
  if (split !== null) return fileSuggestions(split.repo, split.path, ctx);
  const repos: Suggestion[] = ctx.repos
    .filter((r) => matchesWords(query, r.fullName))
    .map((r) => {
      const label = repoLabel(r, ctx.repos);
      return {
        type: "repo",
        id: `repo-${r.fullName}`,
        repo: r,
        label,
        insert: `@${label}/`,
        reopen: true,
      };
    });
  const focus = focusRepo(ctx);
  return [...repos, ...(focus === null ? [] : fileSuggestions(focus, query, ctx))];
}

/** The suggestions of `trigger`, at most [`MAX_SUGGESTIONS`]. */
export function suggestionsFor(trigger: Trigger, ctx: SuggestContext): readonly Suggestion[] {
  const all = (() => {
    switch (trigger.kind) {
      case "command":
        return commandSuggestions(trigger.query, ctx);
      case "argument":
        return argumentSuggestions(trigger.command, trigger.query, ctx);
      case "issue":
        return issueSuggestions(trigger.repo, trigger.query, ctx);
      case "mention":
        return mentionSuggestions(trigger.query, ctx);
    }
  })();
  return all.slice(0, MAX_SUGGESTIONS);
}

/** The repository whose files a mention needs, so they can be loaded once; `null` for none. */
export function filesNeeded(trigger: Trigger | null, ctx: SuggestContext): string | null {
  if (trigger?.kind !== "mention") return null;
  const split = splitMention(trigger.query, ctx.repos);
  const repo = split?.repo ?? focusRepo(ctx);
  return repo === null || repo.fullName in ctx.files ? null : repo.fullName;
}

/** The draft after picking `s` for `trigger`, and where the caret goes. */
export function applySuggestion(
  text: string,
  trigger: Trigger,
  s: Suggestion,
): { readonly text: string; readonly caret: number } {
  const next = text.slice(0, trigger.start) + s.insert + text.slice(trigger.end);
  return { text: next, caret: trigger.start + s.insert.length };
}

export type Reference =
  | {
      readonly kind: "item";
      readonly start: number;
      readonly end: number;
      readonly raw: string;
      readonly repo: RepoInfo;
      readonly number: number;
      /** `null` when the item is not among the open ones the app knows. */
      readonly item: ItemInfo | null;
    }
  | {
      readonly kind: "repo";
      readonly start: number;
      readonly end: number;
      readonly raw: string;
      readonly repo: RepoInfo;
    }
  | {
      readonly kind: "file";
      readonly start: number;
      readonly end: number;
      readonly raw: string;
      readonly repo: RepoInfo;
      readonly path: string;
    };

export interface ReferenceContext {
  readonly repos: readonly RepoInfo[];
  readonly focus: string | null;
  readonly files: Readonly<Record<string, RepoFileList>>;
}

// A reference ends before whitespace or trailing punctuation (`see #3.` or `@app/a.ts,`).
const REF =
  /(^|\s)(@[\w.-]+?(?:\/\S*?)?|(?:[\w.-]+(?:\/[\w.-]+)?)?#\d+)(?=$|\s|[,.;:!?)]+(?:\s|$))/g;

/** The references in `text` that name a known repository; anything else stays plain text. */
export function findReferences(text: string, ctx: ReferenceContext): readonly Reference[] {
  const refs: Reference[] = [];
  for (const match of text.matchAll(REF)) {
    const [, lead = "", raw = ""] = match;
    const start = match.index + lead.length;
    const end = start + raw.length;
    if (raw.startsWith("@")) {
      const body = raw.slice(1).replace(/\/$/, "");
      const split = splitMention(body, ctx.repos);
      if (split !== null && split.path !== "") {
        refs.push({ kind: "file", start, end, raw, repo: split.repo, path: split.path });
        continue;
      }
      const repo = findRepo(body, ctx.repos);
      if (repo !== null) refs.push({ kind: "repo", start, end, raw, repo });
      continue;
    }
    const hash = raw.lastIndexOf("#");
    const name = raw.slice(0, hash);
    const repo =
      name === ""
        ? (ctx.repos.find((r) => r.fullName === ctx.focus) ?? null)
        : findRepo(name, ctx.repos);
    if (repo === null) continue;
    const number = Number(raw.slice(hash + 1));
    const item = repo.items.find((i) => i.number === number) ?? null;
    refs.push({ kind: "item", start, end, raw, repo, number, item });
  }
  return refs;
}

/** The unambiguous form of a reference the orchestrator receives. */
function expandReference(ref: Reference, ctx: ReferenceContext): string {
  switch (ref.kind) {
    case "item":
      return `${ref.repo.fullName}#${String(ref.number)}`;
    case "repo":
      return ref.repo.fullName;
    case "file": {
      const root = ctx.files[ref.repo.fullName]?.root ?? "";
      const local = root === "" ? "" : ` (${root.replace(/\/$/, "")}/${ref.path})`;
      return `${ref.repo.fullName}:${ref.path}${local}`;
    }
  }
}

/** `text` with every known reference replaced by its unambiguous form. */
export function expandReferences(text: string, ctx: ReferenceContext): string {
  let out = "";
  let at = 0;
  for (const ref of findReferences(text, ctx)) {
    out += text.slice(at, ref.start) + expandReference(ref, ctx);
    at = ref.end;
  }
  return out + text.slice(at);
}

/** A typed Gitoodo command: `/name rest`, or `null` when the draft is no known command. */
export function parseCommand(
  text: string,
): { readonly spec: CommandSpec; readonly arg: string } | null {
  const m = /^\s*\/([a-z]+)(?:\s+([\s\S]*))?$/.exec(text);
  if (m === null) return null;
  const spec = COMMANDS.find((c) => c.name === m[1]);
  return spec === undefined ? null : { spec, arg: (m[2] ?? "").trim() };
}

/**
 * The message a non-local command sends: the typed command first, then a plain instruction so the
 * orchestrator knows what is meant. References in the argument are expanded.
 */
export function commandMessage(
  name: string,
  arg: string,
  ctx: ReferenceContext & { readonly hosts: readonly string[] },
): string {
  const repo = arg === "" ? null : findRepo(arg.replace(/^@/, ""), ctx.repos);
  const target = repo?.fullName ?? (arg === "" ? null : expandReferences(arg, ctx));
  const head = `/${name}${arg === "" ? "" : ` ${arg}`}`;
  const scope = target === null ? "across all repositories" : `for ${target}`;
  switch (name) {
    case "waiting":
      return WAITING_PROMPT;
    case "status":
      if (repo === null && ctx.hosts.includes(arg)) {
        return `${head}\nShow the status of the remote computer "${arg}": whether it is reachable and which workers run there.`;
      }
      return `${head}\nGive me a short status ${scope}: open issues by state, open pull requests with their checks, and anything blocked or waiting for me.`;
    case "release":
      return arg === ""
        ? `${head}\nShow the release plan of the next release: what is in it, what is done and what is still open or blocked.`
        : `${head}\nShow the release plan for milestone "${arg}": what is in it, what is done and what is still open or blocked.`;
    case "questions":
      return `${head}\nList the open questions waiting for my answer ${scope}, newest first.`;
    case "pause":
      return `${head}\nPropose pausing the orchestration ${scope}: no new work is started until it is resumed.`;
    case "resume":
      return `${head}\nPropose resuming the orchestration ${scope}.`;
    case "model":
      return `${head}\nWhich AI model does this chat run on, and which models do Gitoodo's steps use?`;
    default:
      return head;
  }
}
