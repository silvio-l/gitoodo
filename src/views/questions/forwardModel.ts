// Forwarding a question to another trusted person (#704). The core does every check again; this
// model only decides what the dialog offers and how a refusal reads.

import type { CmdError, QuestionEntry } from "../../core/types";
import type { MessageKey } from "../../i18n";

/** Open worker cards of `entry` addressed to `login`: what a forward would hand on. */
export function forwardableCount(entry: QuestionEntry, login: string | undefined): number {
  if (login === undefined || login === "") return 0;
  const me = login.toLowerCase();
  return entry.blocks.filter((b) => b.kind === "worker" && b.mention?.toLowerCase() === me).length;
}

/** A login as typed (`@` and blanks dropped), or `null` when it cannot be one (as the core). */
export function cleanLogin(text: string): string | null {
  const login = text.trim().replace(/^@+/, "");
  if (login === "" || Array.from(login).length > 255 || login.startsWith("-")) return null;
  // Whitespace, control characters and the characters the question header cannot carry.
  // eslint-disable-next-line no-control-regex -- control characters are what is refused
  if (/[\s\u0000-\u001f\u007f,*<>]/u.test(login)) return null;
  return login;
}

/**
 * Whether `login` may be offered as a forward target (#943): never the asking person, the user's
 * other accounts or a worker account (`excluded`, from the core), and never a forge system
 * account (the core already drops those; this keeps the dialog honest on its own).
 */
export function isPerson(
  login: string,
  me: string | undefined,
  excluded: readonly string[],
): boolean {
  const value = login.toLowerCase();
  if (value === (me ?? "").toLowerCase()) return false;
  if (excluded.some((e) => e.toLowerCase() === value)) return false;
  return !isSystemLogin(value);
}

/** Forge system accounts by login, as `crates/core/src/forge/system_accounts.rs`. */
export function isSystemLogin(login: string): boolean {
  const value = login.trim().replace(/^@+/, "").toLowerCase();
  return (
    value === "ghost" ||
    value === "forgejo-actions" ||
    value === "gitea-actions" ||
    value.endsWith("[bot]") ||
    /^(project|group)_\d+_bot(_|$)/u.test(value)
  );
}

/** Candidates in the order the core sent, minus the asking person and the `excluded` logins. */
export function offered(
  candidates: readonly string[],
  me: string | undefined,
  excluded: readonly string[] = [],
): readonly string[] {
  return candidates.filter((c) => isPerson(c, me, excluded));
}

/** The visible line must name the forwarding person; `{from}` stands for the login. */
export function noteProblem(note: string): MessageKey | null {
  if (note.trim() === "") return "questions.forwardNoteEmpty";
  if (!note.includes("{from}")) return "questions.forwardNoteFrom";
  return null;
}

/** The note as the person sees it: the `{from}` token replaced by the login (#1070). */
export function showNote(note: string, login: string): string {
  return note.split("{from}").join(login);
}

/** Back from the shown line to the template the core takes: the login becomes `{from}` again. */
export function hideNote(text: string, login: string): string {
  return login === "" ? text : text.split(login).join("{from}");
}

/** Whether the dialog may send: a login that is not my own and a valid note. */
export function canForward(
  to: string,
  note: string,
  me: string | undefined,
  busy: boolean,
): boolean {
  const login = cleanLogin(to);
  return (
    !busy &&
    login !== null &&
    login.toLowerCase() !== (me ?? "").toLowerCase() &&
    noteProblem(note) === null
  );
}

const REASON_KEYS: Readonly<Record<string, MessageKey>> = {
  nothing: "questions.forwardErrorNothing",
  invalid_login: "questions.forwardErrorLogin",
  same_person: "questions.forwardErrorSame",
  not_trusted: "questions.forwardErrorTrust",
  cap: "questions.forwardErrorCap",
  format: "questions.forwardErrorFailed",
};

const KIND_KEYS: Readonly<Record<string, MessageKey>> = {
  token_rejected: "detail.errorTokenRejected",
  token_forbidden: "detail.errorForbidden",
  forge_unreachable: "detail.errorUnreachable",
  tls: "detail.errorTls",
  rate_limited: "detail.errorRateLimited",
  unknown_account: "detail.errorAccount",
};

/** Translated cause of a refused forward; the raw core text is never shown. */
export function forwardErrorKey(error: unknown): MessageKey {
  if (typeof error !== "object" || error === null || !("kind" in error)) {
    return "questions.forwardErrorFailed";
  }
  const { kind, reason } = error as CmdError;
  if (kind === "forward") {
    return (
      (reason !== undefined ? REASON_KEYS[reason] : undefined) ?? "questions.forwardErrorFailed"
    );
  }
  return KIND_KEYS[kind] ?? "questions.forwardErrorFailed";
}
