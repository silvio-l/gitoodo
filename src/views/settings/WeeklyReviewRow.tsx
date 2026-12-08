import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import { SaveFailedBar, Switch, useSave } from "./GeneralPages";

/** The weekly review (#707) on or off; on by default, takes effect from the next week. */
export function WeeklyReviewRow({
  settings,
  onSaved,
}: {
  readonly settings: Settings;
  readonly onSaved: (settings: Settings) => void;
}) {
  const { busy, failed, save, retry } = useSave(onSaved);
  return (
    <li className="settings-toggle" data-testid="settings-weekly-review">
      <Switch
        testId="settings-weekly-review-switch"
        label={t("review.setting")}
        hint={t("review.settingHint")}
        checked={settings.weekly_review ?? true}
        disabled={busy}
        onChange={(on) => {
          save({ ...settings, weekly_review: on });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-weekly-review-error" />}
    </li>
  );
}
