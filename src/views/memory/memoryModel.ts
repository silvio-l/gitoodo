// The memory page's rules (#2075): which entries a filter shows, the token sums, how a scope is
// named and keyed, the diff lines of a proposal and the words for a refusal. Kept apart from the
// components so they are tested without rendering.

import type {
  FolderFile,
  MemoryEntry,
  MemoryKind,
  MemoryRefusal,
  MemoryScope,
  MemoryStatus,
  OptimizeChange,
  OptimizeRun,
  SecretRule,
} from "../../core/memoryApi";
import { t, type MessageKey } from "../../i18n";

export { estimateTokens, MAX_NOTE_CHARS, MAX_TEXT_CHARS } from "../../core/memoryApi";

/** `all`, `global` or a repository's {@link scopeKey}. */
type ScopeChoice = string;
/** The statuses the page lists: `current` is active and proposed, what the workers see or will. */
export type StatusChoice = "current" | "all" | MemoryStatus;

export interface MemoryFilter {
  readonly scope: ScopeChoice;
  readonly kind: MemoryKind | "all";
  readonly status: StatusChoice;
}

export const DEFAULT_FILTER: MemoryFilter = { scope: "all", kind: "all", status: "current" };

/** A stable key for a scope: `global` or `account/owner/name`. */
export function scopeKey(scope: MemoryScope): string {
  return scope.type === "global" ? "global" : `${scope.account}/${scope.repo}`;
}

/** The scope a {@link scopeKey} names among `repos`; unknown keys are global. */
export function scopeOf(key: string, repos: readonly MemoryScope[]): MemoryScope {
  return repos.find((r) => scopeKey(r) === key) ?? { type: "global" };
}

/** How a scope is shown: "All repositories", or `owner/name` with the account when several. */
export function scopeLabel(scope: MemoryScope, repos: readonly MemoryScope[] = []): string {
  if (scope.type === "global") return t("memory.scopeGlobal");
  const sameName = repos.filter((r) => r.type === "repo" && r.repo === scope.repo).length;
  return sameName > 1 ? `${scope.repo} (${scope.account})` : scope.repo;
}

function statusFits(status: MemoryStatus, choice: StatusChoice): boolean {
  if (choice === "all") return true;
  if (choice === "current") return status === "active" || status === "proposed";
  return status === choice;
}

/**
 * The entries `filter` shows. A repository shows what applies there: the global entries and its
 * own, as the worker brief takes them. Order: waiting for a person first (proposed, disputed),
 * then pinned, then the core's order (oldest first).
 */
export function filterEntries(
  entries: readonly MemoryEntry[],
  filter: MemoryFilter,
): MemoryEntry[] {
  const shown = entries.filter((e) => {
    const key = scopeKey(e.scope);
    const scopeFits =
      filter.scope === "all" ||
      key === filter.scope ||
      (filter.scope !== "global" && e.scope.type === "global");
    return (
      scopeFits &&
      (filter.kind === "all" || e.kind === filter.kind) &&
      statusFits(e.status, filter.status)
    );
  });
  const rank = (e: MemoryEntry) => (needsPerson(e) ? 0 : 2) + (e.pinned ? 0 : 1);
  return shown
    .map((e, i) => ({ e, i }))
    .sort((a, b) => rank(a.e) - rank(b.e) || a.i - b.i)
    .map(({ e }) => e);
}

/** A worker proposed it or reported it wrong: a person decides. */
export function needsPerson(entry: MemoryEntry): boolean {
  return entry.status === "proposed" || entry.status === "disputed";
}

/** Tokens of the shown entries, and of those in use (what a worker brief can take from them). */
export function tokenSums(entries: readonly MemoryEntry[]): {
  readonly shown: number;
  readonly active: number;
} {
  let shown = 0;
  let active = 0;
  for (const e of entries) {
    shown += e.tokens;
    if (e.status === "active") active += e.tokens;
  }
  return { shown, active };
}

export type DiffKind = "same" | "removed" | "added";

/** The lines of a core diff (`- ` before, `+ ` after, two spaces for lines that stay). */
export function diffLines(
  diff: string,
): { readonly at: number; readonly kind: DiffKind; readonly text: string }[] {
  if (diff === "") return [];
  return diff.split("\n").map((line, at) => {
    const mark = line.slice(0, 2);
    const text = line.slice(2);
    if (mark === "- ") return { at, kind: "removed", text };
    if (mark === "+ ") return { at, kind: "added", text };
    return { at, kind: "same", text };
  });
}

/** Changes and cuts of a run that wait for a person. */
export function waiting(run: OptimizeRun): number {
  return (
    run.changes.filter((c) => c.state === "pending").length +
    run.cuts.filter((c) => c.state === "proposed").length
  );
}

/** Changes of a run that can still be undone (all at once: applied ones, not removals). */
export function undoable(run: OptimizeRun): number {
  return run.changes.filter((c) => c.state === "applied").length;
}

/** A change that can still be answered by deleting its entries or by a note. */
export function removable(change: OptimizeChange): boolean {
  return (
    change.state === "pending" ||
    change.state === "revisit" ||
    (change.state === "reported" && change.action === "keep")
  );
}

export const SECRET_KINDS: Readonly<Record<string, MessageKey>> = {
  token_prefix: "memory.secretTokenPrefix",
  private_key: "memory.secretPrivateKey",
  access_key: "memory.secretAccessKey",
  web_token: "memory.secretWebToken",
  url_password: "memory.secretUrlPassword",
  assignment: "memory.secretAssignment",
  random_string: "memory.secretRandomString",
};

/** The refusal in the user's language. */
/** Why a path cannot become a reference document, as a message key. */
const ADOPT_PROBLEMS = {
  missing: "knowledge.refusedMissing",
  secret: "knowledge.refusedSecretPath",
  not_text: "knowledge.refusedNotText",
  too_broad: "knowledge.refusedTooBroad",
  empty_folder: "knowledge.refusedEmptyFolder",
} as const;

/** Why a path looks like a secret, naming the rule and what it matched. */
export function secretRuleText(rule: SecretRule): string {
  switch (rule.rule) {
    case "secret_name":
      return t("knowledge.refusedSecretName", { name: rule.name });
    case "credential_folder":
      return t("knowledge.refusedCredentialFolder", { name: rule.name });
    case "checkout_source":
      return t("knowledge.refusedCheckoutSource", { path: rule.path });
    case "gitoodo":
      return t("knowledge.refusedGitoodoFolder");
  }
}

/** What a folder document left out unread because it looks like a secret, in its order. */
export function leftOutFiles(files: readonly FolderFile[] | undefined): string[] {
  return (files ?? [])
    .filter(
      (f) => f.skipped === "secret" || f.skipped === "secret_name" || f.skipped === "protected",
    )
    .map((f) => f.path);
}

export function refusalText(refusal: MemoryRefusal): string {
  switch (refusal.code) {
    case "empty":
      return t("memory.refusedEmpty");
    case "too_long":
      return t("memory.refusedTooLong", {
        chars: refusal.chars,
        max: refusal.max,
      });
    case "secret":
      return t("memory.refusedSecret", {
        kind: t(SECRET_KINDS[refusal.kind] ?? "memory.secretRandomString"),
      });
    case "invalid_scope":
      return t("memory.refusedScope");
    case "not_found":
    case "no_version":
    case "no_run":
    case "no_change":
    case "change_state":
    case "cut_state":
      return t("memory.refusedGone");
    case "cut_stale":
      return t("memory.refusedCutStale");
    case "not_in_use":
      return t("memory.refusedNotInUse", { id: String(refusal.id) });
    case "note_too_long":
      return t("memory.refusedNoteTooLong", { chars: refusal.chars, max: refusal.max });
    case "decided":
      return t("memory.refusedDecided");
    case "not_archived":
      return t("memory.refusedNotArchived", { id: String(refusal.id) });
    case "corrupt":
      return t("memory.refusedCorrupt");
    case "newer_schema":
      return t("memory.refusedNewer");
    case "not_undone":
      return t("memory.refusedNotUndone");
    case "job_off":
      return t("memory.refusedJobOff");
    case "no_title":
      return t("knowledge.refusedNoTitle");
    case "title_too_long":
      return t("knowledge.refusedTitleTooLong", { chars: refusal.chars, max: refusal.max });
    case "no_summary":
      return t("knowledge.refusedNoSummary");
    case "summary_too_long":
      return t("knowledge.refusedSummaryTooLong", { chars: refusal.chars, max: refusal.max });
    case "too_many_aliases":
      return t("knowledge.refusedTooManyAliases", { max: refusal.max });
    case "alias_too_long":
      return t("knowledge.refusedAliasTooLong", { chars: refusal.chars, max: refusal.max });
    case "duplicate_document":
      return t("knowledge.refusedDuplicate", { name: refusal.name });
    case "no_pdf_text":
      return t("knowledge.refusedNoPdfText");
    case "not_adoptable":
      return refusal.rule === undefined
        ? t(ADOPT_PROBLEMS[refusal.reason])
        : secretRuleText(refusal.rule);
    case "failed":
      return t("memory.refusedFailed");
  }
}
