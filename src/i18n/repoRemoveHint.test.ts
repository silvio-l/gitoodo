import { describe, expect, it } from "vitest";

import { LANGS, tIn } from "./index";

/** #1316: the removal dialog's recovery hint must not name a control that does not exist. */
describe("repo removal recovery hint (#1316)", () => {
  it.each(LANGS)("does not quote the non-existent add-repos button in %s", (lang) => {
    const hint = tIn(lang, "repoRemove.pointBack");
    const add = tIn(lang, "repoDetail.add");
    expect(hint).not.toMatch(/[„“«]/);
    expect(hint).not.toContain(add);
  });

  it("names the real step in German", () => {
    expect(tIn("de", "repoRemove.pointBack")).toContain("Einstellungen › Repos wieder einschalten");
  });
});
