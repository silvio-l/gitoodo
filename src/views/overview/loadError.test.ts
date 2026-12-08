import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { loadErrorText } from "./loadError";

describe("loadErrorText", () => {
  it("names a load cause and never the send texts", () => {
    for (const kind of ["forge_unreachable", "token_forbidden", "token_rejected", "x"]) {
      const text = loadErrorText({ kind });
      expect(text).not.toMatch(/Senden|Sending|Text|text/);
    }
    expect(loadErrorText({ kind: "forge_unreachable" })).toBe(t("repoItems.sheetLoadUnreachable"));
    expect(loadErrorText("boom")).toBe(t("repoItems.sheetLoadOther"));
  });
});
