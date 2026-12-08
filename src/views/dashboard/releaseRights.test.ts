import { afterEach, describe, expect, it } from "vitest";

import { setLanguage } from "../../i18n";
import { refusalText } from "./ReleaseRunDialogs";

describe("a release refused for missing token rights (#1139)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("names every missing right in the person's language and where to replace the token", () => {
    setLanguage("en");
    const text = refusalText({
      reason: "missing_rights",
      rights: [
        { key: "rights.issues", need: "the token scope write:issue" },
        { key: "rights.releases", need: "the token scope write:repository" },
      ],
    });
    expect(text).toBe(
      "The token lacks rights this release needs: change releases and issues, create tags and releases. Nothing was changed; replace the token in Settings → Accounts & repositories.",
    );
    // The German wording is checked in src/i18n; here only that the right is named.
    setLanguage("de");
    const german = refusalText({
      reason: "missing_rights",
      rights: [{ key: "rights.releases", need: "x" }],
    });
    expect(german).toContain("Tags und Releases anlegen");
    expect(german).not.toContain("x");
  });
});
