// The reminder to reply at the end (#2066): an externally reported issue that is done while its
// reporter got no reply yet. "Reply" opens the reply sheet with the stage "done" and an automatic draft;
// "No reply needed" leaves a note on the issue. Either way the line goes.

import { useState } from "react";
import { replyDismiss, type ReplyReminder } from "../../core/replyApi";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { errorText } from "../detail/errors";
import { ReplyDialog } from "../overview/ReplyDialog";
import { reminderItem, reminderKey, reminderTitle, shownReminders } from "./replyReminderModel";
import { loadReplyReminders, useReplyReminders } from "./replyReminderStore";

function Line({
  reminder,
  busy,
  error,
  onReply,
  onDismiss,
}: {
  readonly reminder: ReplyReminder;
  readonly busy: boolean;
  readonly error: string | null;
  readonly onReply: () => void;
  readonly onDismiss: () => void;
}) {
  return (
    <li className="reply-reminder" data-testid="reply-reminder">
      <p className="reply-reminder__title">{reminderTitle(reminder)}</p>
      <p className="reply-reminder__place">
        <bdi>{`${reminder.repo} #${String(reminder.number)}`}</bdi>
        {reminder.title !== "" && <> · {reminder.title}</>}
      </p>
      <p className="reply-reminder__hint">
        {t(reminder.mail ? "reply.reminderMail" : "reply.reminderForge")}
      </p>
      {error !== null && <ErrorBar message={error} testId="reply-reminder-error" />}
      <div className="reply-reminder__actions">
        <Button variant="primary" onClick={onReply} data-testid="reply-reminder-reply">
          {t("reply.reminderReply")}
        </Button>
        <Button
          variant="secondary"
          busy={busy}
          onClick={onDismiss}
          data-testid="reply-reminder-none"
        >
          {t("reply.reminderNone")}
        </Button>
      </div>
    </li>
  );
}

/** The lines; nothing while no reporter waits. */
export function ReplyReminders() {
  const reminders = useReplyReminders();
  const [settled, setSettled] = useState<ReadonlySet<string>>(() => new Set());
  const [busy, setBusy] = useState<string | null>(null);
  const [errors, setErrors] = useState<Readonly<Record<string, string>>>({});
  const [replying, setReplying] = useState<ReplyReminder | null>(null);

  const shown = shownReminders(reminders, settled);
  if (shown.length === 0 && replying === null) return null;

  const settle = (key: string) => {
    setSettled((s) => new Set([...s, key]));
    loadReplyReminders();
  };

  const dismiss = (reminder: ReplyReminder) => {
    const key = reminderKey(reminder);
    if (busy !== null) return;
    setBusy(key);
    setErrors((e) => Object.fromEntries(Object.entries(e).filter(([k]) => k !== key)));
    replyDismiss({
      account: reminder.account,
      repo: reminder.repo,
      number: reminder.number,
      title: reminder.title,
    }).then(
      () => {
        setBusy(null);
        settle(key);
      },
      (error: unknown) => {
        setBusy(null);
        setErrors((e) => ({
          ...e,
          [key]: t("reply.reminderNoneFailed", { reason: errorText(error) }),
        }));
      },
    );
  };

  return (
    <>
      {shown.length > 0 && (
        <section className="intake-bundle reply-reminders" data-testid="reply-reminders">
          <h3 className="intake-bundle__heading">{t("reply.remindersTitle")}</h3>
          <ul className="intake-bundle__rows">
            {shown.map((reminder) => {
              const key = reminderKey(reminder);
              return (
                <Line
                  key={key}
                  reminder={reminder}
                  busy={busy === key}
                  error={errors[key] ?? null}
                  onReply={() => {
                    setReplying(reminder);
                  }}
                  onDismiss={() => {
                    dismiss(reminder);
                  }}
                />
              );
            })}
          </ul>
        </section>
      )}
      {replying !== null && (
        <ReplyDialog
          item={reminderItem(replying)}
          open={false}
          openPulls={0}
          releases={null}
          onPosted={() => {
            settle(reminderKey(replying));
          }}
          onClose={() => {
            setReplying(null);
          }}
        />
      )}
    </>
  );
}
