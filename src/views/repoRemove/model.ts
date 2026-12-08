// The removal dialog's rules ("Aus Gitoodo entfernen …"), free of React so they can be tested:
// the typed confirmation (mirrors `confirm` in crates/core/src/forge/repo_delete.rs), what blocks
// a delete, what the action button says and does, and what the toast reports afterwards.

import type {
  DeleteCheckResult,
  DeleteOutcome,
  DeleteResult,
  LocalResult,
  RemoveOutcome,
  RemovePreview,
  RepoTarget,
  Restore,
} from "../../core/api";
import type { ForgeKind } from "../../core/types";
import { t, tp, type MessageKey, type PluralKey } from "../../i18n";

type Vars = Readonly<Record<string, string | number>>;

/** Words that confirm deleting several repos, in every app language (as in the core). */
const DELETE_WORDS = ["löschen", "delete", "删除", "हटाएँ", "eliminar", "حذف"] as const;

/**
 * Whether `typed` confirms deleting `names`: the exact `owner/repo` for one repo, the count or a
 * delete word for several.
 */
export function confirmMatches(typed: string, names: readonly string[]): boolean {
  const text = typed.trim();
  if (names.length === 0) return false;
  if (names.length === 1) return text === names[0];
  const lower = text.toLowerCase();
  return text === String(names.length) || DELETE_WORDS.some((w) => w.toLowerCase() === lower);
}

/** One reason a repo cannot be deleted with the connected account. */
export type Blocker =
  | {
      readonly kind: "scope";
      readonly account: string;
      readonly repo: string;
      readonly scope: string;
    }
  | {
      readonly kind: "role";
      readonly account: string;
      readonly repo: string;
      readonly role: string;
      readonly login: string;
    }
  | { readonly kind: "worker"; readonly account: string; readonly repo: string }
  | { readonly kind: "not_found"; readonly account: string; readonly repo: string }
  | {
      readonly kind: "error";
      readonly account: string;
      readonly repo: string;
      readonly error: string;
    };

/** Everything that stops the delete, per repo, in the order of the checks. */
export function blockers(checks: readonly DeleteCheckResult[]): Blocker[] {
  return checks.flatMap((c): Blocker[] => {
    const at = { account: c.account, repo: c.repo };
    if (c.worker_account) return [{ kind: "worker", ...at }];
    if (c.check === null) return [{ kind: "error", ...at, error: c.error ?? "forge_failure" }];
    if (c.check.not_found) return [{ kind: "not_found", ...at }];
    const login = c.check.login;
    return c.check.missing.map((m) =>
      m.kind === "scope"
        ? { kind: "scope", ...at, scope: m.scope }
        : { kind: "role", ...at, role: m.role, login },
    );
  });
}

/** Accounts whose token the user can renew to fix a blocker (scope missing or token rejected). */
export function renewable(list: readonly Blocker[]): string[] {
  const out = list
    .filter((b) => b.kind === "scope" || (b.kind === "error" && b.error === "token_rejected"))
    .map((b) => b.account);
  return [...new Set(out)];
}

/** Repos whose forge reveals the delete scope only at the delete (Forgejo/Gitea, some tokens). */
export function scopeUnknown(checks: readonly DeleteCheckResult[]): DeleteCheckResult[] {
  return checks.filter((c) => c.check?.scope_unknown === true && c.check.missing.length === 0);
}

/** The forges involved, each once, for the per-forge trash notes. */
export function restoresOf(
  checks: readonly DeleteCheckResult[],
  kinds: readonly ForgeKind[],
): Restore[] {
  const fromChecks = checks.flatMap((c) => (c.check === null ? [] : [c.check.restore]));
  const fromKinds = kinds.map(restoreOf);
  return [...new Set([...fromChecks, ...fromKinds])];
}

const RESTORE: Readonly<Record<ForgeKind, Restore>> = {
  gitea: "never",
  github: "github_ninety_days",
  gitlab: "gitlab_delayed",
};

function restoreOf(kind: ForgeKind): Restore {
  return RESTORE[kind];
}

export function restoreText(restore: Restore): MessageKey {
  switch (restore) {
    case "never":
      return "repoRemove.restoreNever";
    case "github_ninety_days":
      return "repoRemove.restoreGithub";
    case "gitlab_delayed":
      return "repoRemove.restoreGitlab";
  }
}

export function forgeName(kind: ForgeKind | null): string {
  switch (kind) {
    case "github":
      return "GitHub";
    case "gitlab":
      return "GitLab";
    default:
      return "Forgejo/Gitea";
  }
}

/** The dialog's state as far as the decision is concerned. */
export interface Choice {
  readonly names: readonly string[];
  readonly deleteOn: boolean;
  readonly typed: string;
  /** `null` while the rights are being checked. */
  readonly checks: readonly DeleteCheckResult[] | null;
  readonly busy: boolean;
}

/** Why the action button is disabled, or `null` when it may run. */
export function holdReason(c: Choice): "busy" | "checking" | "blocked" | "unconfirmed" | null {
  if (c.busy) return "busy";
  if (!c.deleteOn) return null;
  if (c.checks === null) return "checking";
  if (blockers(c.checks).length > 0) return "blocked";
  if (!confirmMatches(c.typed, c.names)) return "unconfirmed";
  return null;
}

export function actionLabel(deleteOn: boolean): MessageKey {
  return deleteOn ? "repoRemove.actionDelete" : "repoRemove.actionRemove";
}

/** The confirmation prompt: the full name for one repo, count or word for several. */
export function confirmPrompt(names: readonly string[]): Line {
  return names.length === 1
    ? { key: "repoRemove.confirmOne", vars: { name: names[0] ?? "" } }
    : { plural: "repoRemove.confirmMany", count: names.length };
}

/**
 * The one-repo prompt split around the name (#961), so the name can be its own element that one
 * click selects for copy and paste; `null` for several repos (they type a count or a word).
 */
export function promptParts(
  names: readonly string[],
): { readonly before: string; readonly name: string; readonly after: string } | null {
  const name = names.length === 1 ? names[0] : undefined;
  if (name === undefined) return null;
  const cut = "\u0000";
  const [before = "", after = ""] = t("repoRemove.confirmOne", { name: cut }).split(cut);
  return { before, name, after };
}

/** Running work, worktrees and orchestration across the previews, for the intro lines. */
export function totals(previews: readonly RemovePreview[]): {
  running: number;
  worktrees: number;
  orchestrated: number;
  /** The working copies on this machine, as shown. */
  copies: readonly string[];
  /** Some of them are the user's own checkouts, not Gitoodo's clones. */
  own: boolean;
} {
  return previews.reduce<ReturnType<typeof totals>>(
    (sum, p) => ({
      running: sum.running + p.running,
      worktrees: sum.worktrees + p.worktrees,
      orchestrated: sum.orchestrated + (p.rule === null ? 0 : 1),
      copies: p.copy === null ? sum.copies : [...sum.copies, p.copy.path],
      own: sum.own || p.copy?.own === true,
    }),
    { running: 0, worktrees: 0, orchestrated: 0, copies: [], own: false },
  );
}

/**
 * Whether the local files go with the removal: the user's choice, else on, except that the
 * user's own checkout goes only along with a delete on the forge.
 */
export function cleanLocal(choice: boolean | null, own: boolean, deleteOn: boolean): boolean {
  return choice ?? (!own || deleteOn);
}

/** The repos whose local files stay: after a delete on the forge, those it did not delete. */
export function keptLocal(
  targets: readonly RepoTarget[],
  deleted: readonly DeleteResult[] | null,
): RepoTarget[] {
  if (deleted === null) return [];
  return targets.filter(
    (t) =>
      !deleted.some(
        (d) => d.account === t.account && d.repo === t.repo && d.outcome.result === "deleted",
      ),
  );
}

function localLines(local: readonly LocalResult[]): Line[] {
  const lines: Line[] = [];
  const trashed = local.filter((l) => l.files.by === "trashed");
  if (trashed.length === 1 && trashed[0]?.files.by === "trashed") {
    lines.push({ key: "repoRemove.toastTrashedOne", vars: { path: trashed[0].files.path } });
  } else if (trashed.length > 1) {
    lines.push({ plural: "repoRemove.toastTrashedMany", count: trashed.length });
  }
  for (const { files } of local) {
    if (files.by === "trashed" || files.by === "nothing") continue;
    const reason: MessageKey =
      files.by === "kept_worktrees"
        ? "repoRemove.localKeptWorktrees"
        : files.by === "kept_unsafe"
          ? "repoRemove.localKeptUnsafe"
          : "repoRemove.localKeptFailed";
    lines.push({
      key: "repoRemove.toastLocalKept",
      vars: { path: files.path },
      reason: { key: reason, vars: {} },
    });
  }
  return lines;
}

/** One line of the result toast. */
export type Line =
  | {
      readonly key: MessageKey;
      readonly vars: Vars;
      /** Filled into `{reason}` after its own translation. */
      readonly reason?: Line;
    }
  | { readonly plural: PluralKey; readonly count: number };

/** The text of `line` in the current language. */
export function lineText(line: Line): string {
  if ("plural" in line) return tp(line.plural, line.count);
  const reason = line.reason === undefined ? {} : { reason: lineText(line.reason) };
  return t(line.key, { ...line.vars, ...reason });
}

function outcomeReason(outcome: DeleteOutcome): Line {
  switch (outcome.result) {
    case "deleted":
      return { key: "repoRemove.reasonDeleted", vars: {} };
    case "not_confirmed":
      return { key: "repoRemove.reasonNotConfirmed", vars: {} };
    case "missing_scope":
      return { key: "repoRemove.reasonScope", vars: { scope: outcome.scope } };
    case "missing_role":
      return { key: "repoRemove.reasonRole", vars: { role: roleName(outcome.role) } };
    case "not_found":
      return { key: "repoRemove.reasonNotFound", vars: {} };
    case "token_rejected":
      return { key: "repoRemove.reasonToken", vars: {} };
    case "worker_account":
      return { key: "repoRemove.reasonWorker", vars: {} };
    case "failed":
      return { key: "repoRemove.reasonFailed", vars: { category: causeText(outcome.category) } };
  }
}

export function roleName(role: string): string {
  return role === "owner" ? "Owner" : role === "admin" ? "Admin" : role;
}

/** The toast after the action: what was removed, deleted or kept, and whether undo is offered. */
export interface Summary {
  readonly lines: readonly Line[];
  /** Undo id, only for a removal without a delete. */
  readonly undo: string | null;
  /** Accounts whose token renewal would fix a failed delete. */
  readonly renew: readonly string[];
}

export function summarize(
  names: readonly string[],
  removed: RemoveOutcome,
  deleted: readonly DeleteResult[] | null,
  local: readonly LocalResult[] = [],
): Summary {
  const lines: Line[] = [];
  const renew: string[] = [];
  if (deleted === null) {
    lines.push(
      names.length === 1
        ? { key: "repoRemove.toastRemovedOne", vars: { name: names[0] ?? "" } }
        : { plural: "repoRemove.toastRemovedMany", count: names.length },
    );
  } else {
    const ok = deleted.filter((d) => d.outcome.result === "deleted");
    const pending = ok.filter((d) => d.outcome.result === "deleted" && d.outcome.pending);
    if (ok.length > 0) {
      lines.push(
        ok.length === 1
          ? { key: "repoRemove.toastDeletedOne", vars: { name: ok[0]?.repo ?? "" } }
          : { plural: "repoRemove.toastDeletedMany", count: ok.length },
      );
    }
    if (pending.length > 0) {
      lines.push({ plural: "repoRemove.toastPending", count: pending.length });
    }
    for (const d of deleted) {
      if (d.outcome.result === "deleted") continue;
      const reason = outcomeReason(d.outcome);
      lines.push({ key: "repoRemove.toastNotDeleted", vars: { name: d.repo }, reason });
      if (d.outcome.result === "missing_scope" || d.outcome.result === "token_rejected") {
        renew.push(d.account);
      }
    }
  }
  const kept = removed.removed.reduce(
    (n, r) =>
      n +
      (r.worktrees === null
        ? 0
        : r.worktrees.kept_busy + r.worktrees.kept_unsaved + r.worktrees.errors.length),
    0,
  );
  if (kept > 0) lines.push({ plural: "repoRemove.toastWorktreesKept", count: kept });
  lines.push(...localLines(local));
  if (removed.removed.some((r) => r.leases.by === "dispatcher")) {
    lines.push({ key: "repoRemove.toastDispatcher", vars: {} });
  }
  return { lines, undo: deleted === null ? removed.undo : null, renew: [...new Set(renew)] };
}

/**
 * Error kinds of the commands (`CmdError::kind`, src-tauri/src/error.rs) and forge categories
 * (`ForgeError::category`, crates/core/src/forge/error.rs) with a cause of their own.
 */
const CAUSE_KEYS: Readonly<Record<string, MessageKey>> = {
  token_rejected: "repoRemove.causeTokenRejected",
  unauthorized: "repoRemove.causeTokenRejected",
  token_forbidden: "repoRemove.causeForbidden",
  forbidden: "repoRemove.causeForbidden",
  forge_unreachable: "repoRemove.causeUnreachable",
  unreachable: "repoRemove.causeUnreachable",
  tls: "repoRemove.causeTls",
  rate_limited: "repoRemove.causeRateLimited",
  not_found: "repoRemove.causeNotFound",
  server_error: "repoRemove.causeServer",
  rejected: "repoRemove.causeServer",
  unexpected_response: "repoRemove.causeServer",
  decode: "repoRemove.causeServer",
  forge_redirected: "repoRemove.causeRedirected",
  redirected: "repoRemove.causeRedirected",
  unknown_account: "repoRemove.causeAccount",
  keychain: "repoRemove.causeKeychain",
  store: "repoRemove.causeStore",
  steering: "repoRemove.causeWorker",
};

/** The translated cause of an error kind or forge category; unknown ones read "unknown error". */
export function causeText(kind: string | undefined): string {
  return t((kind === undefined ? undefined : CAUSE_KEYS[kind]) ?? "repoRemove.causeFailed");
}

/**
 * The translated cause of a failed command, from the kind of its `CmdError`. The core's English
 * message is never shown (#1088).
 */
export function errorText(err: unknown): string {
  const kind =
    typeof err === "object" && err !== null && "kind" in err && typeof err.kind === "string"
      ? err.kind
      : undefined;
  return causeText(kind);
}

/** The result toast: its summary and the React key it is mounted under. */
export interface ToastState {
  readonly summary: Summary;
  readonly id: number;
}

/**
 * The result of an undo replaces the open toast's content in place: same id, so React keeps the
 * toast mounted and the focus the keyboard had in it survives (#1318). Without an open toast it
 * gets a fresh id.
 */
export function updateToast(old: ToastState | null, summary: Summary, now: number): ToastState {
  return { summary, id: old?.id ?? now };
}

/**
 * Where the toast puts the keyboard focus when its summary changes: on "Undo" while it offers
 * one (#1122); on "Close" once an undo it offered was used and its result took the button's
 * place, so the focus does not fall to the page (#1318); otherwise nowhere.
 */
export function toastFocus(hadUndo: boolean, hasUndo: boolean): "undo" | "close" | null {
  if (hasUndo) return "undo";
  return hadUndo ? "close" : null;
}
