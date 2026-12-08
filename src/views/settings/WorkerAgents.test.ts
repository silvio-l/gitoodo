import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";

import type { AgentRow } from "../../core/agent";
import type { AgentKind } from "../../core/types";
import { LANGS, setLanguage, t, type Lang } from "../../i18n";
import { WorkerAgents } from "./WorkerAgents";
import type { Shares } from "./workerPool";

const shares = (given: Partial<Shares>): Shares => ({
  claude_code: 0,
  codex: 0,
  antigravity: 0,
  gemini: 0,
  opencode: 0,
  pi: 0,
  acp: 0,
  ...given,
});

const row = (kind: AgentKind, state: AgentRow["state"] = "ready"): AgentRow => ({
  kind,
  state,
  version: null,
  fix: null,
});

function render(pool: Shares, rows: readonly AgentRow[], kinds: readonly AgentKind[]): string {
  return renderToStaticMarkup(
    createElement(WorkerAgents, {
      shares: pool,
      rows,
      ai: undefined,
      redistribute: true,
      busy: false,
      kinds,
      onShares: () => undefined,
      onModel: () => undefined,
    }),
  );
}

const ID = "settings-worker-agents";

describe("a ready agent at 0 % (#2504)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it.each(LANGS)("says it gets no workers and offers its way back (%s)", (lang: Lang) => {
    setLanguage(lang);
    const html = render(
      shares({ codex: 30, antigravity: 30, pi: 40 }),
      [row("claude_code"), row("codex"), row("antigravity"), row("pi")],
      ["claude_code", "codex", "antigravity", "pi"],
    );
    expect(html).toContain(`data-testid="${ID}-claude_code-idle"`);
    expect(html).toContain(t("settings.workerPoolIdle"));
    if (lang === "de") expect(html).toContain("Bekommt keine Worker: Anteil 0 %");
    expect(html).toContain(t("settings.workerPoolComeback", { share: "25" }));
    // The agents with a share show no such note.
    expect(html).not.toContain(`${ID}-codex-idle`);
  });

  it("shows nothing for an agent that is not ready or still being checked", () => {
    const html = render(
      shares({ claude_code: 100 }),
      [row("claude_code"), row("codex", "not_logged_in")],
      ["claude_code", "codex", "pi"],
    );
    expect(html).not.toContain("-idle");
  });
});
