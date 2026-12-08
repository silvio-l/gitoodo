// Feedback dialog (#205, #213, #206): category, the opt-in technical details, log excerpt and reply
// contact, the relay payload and the send states. Pure, so exactly what leaves the app is tested
// without the UI. Without opt-in only the text and the category leave the app (docs/privacy.md).

import type { RelayAttachment, RelayMessage } from "../../core/api";

export const CATEGORIES = ["problem", "idea", "other"] as const;

export type FeedbackCategory = (typeof CATEGORIES)[number];

/** The main action needs some text; a single word is enough. */
export function canSend(text: string): boolean {
  return text.trim() !== "";
}

/** What the app offers to attach (`feedback_diagnostics`), already reduced to safe values. */
export interface Diagnostics {
  readonly version: string;
  readonly os: string;
  readonly arch: string;
  readonly channel: string;
  /** Allowlisted log entries (`<ts> <level> <component>/<event>`); empty = no log choice. */
  readonly log: readonly string[];
}

/** Version, OS name, architecture or channel: short, plain tokens only. */
const SAFE_VALUE = /^[A-Za-z0-9][A-Za-z0-9._+-]{0,39}$/;
/** The one shape a log entry may have; anything else is dropped. */
const LOG_ENTRY =
  /^\d[\d\-:.TZ+]{0,34} (error|warn|info|debug|trace) [a-z][a-z0-9_]{0,47}\/[a-z][a-z0-9_]{0,47}$/;
const MAX_LOG_ENTRIES = 20;

function safeValue(value: unknown): string {
  return typeof value === "string" && SAFE_VALUE.test(value) ? value : "unknown";
}

/**
 * Reduces the core's answer to the allowlisted fields. Anything else (unknown fields, odd values,
 * a URL or a path where a version belongs) never reaches the preview or the draft.
 */
export function parseDiagnostics(raw: unknown): Diagnostics | null {
  if (typeof raw !== "object" || raw === null) return null;
  const data = raw as Readonly<Record<string, unknown>>;
  const log = Array.isArray(data["log"]) ? (data["log"] as readonly unknown[]) : [];
  return {
    version: safeValue(data["version"]),
    os: safeValue(data["os"]),
    arch: safeValue(data["arch"]),
    channel: safeValue(data["channel"]),
    log: log
      .filter((entry): entry is string => typeof entry === "string" && LOG_ENTRY.test(entry))
      .slice(-MAX_LOG_ENTRIES),
  };
}

/**
 * Technical details exactly as previewed and sent. Labels are English and fixed, so the team's
 * mailbox reads the same block whatever the app language.
 */
export function detailsText(diagnostics: Diagnostics): string {
  return [
    `App version: ${diagnostics.version}`,
    `OS: ${diagnostics.os}`,
    `Architecture: ${diagnostics.arch}`,
    `Build channel: ${diagnostics.channel}`,
  ].join("\n");
}

/** Log excerpt exactly as previewed and sent; empty when the app has no entries. */
export function logText(diagnostics: Diagnostics): string {
  return diagnostics.log.join("\n");
}

const ID = /^[A-Za-z0-9_-]{8,128}$/;
const MAX_EMAIL = 254;
const EMAIL = /^[^\s@<>(),;:"[\]\\]+@[^\s@<>(),;:"[\]\\.]+(\.[^\s@<>(),;:"[\]\\.]+)+$/;

/** A single plain address (`name@example.org`), no display name or second recipient. */
export function isValidEmail(value: string): boolean {
  const address = value.trim();
  return address.length <= MAX_EMAIL && EMAIL.test(address);
}

/** Reply contact: off (anonymous) by default; when on, the address must be valid. */
export interface ReplyContact {
  readonly enabled: boolean;
  readonly email: string;
}

export const NO_REPLY: ReplyContact = { enabled: false, email: "" };

/** Marks a reply contact that is switched on without a valid address. */
export const INVALID_REPLY: unique symbol = Symbol("invalid reply");

/**
 * The address that goes out: `null` when anonymous, {@link INVALID_REPLY} when switched on
 * without a valid address (sending then waits for the user).
 */
export function replyAddress(contact: ReplyContact): string | null | typeof INVALID_REPLY {
  if (!contact.enabled) return null;
  return isValidEmail(contact.email) ? contact.email.trim() : INVALID_REPLY;
}

/** What the user chose to attach to this one message; nothing is preselected. */
export interface Attachments {
  readonly details: boolean;
  readonly log: boolean;
}

export const NO_ATTACHMENTS: Attachments = { details: false, log: false };

// ---- Screenshots (#207) ----

/** At most this many screenshots per message (the core and the relay check the same). */
export const MAX_SCREENSHOTS = 4;
/** All screenshots of a message together, in bytes after the metadata is gone (4 MB, decimal). */
export const MAX_SCREENSHOT_BYTES = 4_000_000;
/** Larger files are not even read: metadata never makes up the difference to the limit. */
export const MAX_SOURCE_BYTES = 4 * MAX_SCREENSHOT_BYTES;

/** One screenshot as the core cleaned it: exactly what is sent and what the preview shows. */
export interface Screenshot {
  /** Local key for the list; never sent. */
  readonly key: string;
  readonly attachment: RelayAttachment;
  /** Bytes of the cleaned image. */
  readonly size: number;
}

/** Why an image was not taken; each has its own message in the dialog. */
export type ScreenshotProblem = "format" | "damaged" | "too_large" | "too_many";

const IMAGE_TYPES = ["image/png", "image/jpeg"] as const;
const BASE64 = /^[A-Za-z0-9+/]*={0,2}$/;
const ATTACHMENT_NAME = /^[A-Za-z0-9._-]{1,64}$/;

function base64Size(data: string): number {
  const padding = data.endsWith("==") ? 2 : data.endsWith("=") ? 1 : 0;
  return Math.floor((data.length * 3) / 4) - padding;
}

/** A cleaned attachment from the core, or `null` when its shape is off (never shown or sent). */
export function parseAttachment(raw: unknown): RelayAttachment | null {
  const data = asRecord(raw);
  if (data === null) return null;
  const { name, type, data: body } = data;
  if (
    typeof name !== "string" ||
    !ATTACHMENT_NAME.test(name) ||
    typeof type !== "string" ||
    !(IMAGE_TYPES as readonly string[]).includes(type) ||
    typeof body !== "string" ||
    body === "" ||
    body.length % 4 !== 0 ||
    !BASE64.test(body)
  ) {
    return null;
  }
  return { name, type, data: body };
}

let screenshotKeys = 0;

function screenshot(attachment: RelayAttachment): Screenshot {
  screenshotKeys += 1;
  return { key: `shot-${String(screenshotKeys)}`, attachment, size: base64Size(attachment.data) };
}

/** The core's answer to `feedback_attach_image`/`feedback_attach_file`. */
export function parseAttached(
  raw: unknown,
):
  | { readonly kind: "ok"; readonly shot: Screenshot }
  | { readonly kind: "invalid"; readonly problem: ScreenshotProblem } {
  const data = asRecord(raw);
  if (data?.["kind"] === "ok") {
    const attachment = parseAttachment(data["attachment"]);
    if (attachment !== null) return { kind: "ok", shot: screenshot(attachment) };
  }
  const reason = data?.["reason"];
  const problem: ScreenshotProblem =
    reason === "format" || reason === "too_large" || reason === "too_many" ? reason : "damaged";
  return { kind: "invalid", problem };
}

/** The screenshots of a waiting message (`feedback_pending_attachments`), at most the limit. */
export function parsePendingScreenshots(raw: unknown): readonly Screenshot[] {
  if (!Array.isArray(raw)) return [];
  return (raw as readonly unknown[])
    .map(parseAttachment)
    .filter((a): a is RelayAttachment => a !== null)
    .slice(0, MAX_SCREENSHOTS)
    .map(screenshot);
}

/** Bytes of all screenshots together. */
export function screenshotBytes(shots: readonly Screenshot[]): number {
  return shots.reduce((sum, shot) => sum + shot.size, 0);
}

/** Free places left for further screenshots. */
export function screenshotRoom(shots: readonly Screenshot[]): number {
  return Math.max(0, MAX_SCREENSHOTS - shots.length);
}

/**
 * Adds a cleaned screenshot unless it breaks a limit: then the list stays as it was and the
 * problem says why. The same image twice is kept once.
 */
export function addScreenshot(
  shots: readonly Screenshot[],
  shot: Screenshot,
): { readonly shots: readonly Screenshot[]; readonly problem: ScreenshotProblem | null } {
  if (shots.some((s) => s.attachment.data === shot.attachment.data)) {
    return { shots, problem: null };
  }
  if (shots.length >= MAX_SCREENSHOTS) return { shots, problem: "too_many" };
  if (screenshotBytes(shots) + shot.size > MAX_SCREENSHOT_BYTES) {
    return { shots, problem: "too_large" };
  }
  return { shots: [...shots, shot], problem: null };
}

/**
 * Puts `shot` (the marked-up picture, #1857) in place of the screenshot at `index`, unless the
 * bigger picture breaks the size limit: then the list stays as it was.
 */
export function replaceScreenshot(
  shots: readonly Screenshot[],
  index: number,
  shot: Screenshot,
): { readonly shots: readonly Screenshot[]; readonly problem: ScreenshotProblem | null } {
  if (index < 0 || index >= shots.length) return { shots, problem: null };
  const next = shots.map((s, i) => (i === index ? shot : s));
  if (screenshotBytes(next) > MAX_SCREENSHOT_BYTES) return { shots, problem: "too_large" };
  return { shots: next, problem: null };
}

/** Whether the screenshots as a whole may be sent (the core refuses anything else). */
export function screenshotsFit(shots: readonly Screenshot[]): boolean {
  return shots.length <= MAX_SCREENSHOTS && screenshotBytes(shots) <= MAX_SCREENSHOT_BYTES;
}

/** The preview source: the cleaned image itself, so it shows exactly what is sent. */
export function previewSource(attachment: RelayAttachment): string {
  return `data:${attachment.type};base64,${attachment.data}`;
}

/** Everything that leaves the app for one message. */
export interface FeedbackMessage {
  readonly category: FeedbackCategory | null;
  readonly text: string;
  readonly diagnostics: Diagnostics | null;
  readonly attach: Attachments;
  readonly reply: ReplyContact;
  /** Screenshots the user added on purpose; none by default. */
  readonly screenshots: readonly Screenshot[];
}

/** Text plus a reply rule that is satisfied (anonymous, or a valid address). */
export function canSendMessage(message: FeedbackMessage): boolean {
  return (
    canSend(message.text) &&
    replyAddress(message.reply) !== INVALID_REPLY &&
    fitsRelay(feedbackBody(message)) &&
    screenshotsFit(message.screenshots)
  );
}

/** The relay refuses more than 5000 characters (code points); the core checks the same. */
export const MAX_MESSAGE_CHARS = 5000;

export function fitsRelay(body: string): boolean {
  return Array.from(body).length <= MAX_MESSAGE_CHARS;
}

/** A fresh idempotency id: 36 characters of `[0-9a-f-]`, inside the relay's 8-128 rule. */
export function newMessageId(): string {
  return crypto.randomUUID();
}

/**
 * Exactly what is sent: category, the body as previewed, the reply address only when reply
 * contact is on (`anonymous` otherwise), the app version and the screenshots as previewed.
 * Nothing else.
 */
export function buildSubmission(message: FeedbackMessage, id: string): RelayMessage {
  const reply = replyAddress(message.reply);
  const email = typeof reply === "string" ? reply : null;
  return {
    id,
    category: message.category,
    message: feedbackBody(message),
    email,
    anonymous: email === null,
    app_version: message.diagnostics?.version ?? "unknown",
    attachments: message.screenshots.map((shot) => shot.attachment),
  };
}

/** What the dialog shows for a message after the send or a later outbox event. */
export type SendState =
  | { readonly kind: "idle" }
  | { readonly kind: "sending" }
  | { readonly kind: "queued" }
  | { readonly kind: "sent"; readonly reference: string }
  | { readonly kind: "failed" }
  | { readonly kind: "expired" }
  | { readonly kind: "cooldown"; readonly waitSecs: number };

export const IDLE: SendState = { kind: "idle" };

const REFERENCE = /^[A-Za-z0-9-]{1,40}$/;

function asRecord(raw: unknown): Readonly<Record<string, unknown>> | null {
  return typeof raw === "object" && raw !== null
    ? (raw as Readonly<Record<string, unknown>>)
    : null;
}

/**
 * The core's answer to a send. Only an accepted message with a reference id is "sent" (the
 * thank-you); anything unexpected counts as failed, so no receipt is ever shown without the relay.
 */
export function parseSubmit(raw: unknown): SendState {
  const data = asRecord(raw);
  if (data === null) return { kind: "failed" };
  switch (data["kind"]) {
    case "accepted":
      return typeof data["reference"] === "string" && REFERENCE.test(data["reference"])
        ? { kind: "sent", reference: data["reference"] }
        : { kind: "failed" };
    case "queued":
      return { kind: "queued" };
    case "cooldown": {
      const wait = data["wait_secs"];
      return {
        kind: "cooldown",
        waitSecs: typeof wait === "number" && wait > 0 ? Math.ceil(wait) : 1,
      };
    }
    default:
      return { kind: "failed" };
  }
}

/**
 * A stored or pushed status (`feedback_status`, `feedback-outbox`): `pending` = still queued,
 * `delivered` = sent with its reference, `expired` = not delivered within 24 h, `rejected` =
 * refused. `null` when the app does not know the message (nothing to show).
 */
export function parseStatus(raw: unknown): SendState | null {
  const data = asRecord(raw);
  if (data === null) return null;
  switch (data["kind"]) {
    case "pending":
      return { kind: "queued" };
    case "delivered":
      return parseSubmit({ kind: "accepted", reference: data["reference"] });
    case "expired":
      return { kind: "expired" };
    case "rejected":
      return { kind: "failed" };
    default:
      return null;
  }
}

/** The event payload `{id, status}` for the message this dialog is waiting on, else `null`. */
export function parseOutboxEvent(raw: unknown, pendingId: string | null): SendState | null {
  const data = asRecord(raw);
  if (data === null || pendingId === null || data["id"] !== pendingId) return null;
  return parseStatus(data["status"]);
}

/** Only these end the wait: the draft is cleared when the relay accepted the message. */
export function isDelivered(state: SendState): boolean {
  return state.kind === "sent";
}

/**
 * Body of the message: the user's text, then only the blocks the user ticked, each exactly as
 * its preview shows it. The reply address travels in its own field, never in the text.
 */
export function feedbackBody(message: FeedbackMessage): string {
  const parts = [message.text.trim()];
  const { diagnostics, attach } = message;
  if (attach.details && diagnostics !== null) {
    parts.push(`Technical details:\n${detailsText(diagnostics)}`);
  }
  if (attach.log && diagnostics !== null && diagnostics.log.length > 0) {
    parts.push(`Log:\n${logText(diagnostics)}`);
  }
  return parts.join("\n\n");
}

/** What the waiting message was sent with, so the reopened dialog shows the same choices. */
interface PendingChoices {
  readonly attach: Attachments;
  readonly reply: ReplyContact;
}

export interface FeedbackDraft {
  readonly category: FeedbackCategory | null;
  readonly text: string;
  /** Id of the message waiting in the outbox for this draft; `null` when none. */
  readonly pendingId: string | null;
  /** The choices of that message; kept only while it waits, never carried to a new one. */
  readonly pendingChoices: PendingChoices | null;
}

export const EMPTY_FEEDBACK: FeedbackDraft = {
  category: null,
  text: "",
  pendingId: null,
  pendingChoices: null,
};

/** The draft once nothing waits for it any more. */
export function withoutPending(draft: FeedbackDraft): FeedbackDraft {
  return { ...draft, pendingId: null, pendingChoices: null };
}

function parseChoices(raw: unknown): PendingChoices | null {
  const data = asRecord(raw);
  const attach = asRecord(data?.["attach"]);
  const reply = asRecord(data?.["reply"]);
  if (attach === null || reply === null) return null;
  return {
    attach: { details: attach["details"] === true, log: attach["log"] === true },
    reply: {
      enabled: reply["enabled"] === true,
      email: typeof reply["email"] === "string" ? reply["email"] : "",
    },
  };
}

function isCategory(value: unknown): value is FeedbackCategory {
  return (CATEGORIES as readonly unknown[]).includes(value);
}

/** Restores a stored draft; anything unexpected falls back to the empty draft. */
export function parseDraft(raw: string | null): FeedbackDraft {
  if (raw === null) return EMPTY_FEEDBACK;
  try {
    const data = JSON.parse(raw) as {
      readonly category?: unknown;
      readonly text?: unknown;
      readonly pendingId?: unknown;
      readonly pendingChoices?: unknown;
    };
    const pendingId =
      typeof data.pendingId === "string" && ID.test(data.pendingId) ? data.pendingId : null;
    return {
      category: isCategory(data.category) ? data.category : null,
      text: typeof data.text === "string" ? data.text : "",
      pendingId,
      pendingChoices: pendingId === null ? null : parseChoices(data.pendingChoices),
    };
  } catch {
    return EMPTY_FEEDBACK;
  }
}

/** `null` = nothing worth keeping, so the stored draft is removed. */
export function serializeDraft(draft: FeedbackDraft): string | null {
  if (draft.category === null && draft.text.trim() === "") return null;
  return JSON.stringify({
    category: draft.category,
    text: draft.text,
    pendingId: draft.pendingId,
    pendingChoices: draft.pendingId === null ? null : draft.pendingChoices,
  });
}
