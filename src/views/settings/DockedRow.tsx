import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import { SaveFailedBar, Switch, useSave } from "./GeneralPages";
import { isMacPlatform } from "./shortcut";

const MAC = isMacPlatform(navigator.platform);

/** Label of the docking switch: the menu bar on macOS, the taskbar elsewhere. */
export function dockedLabel(): string {
  return t(MAC ? "settings.docked" : "settings.dockedOther");
}

/**
 * The window docked to the tray icon instead of the regular window; off by default. Switching it
 * off turns the panel into the regular window at once; switching it on docks the window the next
 * time it is closed (`window_mode::set_docked`).
 */
export function DockedRow({
  settings,
  onSaved,
}: {
  readonly settings: Settings;
  readonly onSaved: (settings: Settings) => void;
}) {
  const { busy, failed, save, retry } = useSave(onSaved);
  return (
    <li className="settings-toggle" data-testid="settings-docked">
      <Switch
        testId="settings-docked-switch"
        label={dockedLabel()}
        hint={t(MAC ? "settings.dockedHint" : "settings.dockedHintOther")}
        checked={settings.docked === true}
        disabled={busy}
        onChange={(on) => {
          save({ ...settings, docked: on });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-docked-error" />}
    </li>
  );
}
