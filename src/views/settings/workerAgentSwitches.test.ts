import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import type { AgentRow } from "../../core/agent";
import type { HostEntry } from "../../core/hostsApi";
import type { AgentKind } from "../../core/types";
import { setLanguage, t } from "../../i18n";
import { WorkerAgents } from "./WorkerAgents";
import type { Shares } from "./workerPool";

const SHARES: Shares = {
  claude_code: 60,
  codex: 40,
  antigravity: 0,
  gemini: 0,
  opencode: 0,
  pi: 0,
  acp: 0,
};

const ROWS: readonly AgentRow[] = [
  { kind: "claude_code", state: "ready", version: "2.1.0", fix: null },
  { kind: "codex", state: "ready", version: "0.170.0", fix: null },
  { kind: "antigravity", state: "ready", version: "1.0.0", fix: null },
  { kind: "gemini", state: "not_logged_in", version: null, fix: "gemini" },
  { kind: "acp", state: "ready", version: null, fix: null },
];

const HOSTS: readonly HostEntry[] = [
  {
    name: "buildbox",
    ssh: "dev@buildbox.local",
    agents_off: ["codex"],
    checked: {
      checked_at: 1_700_000_000,
      agents: [
        { agent: "claude", installed: true, login: "yes", version: "2.1.0", ready: true },
        { agent: "codex", installed: true, login: "yes", version: "0.170.0", ready: true },
      ],
    },
    max_workers: null,
    desktop: null,
    desktop_use: { mode: "off" },
  },
  {
    name: "hpbox",
    ssh: "dev@hpbox.local",
    agents_off: [],
    checked: {
      checked_at: 1_700_000_000,
      agents: [
        { agent: "claude", installed: true, login: "yes", version: "2.1.0", ready: true },
        { agent: "codex", installed: false, login: "no", version: null, ready: false },
      ],
    },
    max_workers: null,
    desktop: null,
    desktop_use: { mode: "off" },
  },
];

function switchMarkup(html: string, testId: string): string {
  const match = new RegExp(`<input[^>]*data-testid="${testId}"[^>]*>`).exec(html);
  if (match === null) throw new Error(`missing switch ${testId}`);
  return match[0];
}

function render(overrides?: {
  readonly shares?: Shares;
  readonly kinds?: readonly AgentKind[];
  readonly hosts?: readonly HostEntry[];
  readonly hostBusy?: ReadonlySet<string>;
}) {
  return renderToStaticMarkup(
    createElement(WorkerAgents, {
      shares: overrides?.shares ?? SHARES,
      rows: ROWS,
      ai: undefined,
      redistribute: true,
      busy: false,
      ...(overrides?.hostBusy === undefined ? {} : { hostBusy: overrides.hostBusy }),
      kinds: overrides?.kinds ?? ["claude_code", "codex", "antigravity", "gemini", "acp"],
      hosts: overrides?.hosts ?? HOSTS,
      onShares: () => undefined,
      onModel: () => undefined,
      onHostAgentToggle: () => undefined,
    }),
  );
}

beforeEach(() => {
  setLanguage("en");
});

describe("WorkerAgents unified controls (#2505)", () => {
  it("renders a gets-workers switch per agent matching its share and readiness", () => {
    const html = render();
    expect(switchMarkup(html, "settings-worker-agents-claude_code-enabled")).toContain("checked");
    expect(switchMarkup(html, "settings-worker-agents-claude_code-enabled")).toContain(
      'aria-disabled="false"',
    );
    expect(switchMarkup(html, "settings-worker-agents-antigravity-enabled")).not.toContain(
      "checked",
    );
    expect(switchMarkup(html, "settings-worker-agents-antigravity-enabled")).toContain(
      'aria-disabled="false"',
    );
    // Unready agent at 0% cannot be toggled on until ready.
    expect(switchMarkup(html, "settings-worker-agents-gemini-enabled")).not.toContain("checked");
    expect(switchMarkup(html, "settings-worker-agents-gemini-enabled")).toContain(
      'aria-disabled="true"',
    );
  });

  it("disables switching off the only ready agent", () => {
    const html = render({
      shares: { ...SHARES, claude_code: 100, codex: 0 },
      kinds: ["claude_code"],
    });
    expect(switchMarkup(html, "settings-worker-agents-claude_code-enabled")).toContain("checked");
    expect(switchMarkup(html, "settings-worker-agents-claude_code-enabled")).toContain(
      'aria-disabled="true"',
    );
  });

  it("renders expandable per-machine switches for non-ACP agents when hosts exist", () => {
    const html = render();
    expect(html).toContain('data-testid="settings-worker-agents-claude_code-machines"');
    expect(html).toContain("Worker machines (2 of 2 on)");
    expect(html).toContain("Worker machines (1 of 2 on)");
    expect(switchMarkup(html, "settings-worker-agents-claude_code-machine-buildbox")).toContain(
      "checked",
    );
    expect(switchMarkup(html, "settings-worker-agents-codex-machine-buildbox")).not.toContain(
      "checked",
    );
    expect(switchMarkup(html, "settings-worker-agents-codex-machine-hpbox")).toContain("checked");
    // ACP runs only locally, never on remote worker machines.
    expect(html).not.toContain('data-testid="settings-worker-agents-acp-machines"');
  });

  it("locks the switches of every machine still saving, not only the last one", () => {
    const html = render({ hostBusy: new Set(["buildbox", "hpbox"]) });
    for (const slug of ["buildbox", "hpbox"]) {
      expect(
        switchMarkup(html, `settings-worker-agents-claude_code-machine-${slug}`),
        slug,
      ).toContain('aria-disabled="true"');
    }
    const one = render({ hostBusy: new Set(["buildbox"]) });
    expect(switchMarkup(one, "settings-worker-agents-claude_code-machine-hpbox")).toContain(
      'aria-disabled="false"',
    );
  });

  it("omits the expandable machine section when there are no remote hosts", () => {
    const html = render({ hosts: [] });
    expect(html).not.toContain('data-testid="settings-worker-agents-claude_code-machines"');
  });

  it("renders cleanly in all six languages", () => {
    for (const lang of ["de", "en", "es", "ar", "hi", "zh-Hans"] as const) {
      setLanguage(lang);
      const html = render();
      expect(html, lang).toContain(t("agentsPage.workerGetsWorkers", { agent: "Claude Code" }));
      expect(html, lang).toContain(t("agentsPage.workerMachinesSummary", { on: 2, total: 2 }));
      expect(html, lang).toContain(t("agentsPage.workerMachinesSummary", { on: 1, total: 2 }));
    }
  });
});
