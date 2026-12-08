import { getSettings } from "../../core/api";
import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import {
  announceSidebarStartup,
  DEFAULT_SIDEBAR_PREFS,
  sidebarPrefsFromSettings,
  withSidebarPrefs,
} from "../sidebar/sidebarPrefs";
import { SaveFailedBar, Switch, useSave } from "./GeneralPages";

/**
 * How the repository sidebar opens (#758): fully collapsed (default) or as it was left. The
 * sidebar writes favourites and folds into the same slot, so the save starts from the file on
 * disk rather than from the page's copy, which may be older.
 */
export function SidebarStartRow({
  settings,
  onSaved,
}: {
  readonly settings: Settings;
  readonly onSaved: (settings: Settings) => void;
}) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const remember = sidebarPrefsFromSettings(settings)?.startup === "remember";
  return (
    <li className="settings-toggle" data-testid="settings-sidebarStart">
      <Switch
        testId="settings-sidebarStart-switch"
        label={t("settings.sidebarStart")}
        hint={t("settings.sidebarStartHint")}
        checked={remember}
        disabled={busy}
        onChange={(on) => {
          const startup = on ? "remember" : "collapsed";
          void getSettings()
            .catch(() => settings)
            .then((fresh) => {
              const prefs = sidebarPrefsFromSettings(fresh) ?? DEFAULT_SIDEBAR_PREFS;
              announceSidebarStartup(startup);
              save(withSidebarPrefs(fresh, { ...prefs, startup }));
            });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-sidebarStart-error" />}
    </li>
  );
}
