// ⌘F and "/" focus the settings search (#1365): its input must use the same search.focus handler
// as SearchField, which skips the key while a dialog that does not hold the field is open.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const groups = readFileSync(new URL("./SettingsGroups.tsx", import.meta.url), "utf8");
const field = readFileSync(new URL("../../ui/SearchField.tsx", import.meta.url), "utf8");

describe("settings search focus key (#1365)", () => {
  it("registers the shared search.focus handler and binds the input ref", () => {
    expect(groups).toMatch(/useSearchFocusKey\(searchInput\)/);
    expect(groups).toMatch(/id="settings-search"\s+ref=\{searchInput\}/);
  });

  it("keeps the dialog guard in the shared handler", () => {
    expect(field).toContain('querySelectorAll("dialog[open]")');
    expect(field).toMatch(/useSearchFocusKey\(input\)/);
  });
});
