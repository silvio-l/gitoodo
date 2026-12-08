// The one permissions block of the token wizard (#732): everything a token needs for a mode, per
// forge, merged into a single list. The base rows come from `permissionGuide` (what the core's
// token check probes), the rights of a mode from the core (`token_rights_required`); this module
// only merges them: one row per category, the highest access level wins, the reasons collected,
// plus the repository role the account needs. Pure, so the merge is unit tested per forge and mode.

import type { ForgeKind, RightName, RightNeed } from "../../core/types";
import { permissionSets } from "./permissionGuide";
import { scopeTerm } from "./rights";

/** Short "what for" line of each right, shown beside the scope that grants it. */
export const RIGHT_PURPOSE = {
  push: "rights.forPush",
  merge: "rights.forMerge",
  repo_settings: "rights.forRepoSettings",
  labels: "rights.forLabels",
  issues: "rights.forIssues",
  statuses: "rights.forStatuses",
  manage_repos: "rights.forManageRepos",
} as const satisfies Record<RightName, `rights.${string}`>;

/** GitHub needs its repo management scope for repositories of any owner, not only organisations. */
const GITHUB_MANAGE_PURPOSE = "rights.forManageReposGithub";

export type RepoRole = "read" | "write" | "admin";

// Message keys stay literal so `t()` checks them; like `permissionGuide`, this module imports
// nothing from the i18n runtime because the drift test (tests/) runs without a DOM.
type BaseSet = ReturnType<typeof permissionSets>[number];
type MessageKey =
  | BaseSet["rows"][number]["reason"]
  | (typeof RIGHT_PURPOSE)[RightName]
  | typeof GITHUB_MANAGE_PURPOSE;

/** The role names as each forge's member settings show them. */
export const ROLE_TERM: Readonly<Record<ForgeKind, Readonly<Record<RepoRole, string>>>> = {
  gitea: { read: "Read", write: "Write", admin: "Admin" },
  github: { read: "Read", write: "Write", admin: "Admin" },
  gitlab: { read: "Reporter", write: "Developer", admin: "Maintainer" },
};

export const ROLE_REASON = {
  read: "rights.roleForRead",
  write: "rights.roleForWrite",
  admin: "rights.roleForAdmin",
} as const satisfies Record<RepoRole, `rights.${string}`>;

export interface BlockRow {
  /** The category (`repository`, `Contents`) or scope name; unique within its set. */
  readonly id: string;
  /** What to set, in the words of the forge's token page, e.g. `repository: Read and write`. */
  readonly term: string;
  /** Scope names the core checks behind this row, to mark it when the forge reports one missing. */
  readonly scopes: readonly string[];
  /** Why the app needs it, one key per purpose, without duplicates. */
  readonly reasons: readonly MessageKey[];
}

export type BlockSetId = "gitea" | "github-classic" | "github-fine" | "gitlab";

interface BlockSet {
  readonly id: BlockSetId;
  readonly title: BaseSet["title"];
  readonly hint: BaseSet["hint"];
  readonly rows: readonly BlockRow[];
  /** Pages with an access level per category leave the rest on "No access", scope lists unticked. */
  readonly rest: "noAccess" | "unticked";
}

export interface TokenBlock {
  /** One set per kind of token the forge offers; GitHub has classic and fine-grained tokens. */
  readonly sets: readonly BlockSet[];
  /** The lowest repository role that holds every right of the mode. */
  readonly role: RepoRole;
}

interface Draft {
  readonly id: string;
  term: string;
  rank: number;
  readonly scopes: string[];
  readonly reasons: MessageKey[];
}

/** Category and access level of a term: `issue: Read and write` → (`issue`, 2); `repo` → (`repo`, 1). */
function split(term: string): { readonly category: string; readonly rank: number } {
  const match = /^(.+?): (.+)$/.exec(term);
  if (match === null) return { category: term, rank: 1 };
  const [, category = term, level = ""] = match;
  return { category, rank: /write/i.test(level) ? 2 : 1 };
}

function put(rows: Draft[], term: string, scopes: readonly string[], reason: MessageKey): void {
  const { category, rank } = split(term);
  const row = rows.find((r) => r.id === category);
  if (row === undefined) {
    rows.push({ id: category, term, rank, scopes: [...scopes], reasons: [reason] });
    return;
  }
  if (rank > row.rank) {
    row.term = term;
    row.rank = rank;
  }
  for (const scope of scopes) if (!row.scopes.includes(scope)) row.scopes.push(scope);
  if (!row.reasons.includes(reason)) row.reasons.push(reason);
}

/** Whether `rows` already hold `term` at its level or higher. */
function covers(rows: readonly Draft[], term: string): boolean {
  const { category, rank } = split(term);
  return rows.some((r) => r.id === category && r.rank >= rank);
}

function addNeed(rows: Draft[], kind: ForgeKind, set: BlockSetId, need: RightNeed): void {
  const reason =
    kind === "github" && need.right === "manage_repos"
      ? GITHUB_MANAGE_PURPOSE
      : RIGHT_PURPOSE[need.right];
  if (set === "github-fine") {
    // Fine-grained permissions are all needed; the core names them in the page's words.
    for (const permission of need.permissions) put(rows, permission, [], reason);
    return;
  }
  // Any one scope suffices: one the list already holds wins, otherwise the first.
  const options = need.scopes.map((scope) => ({ scope, term: scopeTerm(kind, scope) }));
  const chosen = options.find((o) => covers(rows, o.term)) ?? options[0];
  if (chosen !== undefined) put(rows, chosen.term, [chosen.scope], reason);
}

/** The role the repository work needs; optional rights (creating, deleting) do not raise it. */
function roleOf(all: readonly RightNeed[]): RepoRole {
  const needs = all.filter((n) => !n.optional);
  if (needs.some((n) => n.role === "admin")) return "admin";
  return needs.length > 0 ? "write" : "read";
}

/**
 * The complete permissions of `kind` for the rights in `needs` (empty for plain answering): the
 * base rows the token check probes plus every right of the mode, one row per category.
 */
export function tokenBlock(kind: ForgeKind, needs: readonly RightNeed[]): TokenBlock {
  const sets = permissionSets(kind).map((base): BlockSet => {
    const rows: Draft[] = [];
    for (const row of base.rows) put(rows, row.term, row.scopes, row.reason);
    for (const need of needs) addNeed(rows, kind, base.id, need);
    return {
      id: base.id,
      title: base.title,
      hint: base.hint,
      rows: rows.map(({ id, term, scopes, reasons }) => ({ id, term, scopes, reasons })),
      rest: base.id === "gitea" || base.id === "github-fine" ? "noAccess" : "unticked",
    };
  });
  return { sets, role: roleOf(needs) };
}

/** Row key across the sets of one block. */
export function rowKey(set: BlockSetId, row: BlockRow): string {
  return `${set}/${row.id}`;
}

/** What a forge reported missing, mapped onto the block. */
export interface BlockGaps {
  /** `rowKey`s of the rows that hold a missing scope. */
  readonly rows: ReadonlySet<string>;
  /** Missing scopes no row names (a newer forge's scope); empty once any row is marked. */
  readonly unmatched: readonly string[];
}

/**
 * Marks the rows whose scopes the forge reported missing. A forge may name an alias beside the
 * scope of a row (GitLab's `read_api` beside `api`); the marked row covers it, so leftovers are
 * only listed when no row matched at all.
 */
export function blockGaps(block: TokenBlock, missing: readonly string[]): BlockGaps {
  const rows = new Set<string>();
  for (const set of block.sets) {
    for (const row of set.rows) {
      if (row.scopes.some((s) => missing.includes(s))) rows.add(rowKey(set.id, row));
    }
  }
  return { rows, unmatched: rows.size === 0 ? [...missing] : [] };
}

/** The block reduced to the marked rows, for the page that names what the token lacks. */
export function onlyGaps(block: TokenBlock, gaps: BlockGaps): TokenBlock {
  const sets = block.sets
    .map((set) => ({ ...set, rows: set.rows.filter((row) => gaps.rows.has(rowKey(set.id, row))) }))
    .filter((set) => set.rows.length > 0);
  return { ...block, sets };
}
