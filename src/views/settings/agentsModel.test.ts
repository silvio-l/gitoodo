import { describe, expect, it } from "vitest";
import type { AgentRow } from "../../core/agent";
import type { AgentView } from "../../core/agentUsage";
import type { HostEntry } from "../../core/hostsApi";
import type { AgentKind, AiConfig, DispatcherStatus } from "../../core/types";
import {
  CARDS,
  agentStatus,
  billingHere,
  cardAgents,
  cardOf,
  fallbackChoices,
  fallbackOrder,
  geminiInUse,
  machineLines,
  moveInOrder,
  movedToAntigravity,
  onWorkerMachines,
  placeCards,
  rolesOf,
  sharesToAntigravity,
  withFallbacks,
} from "./agentsModel";
import type { Shares } from "./workerPool";

const row = (
  kind: AgentKind,
  state: AgentRow["state"] = "ready",
  extra: Partial<AgentRow> = {},
): AgentRow => ({ kind, state, version: state === "ready" ? "1.0" : null, fix: null, ...extra });

const NONE: Shares = {
  claude_code: 0,
  codex: 0,
  antigravity: 0,
  gemini: 0,
  opencode: 0,
  pi: 0,
  acp: 0,
};

const ai = (over: Partial<AiConfig> = {}): AiConfig => ({
  language: "app",
  custom_language: "",
  ...over,
});

const steps = (chat: AgentKind, drafting: AgentKind, orchestrator: AgentKind = "claude_code") => ({
  chat,
  drafting,
  orchestrator,
});

describe("Google's agents share one card (#2206)", () => {
  it("puts Gemini CLI on Antigravity's card and lists every other agent once", () => {
    expect(cardOf("gemini")).toBe("antigravity");
    expect(cardOf("codex")).toBe("codex");
    expect(cardAgents("antigravity")).toEqual(["antigravity", "gemini"]);
    expect(CARDS).toEqual(["claude_code", "codex", "antigravity", "opencode", "pi", "acp"]);
  });
});

describe("roles of each agent (#2206)", () => {
  it("names the workers by their pool share and the titles by the chat's agent", () => {
    const shares = { ...NONE, claude_code: 60, codex: 40 };
    const roles = rolesOf(ai({ agents: steps("codex", "antigravity") }), shares);
    expect(roles.get("claude_code")).toEqual(["workers"]);
    expect(roles.get("codex")).toEqual(["workers", "chat", "titles"]);
    expect(roles.get("antigravity")).toEqual(["drafting"]);
    expect(roles.has("gemini")).toBe(false);
  });

  it("takes the orchestrator step's agent for the workers while the pool is unknown", () => {
    const roles = rolesOf(ai({ agents: steps("claude_code", "claude_code", "codex") }), null);
    expect(roles.get("codex")).toEqual(["workers"]);
    expect(roles.get("claude_code")).toEqual(["chat", "drafting", "titles"]);
  });

  it("runs everything on Claude Code without settings", () => {
    expect(rolesOf(undefined, null).get("claude_code")).toEqual([
      "workers",
      "chat",
      "drafting",
      "titles",
    ]);
  });
});

describe("your agents first (#2206)", () => {
  it("shows installed agents as yours and offers the rest collapsed", () => {
    const rows = [
      row("claude_code"),
      row("codex", "not_installed"),
      row("antigravity", "not_installed"),
      row("gemini", "not_installed"),
      row("opencode", "not_logged_in"),
      row("pi", "not_installed"),
      row("acp", "not_installed"),
    ];
    const roles = rolesOf(undefined, { ...NONE, claude_code: 100 });
    const { yours, more } = placeCards(rows, roles);
    expect(yours).toEqual(["claude_code", "opencode"]);
    expect(more).toEqual(["codex", "antigravity", "pi", "acp"]);
  });

  it("orders yours by use: with a role, then ready before signed out, then the usual order", () => {
    const rows = [
      row("claude_code", "not_logged_in"),
      row("codex"),
      row("antigravity"),
      row("gemini", "not_installed"),
      row("opencode"),
      row("pi", "not_logged_in"),
      row("acp", "not_installed"),
    ];
    const roles = rolesOf(ai({ agents: steps("antigravity", "antigravity", "claude_code") }), {
      ...NONE,
      claude_code: 100,
    });
    expect(placeCards(rows, roles).yours).toEqual([
      "antigravity",
      "claude_code",
      "codex",
      "opencode",
      "pi",
    ]);
  });

  it("keeps Google's card when only Gemini CLI is installed", () => {
    const rows = [row("claude_code"), row("antigravity", "not_installed"), row("gemini")];
    const { yours, more } = placeCards(rows, rolesOf(undefined, null));
    expect(yours).toContain("antigravity");
    expect(more).not.toContain("antigravity");
  });

  it("keeps an agent with a role in view though it went missing, so its fix shows", () => {
    const rows = [row("claude_code"), row("codex", "not_installed")];
    const roles = rolesOf(ai({ agents: steps("codex", "claude_code") }), null);
    expect(placeCards(rows, roles).yours).toEqual(["claude_code", "codex"]);
  });
});

describe("status of an agent", () => {
  const view = (over: Partial<AgentView>): AgentView =>
    ({ subscriptionEnded: false, paused: null, ...over }) as AgentView;

  it("says why it cannot run, with the command that fixes it", () => {
    expect(agentStatus(row("codex", "not_logged_in", { fix: "codex login" }), undefined)).toEqual({
      kind: "not_logged_in",
      fix: "codex login",
    });
    expect(agentStatus(undefined, undefined)).toEqual({ kind: "checking" });
  });

  it("names a limit with its end", () => {
    expect(agentStatus(row("codex"), view({ paused: { until: 5000 } }))).toEqual({
      kind: "limit",
      until: 5000,
    });
    expect(agentStatus(row("codex"), view({}))).toEqual({ kind: "ready", version: "1.0" });
  });

  it("explains a Gemini CLI subscription sign-in Google no longer serves", () => {
    const gemini = row("gemini", "ready", { notice: "subscription_ended" });
    expect(agentStatus(gemini, undefined)).toEqual({ kind: "subscription_ended" });
    expect(agentStatus(row("gemini"), view({ subscriptionEnded: true }))).toEqual({
      kind: "subscription_ended",
    });
  });
});

describe("billing of a sign-in", () => {
  const spend = { runs: [], billing: [{ agent: "codex" as const, detected: "api_key" as const }] };

  it("follows the person's choice, else what the login tells", () => {
    expect(billingHere("codex", spend, undefined)).toBe("api_key");
    expect(billingHere("codex", spend, "subscription")).toBe("subscription");
    expect(billingHere("claude_code", spend, "auto")).toBeNull();
    expect(billingHere("claude_code", null, "api_key")).toBe("api_key");
  });
});

describe("the agent on each worker machine (#2206)", () => {
  const host = (name: string, over: Partial<HostEntry> = {}): HostEntry => ({
    name,
    ssh: name,
    max_workers: null,
    agents_off: [],
    checked: {
      agents: [
        { agent: "codex", installed: true, login: "yes", version: "1", ready: true },
        { agent: "claude", installed: true, login: "no", version: "1", ready: false },
        { agent: "antigravity", installed: false, login: "no", version: null, ready: false },
      ],
      checked_at: 1,
    },
    desktop: null,
    desktop_use: { mode: "off" },
    ...over,
  });

  it("says per machine whether the agent is ready, missing, switched off or unchecked", () => {
    const hosts = [
      host("ubu"),
      host("winpc", { agents_off: ["codex"] }),
      host("new", { checked: null }),
    ];
    expect(machineLines("codex", hosts, null)).toEqual([
      { name: "ubu", state: "ready" },
      { name: "winpc", state: "off" },
      { name: "new", state: "unknown" },
    ]);
    expect(machineLines("antigravity", [host("ubu")], null)).toEqual([
      { name: "ubu", state: "not_installed" },
    ]);
    expect(machineLines("claude_code", [host("ubu")], null)).toEqual([
      { name: "ubu", state: "signed_out" },
    ]);
  });

  it("names the sign-in handed on from here and its transfer", () => {
    const status = {
      transferred: { ubu: ["claude_code"] },
      signed_out: { mac: ["claude_code"] },
      login_offer: [{ agent: "claude_code" }],
    } as unknown as DispatcherStatus;
    expect(machineLines("claude_code", [host("ubu"), host("mac")], status)).toEqual([
      { name: "ubu", state: "uses_this" },
      { name: "mac", state: "transfer" },
    ]);
  });

  it("lists no machine for the ACP agent, which runs on this computer only", () => {
    expect(machineLines("acp", [host("ubu")], null)).toEqual([]);
  });

  it("keeps the machine switches of an agent installed or switched off on a machine (#2505)", () => {
    // Installed there: its row shows, though it is not the person's own and has no share.
    expect(onWorkerMachines("codex", [host("ubu")])).toBe(true);
    // Missing there and not switched off: nothing to switch.
    expect(onWorkerMachines("antigravity", [host("ubu")])).toBe(false);
    expect(onWorkerMachines("pi", [host("ubu", { checked: null })])).toBe(false);
    // Switched off earlier, even unchecked since: it can be switched on again.
    expect(onWorkerMachines("pi", [host("ubu", { checked: null, agents_off: ["pi"] })])).toBe(true);
    expect(onWorkerMachines("gemini", [host("ubu", { agents_off: ["gemini"] })])).toBe(true);
    expect(onWorkerMachines("acp", [host("ubu", { agents_off: ["acp"] })])).toBe(false);
  });
});

describe("fallback order per chat role (#2206)", () => {
  const rows = [
    row("claude_code"),
    row("codex"),
    row("antigravity"),
    row("gemini", "not_installed"),
    row("opencode", "not_logged_in"),
    row("pi"),
    row("acp", "not_installed"),
  ];

  it("reads the stored order without the role's own agent and without repeats", () => {
    const config = ai({
      agents: steps("claude_code", "codex"),
      fallbacks: { chat: ["codex", "claude_code", "codex", "pi"], drafting: ["claude_code"] },
    });
    expect(fallbackOrder(config, "chat")).toEqual(["codex", "pi"]);
    expect(fallbackOrder(config, "drafting")).toEqual(["claude_code"]);
    expect(fallbackOrder(undefined, "chat")).toEqual(["pi"]);
  });

  it("offers the installed agents not listed yet", () => {
    const config = ai({
      agents: steps("claude_code", "claude_code"),
      fallbacks: { chat: ["codex"] },
    });
    expect(fallbackChoices(config, "chat", rows)).toEqual(["antigravity", "opencode", "pi"]);
    expect(fallbackChoices(config, "drafting", rows)).toEqual(["codex", "antigravity", "opencode"]);
  });

  it("stores a changed order and drops an empty one", () => {
    const config = ai({ fallbacks: { chat: ["codex"], drafting: ["pi"] } });
    expect(withFallbacks(config, "chat", ["antigravity", "codex"]).fallbacks).toEqual({
      chat: ["antigravity", "codex"],
      drafting: ["pi"],
    });
    expect(withFallbacks(config, "drafting", []).fallbacks).toEqual({
      chat: ["codex"],
      drafting: [],
    });
  });

  it("moves an entry up or down and ignores a move past either end", () => {
    const order: AgentKind[] = ["codex", "antigravity", "pi"];
    expect(moveInOrder(order, 2, -1)).toEqual(["codex", "pi", "antigravity"]);
    expect(moveInOrder(order, 0, 1)).toEqual(["antigravity", "codex", "pi"]);
    expect(moveInOrder(order, 0, -1)).toEqual(order);
    expect(moveInOrder(order, 2, 1)).toEqual(order);
  });
});

describe("from Gemini CLI to Antigravity (#2206)", () => {
  it("moves every role and fallback of Gemini CLI to Antigravity", () => {
    const config = ai({
      agents: steps("gemini", "claude_code", "gemini"),
      fallbacks: { drafting: ["gemini", "antigravity", "codex"] },
    });
    const moved = movedToAntigravity(config);
    expect(moved.agents).toEqual(steps("antigravity", "claude_code", "antigravity"));
    expect(moved.fallbacks).toEqual({ drafting: ["antigravity", "codex"] });
    expect(movedToAntigravity(ai()).fallbacks).toBeUndefined();
  });

  it("adds Gemini CLI's worker share to Antigravity's", () => {
    const shares = { ...NONE, claude_code: 50, gemini: 30, antigravity: 20 };
    expect(sharesToAntigravity(shares)).toEqual({
      ...NONE,
      claude_code: 50,
      antigravity: 50,
    });
  });

  it("knows whether Gemini CLI still has a role", () => {
    expect(geminiInUse(ai(), { ...NONE, claude_code: 100 })).toBe(false);
    expect(geminiInUse(ai(), { ...NONE, claude_code: 70, gemini: 30 })).toBe(true);
    expect(geminiInUse(ai({ agents: steps("claude_code", "gemini") }), null)).toBe(true);
  });
});
