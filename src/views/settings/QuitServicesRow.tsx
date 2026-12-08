import { useEffect, useState } from "react";
import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import { loadVariant } from "../help/variant";
import { QUIT_CHOICES, storedChoice } from "../quit/model";
import { Choices, SaveFailedBar, useSave } from "./GeneralPages";

/**
 * What "Quit" does with the background services (#737): ask, keep them running or stop them too.
 * Store builds have no background services, so the row stays away there.
 */
export function QuitServicesRow({
  settings,
  onSaved,
}: {
  readonly settings: Settings;
  readonly onSaved: (settings: Settings) => void;
}) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const [store, setStore] = useState<boolean | null>(null);
  useEffect(() => {
    let live = true;
    void loadVariant().then((variant) => {
      if (live) setStore(variant.store);
    });
    return () => {
      live = false;
    };
  }, []);
  if (store !== false) return null;
  return (
    <li className="settings-toggle settings-quit" data-testid="settings-quit-services">
      <span className="list-row__text settings-quit__text">
        <span className="list-row__label">{t("quit.settingLabel")}</span>
        <span className="settings-switch__hint">{t("quit.settingHint")}</span>
      </span>
      <Choices
        page="quit-services"
        name={t("quit.settingLabel")}
        options={QUIT_CHOICES.map((c) => ({ value: c.value, label: t(c.label) }))}
        current={storedChoice(settings.quit_services)}
        disabled={busy}
        onPick={(value) => {
          save({ ...settings, quit_services: value });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-quit-services-error" />}
    </li>
  );
}
