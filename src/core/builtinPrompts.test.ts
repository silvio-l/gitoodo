import { afterEach, expect, it, vi } from "vitest";
import { LANGS, setLanguage, t, tables } from "../i18n";
import { promptAddAll } from "./promptsApi";
import { addExamples } from "../views/prompts/examples";
import { presetJob } from "../views/settings/automations";
import { commandMessage } from "../views/dashboard/triggers";
import { DAILY_PROMPT, LIBRARY_PROMPTS, WAITING_PROMPT } from "./builtinPrompts";

vi.mock("./promptsApi", () => ({
  promptAddAll: vi.fn().mockResolvedValue({
    prompts: [],
    added: { added: 5, duplicates: 0, skipped: 0 },
  }),
}));

afterEach(() => {
  setLanguage("en");
  vi.clearAllMocks();
});

it.each(LANGS)("sends English built-in prompts with the %s UI", async (language) => {
  setLanguage(language);
  await addExamples();
  const drafts = vi.mocked(promptAddAll).mock.calls[0]?.[0];
  expect(drafts?.map((draft) => draft.text)).toEqual(Object.values(LIBRARY_PROMPTS));
  expect(drafts?.[0]?.title).toBe(t("prompts.exReviewTitle"));
  expect(drafts?.[0]?.tags).toEqual([t("prompts.exReviewTag")]);
  expect(presetJob("daily", []).prompt).toBe(DAILY_PROMPT);
  expect(commandMessage("waiting", "", { repos: [], focus: null, files: {}, hosts: [] })).toBe(
    WAITING_PROMPT,
  );
});

it("keeps built-in instructions out of the translation catalogue", () => {
  for (const table of Object.values(tables)) {
    for (const key of Object.keys(LIBRARY_PROMPTS)) {
      expect(table.prompts).not.toHaveProperty(key);
    }
    expect(table.automations).not.toHaveProperty("promptDaily");
    expect(table.chatTriggers).not.toHaveProperty("starterWaitingPrompt");
  }
});
