// Replying to an external reporter (#1853): typed access to `src-tauri/src/reply.rs`. The core
// finds the origin, reads the reporter's text, lets the user's AI draft (internals stripped) and
// posts only on the user's confirmed click. Kept apart from api.ts so the module stays small.

import { invoke } from "../platform/platform";
import { reportInvokeError } from "./log";
import type { ForgeKind } from "./types";

/** `Origin` in crates/core/src/reply/origin.rs. */
interface ReplyOrigin {
  /** Web address of the origin issue. */
  readonly url: string;
  readonly web: string;
  readonly path: string;
  readonly number: number;
  readonly gitlab: boolean;
  /** Login; for an e-mail origin the written name, else the address. */
  readonly reporter: string | null;
  readonly found: "extern_line" | "pasted_notice" | "own_issue" | "email";
  /** The address of an e-mail origin (#2066); `url` is then `mailto:<address>`. */
  readonly email?: string | null;
  /** A pull or merge request rather than an issue (#2368). */
  readonly pull?: boolean;
}

/** `Poster` in src-tauri/src/reply.rs: the account a reply is posted with. */
interface ReplyPoster {
  readonly account: string;
  readonly label: string;
  readonly login: string;
  readonly kind: ForgeKind;
}

/** `ReplyTarget` in src-tauri/src/reply.rs. */
export interface ReplyTarget {
  readonly origin: ReplyOrigin;
  /** The issue is its own origin: the reply is a comment on it. */
  readonly same_issue: boolean;
  /** `null`: no account of the app reaches the origin; copy the reply and open it. */
  readonly poster: ReplyPoster | null;
}

/** `ReplySource` in crates/core/src/reply/prompt.rs. */
interface ReplySource {
  readonly reporter: string | null;
  readonly text: string;
  readonly comments: readonly { readonly author: string; readonly body: string }[];
  readonly from: "origin" | "pasted" | "issue" | "mail" | "text";
}

/** `ReplyContext` in src-tauri/src/reply.rs. */
export interface ReplyContext {
  readonly target: ReplyTarget;
  readonly source: ReplySource;
  /** Error kind of a failed origin read; the pasted text is used instead. */
  readonly read_error: string | null;
}

/** `Stage` in crates/core/src/reply/prompt.rs. */
export type ReplyStage =
  "new" | "triaged" | "in_progress" | "in_review" | "merged" | "done" | "not_planned";

/** `Template` in crates/core/src/reply/prompt.rs. */
type ReplyTemplate = "thanks" | "need_info" | "fixed" | "wont_do" | "info";

/** `ReleaseFact` in crates/core/src/reply/prompt.rs. */
export interface ReplyRelease {
  readonly version: string;
  readonly due: string | null;
  readonly shipped: boolean;
}

/** `ReplyFacts` in crates/core/src/reply/prompt.rs. */
interface ReplyFacts {
  readonly stage: ReplyStage;
  readonly release: ReplyRelease | null;
  /** The user keeps the release's due date in the reply. */
  readonly name_due: boolean;
}

export interface ReplyRevision {
  readonly draft: string;
  readonly instruction: string;
}

/** `DraftRequest` in crates/core/src/reply/prompt.rs. */
export interface DraftRequest {
  readonly source: ReplySource;
  readonly facts: ReplyFacts;
  readonly template: ReplyTemplate | null;
  readonly history?: readonly ReplyRevision[];
  readonly previous: string | null;
  readonly instruction: string | null;
  /** The issue's title; the AI writes an e-mail's subject from it (#2066). */
  readonly title?: string | null;
}

/** `MailDraft` in crates/core/src/reply/prompt.rs: the draft and, for an e-mail, its subject. */
export interface ReplyDraft {
  readonly text: string;
  /** The subject in the reporter's language; null for a forge reply or when the AI wrote none. */
  readonly subject: string | null;
}

/** `PostedReply` in src-tauri/src/reply.rs. */
export interface PostedReply {
  readonly url: string;
  readonly note: "posted" | "failed" | "skipped";
  readonly note_error: string | null;
}

async function call<T>(command: string, args: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/**
 * The origin of an issue already read, with the account that posts there; local only. An open
 * issue with an origin is remembered for the reminder to reply at the end (#2066).
 */
export function replyTarget(args: {
  readonly account: string;
  readonly repo: string;
  readonly url: string;
  readonly body: string;
  readonly author: string;
  readonly number: number;
  readonly title: string;
  readonly open: boolean;
}): Promise<ReplyTarget | null> {
  return call<ReplyTarget | null>("reply_target", { ...args });
}

/** Reads the issue fresh: its origin and what the AI may read of the reporter. */
export function replyContext(account: string, repo: string, number: number): Promise<ReplyContext> {
  return call<ReplyContext>("reply_context", { account, repo, number });
}

/** Drafts or revises the reply; with the internal issue the AI also reads what was done on it. */
export function replyDraft(
  issue: { readonly account: string; readonly repo: string; readonly number: number },
  originUrl: string,
  request: DraftRequest,
  draft: number | null = null,
): Promise<ReplyDraft> {
  return call<ReplyDraft>("reply_draft", { ...issue, originUrl, request, draft });
}

/** Posts the confirmed reply on the origin and notes it on the internal issue. */
export function replyPost(args: {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly originUrl: string;
  readonly body: string;
}): Promise<PostedReply> {
  return call<PostedReply>("reply_post", { ...args });
}

/** The person sent the e-mail reply: a note on the issue records it, the reminder ends (#2066). */
export function replyMailSent(args: {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly originUrl: string;
  readonly body: string;
}): Promise<null> {
  return call<null>("reply_mail_sent", { ...args });
}

/** Opens the mail program with a prepared `mailto:` address; the app sends nothing itself. */
export function replyOpenMail(url: string): Promise<null> {
  return call<null>("reply_open_mail", { url });
}

/** `Watched` in crates/core/src/reply/reminder.rs: a done issue whose reporter waits (#2066). */
export interface ReplyReminder {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly reporter: string | null;
  /** The reply goes out by e-mail. */
  readonly mail: boolean;
  readonly state: "open" | "due" | "settled";
  /** Unix seconds since it is due. */
  readonly since: number;
}

/** Done, externally reported issues whose reporter got no reply yet, oldest first. */
export function replyReminders(): Promise<readonly ReplyReminder[]> {
  return call<readonly ReplyReminder[]>("reply_reminders", {});
}

/** "No reply needed": a note on the issue says so and the reminder ends. */
export function replyDismiss(args: {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
}): Promise<null> {
  return call<null>("reply_dismiss", { ...args });
}

// --- A reply to any inquiry (#2368): `src-tauri/src/inquiry.rs` -------------------------------

/** `InquiryKind` in crates/core/src/reply/inquiry.rs: where the reply goes. */
type InquiryKind = "forge" | "mail" | "text";

/** `InquiryContext` in src-tauri/src/inquiry.rs. */
export interface InquiryContext {
  readonly kind: InquiryKind;
  /** The linked issue or pull request with the account that posts there, or the e-mail sender. */
  readonly target: ReplyTarget | null;
  readonly source: ReplySource;
  /** The pasted e-mail's subject. */
  readonly subject: string | null;
  /** The newest comment came from outside the team: the reply answers it. */
  readonly latest: boolean;
  /** Error kind of a failed read of the linked item; the pasted text is used instead. */
  readonly read_error: string | null;
  /** The linked item belongs to the chosen repository. */
  readonly same_repo: boolean;
}

/** `InquiryRequest` in crates/core/src/reply/inquiry.rs. */
export interface InquiryRequest {
  readonly source: ReplySource;
  readonly template: ReplyTemplate | null;
  readonly history?: readonly ReplyRevision[];
  readonly previous: string | null;
  readonly instruction: string | null;
  readonly subject: string | null;
  readonly latest: boolean;
  readonly task_opened: boolean;
  /** The inquiry's language as a code ("ru"), when known: the reply is written in it. */
  readonly language?: string | null;
}

/** Reads the pasted inquiry: an e-mail, a forge link (read with its comments) or any text. */
export function inquiryRead(account: string, repo: string, input: string): Promise<InquiryContext> {
  return call<InquiryContext>("inquiry_read", { account, repo, input });
}

/** Drafts or revises the reply from what the repository, its history and its forge show. */
export function inquiryDraft(args: {
  readonly account: string;
  readonly repo: string;
  readonly originUrl: string | null;
  readonly sameRepo: boolean;
  readonly request: InquiryRequest;
  readonly files: readonly { readonly name: string; readonly data: string }[];
  readonly draft: number;
}): Promise<ReplyDraft> {
  return call<ReplyDraft>("inquiry_draft", { ...args, files: [...args.files] });
}

/** `InquiryTranslation` in src-tauri/src/inquiry.rs. */
export interface InquiryTranslation {
  readonly text: string;
  /** It came from the cache: no agent ran. */
  readonly cached: boolean;
}

/**
 * Translates the inquiry or the reply from `source` (a language code, `null` when unknown) into
 * the app language `target`, only for the person to read; on the agents' smallest model, cached
 * per text hash in Rust.
 */
export function inquiryTranslate(
  text: string,
  source: string | null,
  target: string,
): Promise<InquiryTranslation> {
  return call<InquiryTranslation>("inquiry_translate", { text, source, target });
}

/** Posts the confirmed reply on the linked issue or pull request. */
export function inquiryPost(originUrl: string, body: string): Promise<{ readonly url: string }> {
  return call<{ readonly url: string }>("inquiry_post", { originUrl, body });
}
