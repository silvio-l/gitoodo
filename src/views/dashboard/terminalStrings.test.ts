import { describe, expect, it } from "vitest";
import { Terminal } from "@xterm/xterm";
import { setLanguage, t } from "../../i18n";
import { applyTerminalStrings } from "./terminalStrings";

describe("terminal accessible strings (#1129)", () => {
  it("follow the UI language", () => {
    setLanguage("de");
    applyTerminalStrings();
    expect(Terminal.strings.promptLabel).toBe("Terminaleingabe");
    setLanguage("en");
    applyTerminalStrings();
    expect(Terminal.strings.promptLabel).toBe(t("dashboard.termInputLabel"));
    expect(Terminal.strings.promptLabel).toBe("Terminal input");
  });
});
