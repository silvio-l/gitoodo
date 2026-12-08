// Feedback from the phone (#2116): what the person writes, and the three facts the phone adds
// (its app version, its system, app or browser). The desktop writes the technical lines from
// these and sends the message through the same relay and outbox as its feedback dialog
// (crates/core/src/mobile/feedback.rs). Nothing else leaves the phone: no key, no device id, no
// desktop name, no question. Pure, so exactly what is sent is tested without the UI.

import {
  CATEGORIES,
  MAX_MESSAGE_CHARS,
  isValidEmail,
  parseSubmit,
  type FeedbackCategory,
  type SendState,
} from "../views/feedback/model";
import type { FeedbackArgs, Session } from "./client";
import { phoneSystem } from "./model";

export { CATEGORIES as REPORT_CATEGORIES };
export type { FeedbackCategory as ReportCategory, SendState as ReportState };

/** Room the desktop keeps for its technical lines within the relay's limit. */
const DETAILS_ROOM = 300;
export const MAX_REPORT_CHARS = MAX_MESSAGE_CHARS - DETAILS_ROOM;

/** What the person filled in. */
export interface ReportDraft {
  readonly category: FeedbackCategory | null;
  readonly text: string;
  /** A reply address, or empty for an anonymous message. */
  readonly email: string;
}

export const EMPTY_REPORT: ReportDraft = { category: null, text: "", email: "" };

/** What the phone says about itself, shown before sending. */
export interface ReportFacts {
  /** The app's version; `null` in a browser, where the desktop serves the page. */
  readonly version: string | null;
  readonly system: FeedbackArgs["system"];
  readonly client: FeedbackArgs["client"];
}

export function reportFacts(
  kind: "web" | "app",
  version: string | null,
  env: { readonly userAgent: string; readonly touchPoints: number },
): ReportFacts {
  return {
    version: kind === "app" ? version : null,
    system: phoneSystem(env),
    client: kind === "app" ? "app" : "browser",
  };
}

/** Some text, within the limit, and a valid address when one is given. */
export function canSendReport(draft: ReportDraft): boolean {
  const text = draft.text.trim();
  const email = draft.email.trim();
  return (
    text !== "" &&
    Array.from(text).length <= MAX_REPORT_CHARS &&
    (email === "" || isValidEmail(email))
  );
}

/** Exactly the arguments of the `feedback` op: these keys and nothing else. */
export function reportArgs(draft: ReportDraft, facts: ReportFacts, id: string): FeedbackArgs {
  const email = draft.email.trim();
  return {
    id,
    category: draft.category,
    text: draft.text.trim(),
    email: email === "" ? null : email,
    app_version: facts.client === "app" ? facts.version : null,
    system: facts.system,
    client: facts.client,
  };
}

/** Sends the report through the paired desktop; resolves with what the dialog shows. */
export async function sendReport(session: Session, args: FeedbackArgs): Promise<SendState> {
  return parseSubmit(await session.call<unknown>({ op: "feedback", args }));
}
