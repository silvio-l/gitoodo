import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { trayCounterTexts } from "./trayCounter";

describe("trayCounterTexts (#1332)", () => {
  it("names the menu bar on macOS", () => {
    expect(trayCounterTexts("MacIntel")).toEqual({
      hint: "settings.viewsHint",
      label: "settings.viewCounter",
    });
  });

  it("names the icon tooltip on Windows, which shows no number at the icon", () => {
    const texts = trayCounterTexts("Win32");
    expect(texts).toEqual({
      hint: "settings.viewsHintWindows",
      label: "settings.viewCounterWindows",
    });
    expect(t(texts.label)).toMatch(/tooltip/i);
    expect(t(texts.hint)).toMatch(/tooltip/i);
  });

  it("keeps the taskbar texts elsewhere", () => {
    expect(trayCounterTexts("Linux x86_64")).toEqual({
      hint: "settings.viewsHintOther",
      label: "settings.viewCounterOther",
    });
  });
});
