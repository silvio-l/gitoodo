// The window's answer marks follow the core's (#1873): an answer from any client (this window,
// the tray, a paired phone) reaches every window as an `answered` event with the core's mark
// after the change, so a question answered on the phone leaves the desktop list at once and a
// failed post brings it back everywhere.

import type { AnswerEvent, AnsweredBy, CmdError } from "../core/types";
import { t } from "../i18n";

/** Answer marks: item key → time of the answer (unix ms). */
export type Marks = ReadonlyMap<string, number>;

export function markKey(account: string, repo: string, number: number): string {
  return `${account}\u0000${repo}#${String(number)}`;
}

/** `marks` with the core's mark of the event's item: set, or removed when it is open again. */
export function applyAnswerEvent(marks: Marks, event: AnswerEvent): Marks {
  const key = markKey(event.account, event.repo, event.number);
  if (event.at === null) {
    if (!marks.has(key)) return marks;
    const next = new Map(marks);
    next.delete(key);
    return next;
  }
  const parsed = Date.parse(event.at);
  const at = Number.isNaN(parsed) ? Date.now() : parsed;
  if (marks.get(key) === at) return marks;
  return new Map(marks).set(key, at);
}

/**
 * What the window says about an answer from another client: a phone's answer arrived or failed,
 * or the phone closed or finished the item (#1876). The window's own answers have their own
 * notes ("sent", "not sent").
 */
export function answerNotice(event: AnswerEvent): string | null {
  if (event.by.via !== "phone") return null;
  const device = event.by.name;
  switch (event.state) {
    case "answered":
      return doneNotice(event.action, device);
    case "failed":
      return t("detail.phoneSendFailed", { device });
    case "sending":
      return null;
  }
}

function doneNotice(action: AnswerEvent["action"], device: string): string {
  switch (action) {
    case "close":
      return t("detail.closedOnPhone", { device });
    case "done":
      return t("detail.doneOnPhone", { device });
    case "hand_back":
      return t("detail.handedBackOnPhone", { device });
    case "answer":
    case undefined:
      return t("detail.answeredOnPhone", { device });
  }
}

/** "Already answered …", naming where the first answer came from. */
export function alreadyAnsweredText(by: AnsweredBy): string {
  switch (by.via) {
    case "computer":
      return t("detail.alreadyAnsweredComputer");
    case "phone":
      return t("detail.alreadyAnsweredPhone", { device: by.name });
    case "forge":
      return t("detail.alreadyAnsweredForge");
  }
}

/** Where the first answer came from when `error` is the core's `already_answered`; else `null`. */
export function alreadyAnsweredBy(error: unknown): AnsweredBy | null {
  if (typeof error !== "object" || error === null) return null;
  const err = error as Partial<CmdError>;
  if (err.kind !== "already_answered") return null;
  if (err.reason === "phone") return { via: "phone", name: err.device ?? "" };
  if (err.reason === "forge") return { via: "forge" };
  return { via: "computer" };
}
