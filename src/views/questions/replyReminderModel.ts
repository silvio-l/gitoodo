// The reminder to reply at the end (#2066), the pure part: a done, externally reported issue whose
// reporter got no reply yet, as a line of "Asked of me" and as the issue the reply sheet opens.

import type { ReplyReminder } from "../../core/replyApi";
import { t } from "../../i18n";
import type { RepoItem } from "../overview/repoItems";

/** Identifies a reminder in the list. */
export function reminderKey(reminder: Pick<ReplyReminder, "account" | "repo" | "number">): string {
  return `${reminder.account}/${reminder.repo}#${String(reminder.number)}`;
}

/** "Reply to Ana Lima pending"; an address alone is no name to show, but still says who. */
export function reminderTitle(reminder: Pick<ReplyReminder, "reporter">): string {
  const reporter = reminder.reporter?.trim() ?? "";
  return reporter === "" ? t("reply.reminderTitleAnon") : t("reply.reminderTitle", { reporter });
}

/**
 * The issue the reply sheet opens: closed (so the stage is "done"), no labels or pulls known; the
 * sheet reads the issue itself again.
 */
export function reminderItem(reminder: ReplyReminder): RepoItem {
  return {
    id: `i:${String(reminder.number)}`,
    kind: "issue",
    account: reminder.account,
    repo: reminder.repo,
    number: reminder.number,
    title: reminder.title,
    url: "",
    labels: [],
    body: "",
    assignees: [],
    bucket: "closed",
    status: null,
    updated: reminder.since * 1000,
    checks: null,
    score: 0,
  };
}

/** The reminders still shown: the due ones without those the person just settled here. */
export function shownReminders(
  reminders: readonly ReplyReminder[],
  settled: ReadonlySet<string>,
): readonly ReplyReminder[] {
  return reminders.filter((r) => r.state === "due" && !settled.has(reminderKey(r)));
}
