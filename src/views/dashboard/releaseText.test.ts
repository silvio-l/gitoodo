import { afterEach, describe, expect, it } from "vitest";

import type { ReleaseTemplates } from "../../core/releaseSetup";
import { namedByTemplate, withoutTemplateNames } from "../../core/releaseSetup";
import { setLanguage, t } from "../../i18n";
import core from "../../platform/demo/releaseTemplates.json";
import {
  COMMAND_TEXT,
  coreTask,
  knownTasks,
  localStep,
  SETUP_TASK,
  SETUP_TEXT,
  shownTask,
} from "./releaseText";

const templates = core.templates as ReleaseTemplates;
const known = knownTasks(core.default_task, templates);

afterEach(() => {
  setLanguage("en");
});

describe("core texts by id", () => {
  it("knows a text for every setup, every task and every command step of the core", () => {
    for (const setup of templates.setups) {
      expect(SETUP_TEXT[setup.id]).toBeDefined();
      if (setup.session_task !== undefined) expect(SETUP_TASK[setup.id]).toBeDefined();
      for (const step of setup.steps) {
        if (step.template !== undefined) expect(COMMAND_TEXT[step.template]).toBeDefined();
      }
    }
  });

  it("shows the English core tasks unchanged in English", () => {
    setLanguage("en");
    for (const task of known) expect(t(task.key)).toBe(task.core);
  });

  it("shows a known task translated and hands it back as the core text", () => {
    setLanguage("de");
    const shown = shownTask(core.default_task, known);
    expect(shown).not.toBe(core.default_task);
    expect(coreTask(shown, known)).toBe(core.default_task);
    expect(coreTask(`${shown} `, known)).toBe(core.default_task);
  });

  it("keeps an own task as the person wrote it", () => {
    setLanguage("de");
    expect(shownTask("Nur die Notes schreiben.", known)).toBe("Nur die Notes schreiben.");
    expect(coreTask("Nur die Notes schreiben.", known)).toBe("Nur die Notes schreiben.");
  });

  it("names a command step in the app's language and drops its template id", () => {
    setLanguage("de");
    const desktop = templates.setups.find((s) => s.id === "desktop_app");
    const build = desktop?.steps.find((s) => s.template === "build");
    expect(build).toBeDefined();
    if (build === undefined) return;
    const local = localStep(build);
    expect(local).not.toHaveProperty("template");
    expect(local.kind === "command" ? local.name : null).toBe(t("releaseSetup.stepBuild"));
  });
});

describe("template rule names", () => {
  const bugs = templates.rules.find((r) => r.template === "bugs");

  it("treats an empty or unchanged name as the template's", () => {
    expect(bugs).toBeDefined();
    if (bugs === undefined) return;
    expect(namedByTemplate("bugs", undefined, templates.rules)).toBe("bugs");
    expect(namedByTemplate("bugs", "", templates.rules)).toBe("bugs");
    expect(namedByTemplate("bugs", bugs.name, templates.rules)).toBe("bugs");
    expect(namedByTemplate("bugs", "Unsere Fehler", templates.rules)).toBeNull();
    expect(namedByTemplate(undefined, bugs.name, templates.rules)).toBeNull();
  });

  it("stores template rules without the core's name, renamed ones with theirs", () => {
    if (bugs === undefined) return;
    const renamed = { ...bugs, id: "own", name: "Unsere Fehler" };
    const stored = withoutTemplateNames([bugs, renamed], templates.rules);
    expect(stored[0]).not.toHaveProperty("name");
    expect(stored[1]?.name).toBe("Unsere Fehler");
  });
});
