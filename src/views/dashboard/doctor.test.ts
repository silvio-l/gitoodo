import { describe, expect, it } from "vitest";
import type { AgentList, AgentRow } from "../../core/agent";
import type { ForgeReach, SetupStatus, SkillCatalog } from "../../core/api";
import type { ComponentHealth, Health } from "../status/model";
import { doctorReport, forgeItem, SECTIONS, type DoctorInput, type DoctorItem } from "./doctor";

const reach = (over: Partial<ForgeReach> = {}): ForgeReach => ({
  account: "acc-1",
  label: "Forgejo",
  kind: "gitea",
  token: "available",
  reach: "ok",
  ...over,
});

const part = (id: ComponentHealth["id"], over: Partial<ComponentHealth> = {}): ComponentHealth => ({
  id,
  state: "running",
  lastActivity: null,
  version: null,
  lastError: null,
  ...over,
});

const health = (...parts: ComponentHealth[]): Health => ({
  components: parts,
  failing: parts.filter((p) => p.state === "error").map((p) => p.id),
});

const setup = (over: Partial<SetupStatus> = {}): SetupStatus => ({
  cli: "/cli",
  service: "installed",
  classifier: null,
  active_repos: [],
  ready_label: "ready",
  dispatcher_supported: true,
  services_supported: true,
  dispatcher_service: "installed",
  dispatcher_running: true,
  installed_cli: "/cli",
  app_version: "1.2.0",
  installed_cli_version: "1.2.0",
  version_state: "match",
  token_access: [{ account: "acc-1", access: "readable" }],
  ...over,
});

const row = (state: AgentRow["state"], version: string | null = "2.0"): AgentRow => ({
  kind: "claude_code",
  state,
  version,
  fix: null,
});

const agents = (state: AgentRow["state"] = "ready", over: Partial<AgentList> = {}): AgentList => ({
  store_build: false,
  agents: [],
  workers: [row(state)],
  ...over,
});

const skill = (state: "current" | "missing" | null): SkillCatalog => ({
  target: "claude",
  skills_dir: "/skills",
  access_required: false,
  packages: [{ id: "questions", name: "q", path: "/q", state, managed: true, linked: false }],
});

const input = (over: Partial<DoctorInput> = {}): DoctorInput => ({
  setup: setup(),
  health: health(
    part("app_sync"),
    part("classifier", { version: "1.2.0" }),
    part("dispatcher", { version: "1.2.0" }),
  ),
  agents: agents(),
  workerAgent: "claude_code",
  skill: skill("current"),
  forges: [reach()],
  accounts: [{ id: "acc-1", label: "Forgejo" }],
  at: 1000,
  ...over,
});

const byId = (items: readonly DoctorItem[], id: string): DoctorItem | undefined =>
  items.find((i) => i.id === id);

describe("forgeItem", () => {
  it("names the account and is ok when the forge answers", () => {
    expect(forgeItem(reach())).toMatchObject({
      id: "forge-acc-1",
      subject: "Forgejo",
      state: "ok",
      note: "forge_ok",
      fix: null,
    });
  });

  it("reads the token state before the forge's answer", () => {
    expect(forgeItem(reach({ token: "missing", reach: null }))).toMatchObject({
      state: "problem",
      note: "token_missing",
      fix: { kind: "sign_in", account: "acc-1" },
    });
    expect(forgeItem(reach({ token: "accessNeeded", reach: null }))).toMatchObject({
      state: "attention",
      note: "keychain_approval",
      fix: { kind: "unlock_keychain", account: "acc-1" },
    });
    expect(forgeItem(reach({ token: "denied", reach: null })).fix?.kind).toBe("unlock_keychain");
    expect(forgeItem(reach({ token: "failed", reach: null })).note).toBe("token_failed");
  });

  it("maps forge error categories to problems and fixes", () => {
    const of = (r: string) => forgeItem(reach({ reach: r }));
    expect(of("unauthorized")).toMatchObject({ note: "token_rejected", fix: { kind: "sign_in" } });
    expect(of("forbidden")).toMatchObject({ note: "missing_scope", fix: { kind: "sign_in" } });
    expect(of("rate_limited")).toMatchObject({ state: "attention", note: "rate_limited" });
    expect(of("timeout")).toMatchObject({ state: "problem", note: "timeout", fix: null });
    expect(of("unreachable").note).toBe("network");
    expect(of("tls").note).toBe("network");
    expect(of("server_error")).toMatchObject({ state: "problem", note: "other" });
  });
});

describe("doctorReport", () => {
  it("is all ok on a healthy system, sections in order", () => {
    const report = doctorReport(input());
    expect(report.overall).toBe("ok");
    expect(report.counts).toEqual({ ok: report.items.length, attention: 0, problem: 0 });
    expect(report.items.map((i) => i.id)).toEqual([
      "app_sync",
      "forge-acc-1",
      "classifier",
      "dispatcher",
      "versions",
      "service_token-acc-1",
      "agent",
      "skill",
    ]);
    const sections = report.items.map((i) => SECTIONS.indexOf(i.section));
    expect(sections).toEqual([...sections].sort((a, b) => a - b));
    expect(byId(report.items, "classifier")?.version).toBe("1.2.0");
    expect(report.at).toBe(1000);
  });

  it("without accounts asks to add one instead of checking forges", () => {
    const report = doctorReport(input({ accounts: [], forges: [] }));
    expect(report.items[0]).toMatchObject({
      check: "accounts",
      state: "problem",
      note: "no_accounts",
      fix: { kind: "open_settings" },
    });
    expect(report.items.some((i) => i.check === "forge" || i.check === "app_sync")).toBe(false);
    expect(report.overall).toBe("problem");
  });

  it("a failed forge check is one unchecked item", () => {
    const report = doctorReport(input({ forges: null }));
    expect(byId(report.items, "forge")).toMatchObject({ state: "attention", note: "not_checked" });
  });

  it("the app sync's keychain fix unlocks the app's own read and names the account", () => {
    const report = doctorReport(
      input({
        health: health(
          part("app_sync", {
            state: "error",
            lastError: {
              problem: "keychain_approval",
              subject: "acc-1",
              at: null,
              action: { kind: "grant_keychain", account: "acc-1" },
            },
          }),
          part("classifier"),
          part("dispatcher"),
        ),
      }),
    );
    expect(byId(report.items, "app_sync")).toMatchObject({
      state: "problem",
      subject: "Forgejo",
      fix: { kind: "unlock_keychain", account: "acc-1" },
    });
  });

  it("skips services, agent and skill in the store build", () => {
    const store = doctorReport(input({ setup: setup({ services_supported: false }) }));
    expect(store.items.map((i) => i.section)).toEqual(["forges", "forges"]);
    const noAgents = doctorReport(input({ agents: agents("ready", { store_build: true }) }));
    expect(noAgents.items.every((i) => i.section === "forges")).toBe(true);
  });

  it("a missing service is attention with install, a stopped one offers a restart", () => {
    const report = doctorReport(
      input({
        setup: setup({ dispatcher_service: "missing" }),
        health: health(part("app_sync"), part("classifier", { state: "stopped" })),
      }),
    );
    expect(byId(report.items, "dispatcher")).toMatchObject({
      state: "attention",
      note: "not_installed",
      fix: { kind: "install_service", service: "dispatcher" },
    });
    expect(byId(report.items, "classifier")).toMatchObject({
      state: "attention",
      note: "stopped",
      fix: { kind: "restart_service", service: "classifier" },
    });
  });

  it("a login item waiting for approval opens Login Items instead of restarting", () => {
    const report = doctorReport(
      input({
        setup: setup({ login_items_approval: true, dispatcher_service: "missing" }),
        health: health(part("app_sync"), part("classifier", { state: "stopped" })),
      }),
    );
    expect(byId(report.items, "classifier")).toMatchObject({
      state: "attention",
      note: "login_items_approval",
      fix: { kind: "open_login_items" },
    });
    // Not registered at all: install first, approval comes after.
    expect(byId(report.items, "dispatcher")).toMatchObject({ note: "not_installed" });
  });

  it("a failing service carries the health model's cause", () => {
    const report = doctorReport(
      input({
        health: health(
          part("app_sync"),
          part("classifier", {
            state: "error",
            lastError: {
              problem: "token_rejected",
              subject: "acc-1",
              at: 5,
              action: { kind: "sign_in", account: "acc-1" },
            },
          }),
          part("dispatcher"),
        ),
      }),
    );
    expect(byId(report.items, "classifier")).toMatchObject({
      state: "problem",
      note: "token_rejected",
      subject: "Forgejo",
      fix: { kind: "sign_in", account: "acc-1" },
    });
  });

  it("versions: a mismatch reinstalls the CLI, unknown is left out", () => {
    const differ = doctorReport(input({ setup: setup({ version_state: "mismatch" }) }));
    expect(byId(differ.items, "versions")).toMatchObject({
      state: "problem",
      note: "versions_differ",
      version: "1.2.0",
      fix: { kind: "reinstall_cli" },
    });
    const unknown = doctorReport(input({ setup: setup({ version_state: "unknown" }) }));
    expect(byId(unknown.items, "versions")).toBeUndefined();
  });

  it("service token access per account", () => {
    const report = doctorReport(
      input({
        accounts: [
          { id: "a", label: "A" },
          { id: "b", label: "B" },
          { id: "c", label: "C" },
          { id: "d", label: "D" },
        ],
        forges: [],
        setup: setup({
          token_access: [
            { account: "a", access: "needsPrompt" },
            { account: "b", access: "missing" },
            { account: "c", access: "failed" },
            { account: "d", access: "unsupported" },
          ],
        }),
      }),
    );
    expect(byId(report.items, "service_token-a")).toMatchObject({
      state: "attention",
      subject: "A",
      fix: { kind: "grant_keychain", account: "a" },
    });
    expect(byId(report.items, "service_token-b")).toMatchObject({
      state: "problem",
      fix: { kind: "sign_in", account: "b" },
    });
    expect(byId(report.items, "service_token-c")?.fix?.kind).toBe("grant_keychain");
    expect(byId(report.items, "service_token-d")).toBeUndefined();
  });

  it("agent login and skill install", () => {
    const report = doctorReport(
      input({ agents: agents("not_logged_in"), skill: skill("missing") }),
    );
    expect(byId(report.items, "agent")).toMatchObject({
      state: "problem",
      note: "agent_login",
      subject: "Claude Code",
      fix: { kind: "claude_login" },
    });
    expect(byId(report.items, "skill")).toMatchObject({
      state: "attention",
      note: "skill_missing",
      fix: { kind: "install_skill", target: "claude" },
    });
    const codex = doctorReport(
      input({
        workerAgent: "codex",
        agents: agents("ready", { workers: [{ ...row("not_logged_in"), kind: "codex" }] }),
      }),
    );
    expect(byId(codex.items, "agent")?.fix).toEqual({ kind: "open_settings" });
  });

  it("counts and the worst state", () => {
    const report = doctorReport(
      input({ skill: skill("missing"), forges: [reach({ reach: "unreachable" })] }),
    );
    expect(report.counts.attention).toBe(1);
    expect(report.counts.problem).toBe(1);
    expect(report.overall).toBe("problem");
    const attention = doctorReport(input({ skill: skill(null) }));
    expect(attention.overall).toBe("attention");
  });
});
