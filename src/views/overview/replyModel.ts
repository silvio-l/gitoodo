// Replying to an external reporter (#1853), the pure part: where the work stands as facts for the
// AI, and the release the issue is planned in.

import type { PlannedRelease } from "../../core/types";
import type { ReplyRelease, ReplyStage } from "../../core/replyApi";
import { t, type MessageKey } from "../../i18n";
import type { RepoItem } from "./repoItems";

/** Stages in the order the picker lists them. */
export const REPLY_STAGES: readonly ReplyStage[] = [
  "new",
  "triaged",
  "in_progress",
  "in_review",
  "merged",
  "done",
  "not_planned",
];

/** Labels that say the issue was looked at and accepted as work: ready, a priority or a type. */
function triaged(labels: readonly string[]): boolean {
  return labels.some((label) => {
    const name = label.toLowerCase();
    const last = name.split(/[:/]/).pop() ?? name;
    return last === "ready" || /^(priority|prio|type|kind)\b/.test(name);
  });
}

/**
 * Where the work on the issue stands: closed is done, a merged release item is merged, a running
 * worker or an open pull means in progress or in review, a ready or prioritised issue is triaged.
 */
export function replyStage(
  item: Pick<RepoItem, "bucket" | "status" | "labels">,
  open: boolean,
  openPulls: number,
  releaseState: string | null,
): ReplyStage {
  if (!open) return "done";
  if (releaseState === "merged") return "merged";
  if (item.bucket === "review" || item.status === "in_review" || openPulls > 0) return "in_review";
  if (item.bucket === "inProgress" || releaseState === "in-progress") return "in_progress";
  if (triaged(item.labels)) return "triaged";
  return "new";
}

/** The open release `number` is planned in, with its state there; `null` outside every release. */
export function replyRelease(
  releases: readonly PlannedRelease[] | null,
  number: number,
): { readonly release: ReplyRelease; readonly state: string } | null {
  for (const planned of releases ?? []) {
    const item = planned.items.find((i) => i.number === number && i.repo === undefined);
    if (item !== undefined) {
      return {
        release: { version: planned.title, due: planned.due ?? null, shipped: false },
        state: item.state,
      };
    }
  }
  return null;
}

export const STAGE_KEY: Readonly<Record<ReplyStage, MessageKey>> = {
  new: "reply.stageNew",
  triaged: "reply.stageTriaged",
  in_progress: "reply.stageInProgress",
  in_review: "reply.stageInReview",
  merged: "reply.stageMerged",
  done: "reply.stageDone",
  not_planned: "reply.stageNotPlanned",
};

/** The repository and number of an origin for display: `owner/name#164`; an e-mail address. */
export function originRef(origin: { readonly url: string; readonly number: number }): string {
  if (origin.url.toLowerCase().startsWith("mailto:")) return origin.url.slice("mailto:".length);
  try {
    const url = new URL(origin.url);
    const path = url.pathname
      .replace(/\/(-\/)?(issues|pulls?|merge_requests)\/\d+$/, "")
      .replace(/^\//, "");
    const parts = path.split("/");
    const repo = parts.length > 2 && !origin.url.includes("/-/") ? parts.slice(-2).join("/") : path;
    return `${url.host}/${repo}#${String(origin.number)}`;
  } catch {
    return origin.url;
  }
}

/**
 * The longest `mailto:` link handed to the mail program. Mail programs and the systems between
 * cut or refuse longer ones (about 2000 characters on Windows and in common mail programs).
 */
export const MAX_MAILTO = 1900;

/** `text` for a `mailto:` field (RFC 6068): UTF-8 percent-encoded, line breaks as CRLF. */
function mailField(text: string): string {
  return encodeURIComponent(text.replace(/\r?\n/g, "\r\n"));
}

/**
 * The `mailto:` link of a reply (#2066): address, subject and body. When the body would make it
 * longer than `max`, the link carries only the subject (`withBody` false): the reply then goes by
 * the clipboard, and the sheet says so.
 */
export function mailtoLink(
  address: string,
  subject: string,
  body: string,
  max = MAX_MAILTO,
): { readonly url: string; readonly withBody: boolean } {
  const to = encodeURIComponent(address.trim()).replace(/%40/g, "@");
  const head = `mailto:${to}?subject=${mailField(subject.trim())}`;
  const full = `${head}&body=${mailField(body.trim())}`;
  return full.length <= max ? { url: full, withBody: true } : { url: head, withBody: false };
}

/** The longest subject the AI may write (`MAX_SUBJECT_CHARS` in the core). */
export const MAX_SUBJECT = 120;

/**
 * The subject of an e-mail reply without the AI: the issue's title in the app language, the
 * language of the start texts, cut to a short line.
 */
export function mailSubject(title: string): string {
  const line = title.replace(/\s+/g, " ").trim();
  const cut = line.length > MAX_SUBJECT ? `${line.slice(0, MAX_SUBJECT - 1).trimEnd()}…` : line;
  return t("reply.mailSubjectText", { title: cut });
}

/**
 * The subject after a draft (#2066): the AI's, written in the reporter's language like the reply,
 * when it wrote a usable one; else the app's own.
 */
export function draftSubject(fromAi: string | null, title: string): string {
  const line = fromAi?.replace(/\s+/g, " ").trim() ?? "";
  // Code points, as the core counts `chars()`.
  return line !== "" && Array.from(line).length <= MAX_SUBJECT ? line : mailSubject(title);
}
