import { useEffect, useState } from "react";
import { getSettings } from "../../core/api";
import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import { SaveFailedBar, Switch, useSave } from "../settings/GeneralPages";

/**
 * "Update automatically" (#1569) in Settings → About, only where the app updates itself. On by
 * default; switching it here also counts as having read the explanation, so the notice goes.
 */
export function AutoUpdateSwitch() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const { busy, failed, save, retry } = useSave(setSettings);
  useEffect(() => {
    getSettings().then(setSettings, () => {
      setSettings(null);
    });
  }, []);
  if (settings === null) return null;
  return (
    <div className="about__auto-update" data-testid="settings-auto-update">
      <Switch
        testId="settings-auto-update-switch"
        label={t("selfUpdate.auto")}
        hint={t("selfUpdate.autoHint")}
        checked={settings.auto_update ?? true}
        disabled={busy}
        onChange={(on) => {
          save({ ...settings, auto_update: on, auto_update_explained: true });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-auto-update-error" />}
    </div>
  );
}
