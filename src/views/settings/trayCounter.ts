import type { MessageKey } from "../../i18n";

/** Where a view's tray counter shows, by platform (#1332). */
export interface TrayCounterTexts {
  hint: MessageKey;
  label: MessageKey;
}

/**
 * Texts of the views page for the tray counter. macOS shows the number next to the menu bar
 * icon, Windows has no tray title and names the count only in the icon's tooltip (#1332), other
 * systems show it as the indicator's label.
 */
export function trayCounterTexts(platform: string): TrayCounterTexts {
  const name = platform.toLowerCase();
  if (name.includes("mac")) return { hint: "settings.viewsHint", label: "settings.viewCounter" };
  if (name.startsWith("win")) {
    return { hint: "settings.viewsHintWindows", label: "settings.viewCounterWindows" };
  }
  return { hint: "settings.viewsHintOther", label: "settings.viewCounterOther" };
}
