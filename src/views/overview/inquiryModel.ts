// A reply to any inquiry (#2368), the pure part: how the reply goes out for each kind of inquiry,
// what the reply answers, and the description of a task created from the inquiry, which carries
// the source, the quote and the machine-read `Extern:` line, so the reminder to reply at the end
// (#2066) finds the person again. Pure, so every rule is tested without the dialog.

import type { InquiryContext } from "../../core/replyApi";
import { t, type MessageKey } from "../../i18n";

/** How the reply leaves Gitoodo. */
export type InquiryOutput =
  /** An account reaches the linked item: Gitoodo posts after a confirmation. */
  | "post"
  /** A forge link no account reaches: copy, open the item, then mark it as posted. */
  | "copy_open"
  /** An e-mail: subject, copy and open the mail program. */
  | "mail"
  /** Any other text: copy. */
  | "copy";

export function inquiryOutput(context: InquiryContext): InquiryOutput {
  if (context.kind === "mail" && context.target?.origin.email != null) return "mail";
  if (context.kind === "forge" && context.target !== null) {
    return context.target.poster === null ? "copy_open" : "post";
  }
  return "copy";
}

/** What the reply answers: the newest comment when it is the inquiry, else the inquiry's text. */
export function answeredText(
  context: InquiryContext,
  latest: boolean,
): { readonly author: string | null; readonly text: string } {
  const comments = context.source.comments;
  const last = comments[comments.length - 1];
  if (latest && last !== undefined) {
    return { author: last.author === "" ? null : last.author, text: last.body };
  }
  return { author: context.source.reporter, text: context.source.text };
}

/** The longest quote a new task carries; the rest stays at the source. */
export const MAX_QUOTE = 3000;

/** `text` as a Markdown quote, cut to `MAX_QUOTE`. */
export function quoted(text: string): string {
  const clean = text.replace(/\r\n/g, "\n").trim();
  const cut = clean.length > MAX_QUOTE ? `${clean.slice(0, MAX_QUOTE - 1).trimEnd()}…` : clean;
  return cut
    .split("\n")
    .map((line) => (line.trim() === "" ? ">" : `> ${line}`))
    .join("\n");
}

const SOURCE_KEY: Readonly<Record<InquiryContext["kind"], MessageKey>> = {
  forge: "inquiry.taskFromForge",
  mail: "inquiry.taskFromMail",
  text: "inquiry.taskFromText",
};

/**
 * The description of a task created from the inquiry: where it came from, the quote, and for a
 * forge link or an e-mail the line "Reported externally by …" (in the app language, which the
 * core reads in all six) with the machine-read `Extern: <url>` or `Extern: mailto:<address>`
 * (`reply::origin`), so the reminder to reply at the end greets the person when the task is done.
 */
export function taskSeed(context: InquiryContext, latest: boolean): string {
  const { author, text } = answeredText(context, latest);
  const origin = context.target?.origin ?? null;
  const parts = [t(SOURCE_KEY[context.kind]), quoted(text)];
  const lines: string[] = [];
  if (origin !== null && (context.kind === "forge" || context.kind === "mail")) {
    const name = context.kind === "mail" ? context.source.reporter : (author ?? origin.reporter);
    if (name !== null && name.trim() !== "") {
      lines.push(t("inquiry.reportedBy", { reporter: name.trim().replace(/^@/, "") }));
    }
    if (context.kind === "forge") lines.push(`Extern: ${origin.url}`);
    else if (origin.email != null) lines.push(`Extern: mailto:${origin.email}`);
  }
  if (lines.length > 0) parts.push(lines.join("\n"));
  return parts.filter((p) => p.trim() !== "").join("\n\n");
}

/** The subject of an e-mail reply without the AI's: `Re: ` and the inquiry's subject. */
export function replySubject(subject: string | null): string {
  const line = subject?.replace(/\s+/g, " ").trim() ?? "";
  if (line === "") return "";
  return /^(re|aw|antw|sv|r)\s*:/i.test(line) ? line : `Re: ${line}`;
}
