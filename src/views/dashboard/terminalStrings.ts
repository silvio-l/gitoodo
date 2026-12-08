// Accessible texts of the xterm helper textarea (#1129): xterm reads them from the static
// `Terminal.strings` (default English), so they are set from the UI language before a terminal
// is created and the screen reader speaks them in the page language.

import { Terminal } from "@xterm/xterm";
import { t } from "../../i18n";

export function applyTerminalStrings(): void {
  Terminal.strings.promptLabel = t("dashboard.termInputLabel");
  Terminal.strings.tooMuchOutput = t("dashboard.termTooMuchOutput");
}
