import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import type { WorkerModelTable } from "../../core/types";
import { setLanguage } from "../../i18n";
import { WorkerModelRulesSection } from "./WorkerModelRulesSection";

it("shows each agent's five saved choices, including a model its CLI no longer offers", () => {
  setLanguage("en");
  const empty = { size_s: "", size_m: "", size_l: "", ui: "", docs: "" };
  const rules: WorkerModelTable = {
    claude_code: { ...empty, size_s: "sonnet" },
    codex: { ...empty, docs: "retired-model" },
    gemini: empty,
    antigravity: empty,
  };
  const html = renderToStaticMarkup(
    createElement(WorkerModelRulesSection, {
      ai: { language: "app", custom_language: "", worker_model_rules: rules },
      busy: false,
      onChange: () => undefined,
    }),
  );
  for (const agent of Object.keys(rules)) {
    for (const key of Object.keys(empty)) {
      expect(html).toContain(`data-testid="settings-worker-model-rules-${agent}-${key}"`);
    }
  }
  expect(html.match(/value="" selected=""/g)).toHaveLength(18);
  expect(html).toContain('value="sonnet" selected=""');
  expect(html).toContain('disabled="" value="retired-model" selected=""');
});
