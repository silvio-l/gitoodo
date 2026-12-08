import { useState } from "react";
import { notificationPermission, type NotificationPermission } from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";

/**
 * Notifications not allowed yet (macOS, undecided): Gitoodo never asks by itself, not at start and
 * not before a notification (#1215). The system prompt appears only on this button; until then
 * nothing is posted. `onAnswer` gets the system's answer.
 */
export function NotifyAllowHint({
  testId,
  onAnswer,
}: {
  readonly testId: string;
  readonly onAnswer: (permission: NotificationPermission) => void;
}) {
  const [busy, setBusy] = useState(false);
  const allow = () => {
    setBusy(true);
    notificationPermission()
      .then(onAnswer, () => {
        onAnswer("unknown");
      })
      .finally(() => {
        setBusy(false);
      });
  };
  return (
    <div className="settings-hint" data-testid={testId}>
      <p className="settings-hint__title">{t("permissions.notifyUndecidedTitle")}</p>
      <p className="settings-hint__text">{t("permissions.notifyUndecidedText")}</p>
      <div className="wizard-actions wizard-actions--start">
        <Button
          variant="primary"
          onClick={allow}
          busy={busy}
          aria-busy={busy}
          data-testid={`${testId}-allow`}
        >
          {t("permissions.notifyAllow")}
        </Button>
      </div>
    </div>
  );
}
