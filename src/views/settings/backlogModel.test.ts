import { describe, expect, it } from "vitest";
import type { AdoptionPreview } from "../../core/api";
import { setLanguage } from "../../i18n";
import { BACKLOG_CHOICES, BACKLOG_DEFAULT, backlogEffect } from "./backlogModel";
import { t } from "../../i18n";

const preview: AdoptionPreview = {
  open_issues: 114,
  classified: 4,
  ready: 6,
  approval_questions: 100,
  clarification_questions: 4,
  labelled: 114,
  labels_defined: 11,
  milestones_set: 2,
  addressee: "maintainer",
  per_run: 5,
};

describe("backlogEffect", () => {
  it("offers the choice that writes nothing first", () => {
    expect(BACKLOG_CHOICES[0]).toBe("new");
  });

  it("marks the default choice, and only it, as recommended (#1115)", () => {
    setLanguage("de");
    expect(BACKLOG_DEFAULT).toBe("ask");
    expect(t("setup.backlogAsk")).toContain("(empfohlen)");
    expect(t("setup.backlogNew")).not.toContain("empfohlen");
    setLanguage("en");
    expect(t("setup.backlogAsk")).toContain("(recommended)");
    expect(t("setup.backlogNew")).not.toContain("recommended");
  });

  it("states what each choice writes, with the person asked and the per-run cap", () => {
    setLanguage("en");
    expect(backlogEffect("new", preview)).toMatch(/untouched/);
    expect(backlogEffect("ready", preview)).toContain("110 issues");
    const ask = backlogEffect("ask", preview);
    expect(ask).toContain("6 become ready");
    expect(ask).toContain("104 get a question to @maintainer");
    expect(ask).toContain("at most 5 per run");
  });
});
