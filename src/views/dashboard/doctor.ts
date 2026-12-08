// System check of the chat's `/doctor` command: one checklist over everything Gitoodo needs, built
// from the checks that already exist (setup checks, the Status view's health model, the agent
// list, the worker skill and the live forge check of the core). Pure, so the rules are tested
// without the app; the UI translates the note codes and never shows raw error texts.

import type { AgentList } from "../../core/agent";
import { AGENT_NAME } from "../../core/aiModels";
import type {
  ForgeReach,
  ServiceName,
  SetupStatus,
  SkillCatalog,
  SkillTarget,
} from "../../core/api";
import type { AgentKind } from "../../core/types";
import { workerSeesSkill, workerSkillTarget } from "../settings/setup";
import type { ComponentHealth, FixAction, Health, Problem } from "../status/model";

/** `ok`: nothing to do; `attention`: not set up or waiting for you; `problem`: broken. */
export type DoctorState = "ok" | "attention" | "problem";

/** The one action that fixes an item; the Status view's actions plus the setup's installs. */
export type DoctorFix =
  | FixAction
  | { readonly kind: "reinstall_cli" }
  | { readonly kind: "install_skill"; readonly target: SkillTarget }
  /** The app's own keychain read with the prompt allowed (the services use `grant_keychain`). */
  | { readonly kind: "unlock_keychain"; readonly account: string };

export type DoctorCheck =
  | "accounts"
  | "app_sync"
  | "forge"
  | "service_token"
  | "classifier"
  | "dispatcher"
  | "versions"
  | "agent"
  | "skill";

/** Where an item is listed. */
export type DoctorSection = "forges" | "services" | "worker";

/** Why an item has its state; translated by the UI. */
export type DoctorNote =
  | Problem
  | "no_accounts"
  | "synced"
  | "not_synced"
  | "forge_ok"
  | "timeout"
  | "token_readable"
  | "token_failed"
  | "running"
  | "stopped"
  | "not_installed"
  | "login_items_approval"
  | "versions_match"
  | "versions_differ"
  | "agent_ready"
  | "skill_installed"
  | "skill_missing"
  | "not_checked";

export interface DoctorItem {
  /** Stable within a report, e.g. `forge-acc-1`. */
  readonly id: string;
  readonly check: DoctorCheck;
  readonly section: DoctorSection;
  /** Account label or agent name the item is about. */
  readonly subject: string | null;
  readonly state: DoctorState;
  readonly note: DoctorNote;
  readonly version: string | null;
  readonly fix: DoctorFix | null;
}

export interface DoctorReport {
  readonly items: readonly DoctorItem[];
  readonly counts: Readonly<Record<DoctorState, number>>;
  /** The worst state of all items. */
  readonly overall: DoctorState;
  /** Epoch ms when the checks were read. */
  readonly at: number;
}

export interface DoctorInput {
  /** `null` when the setup checks failed. */
  readonly setup: SetupStatus | null;
  /** The Status view's health model over the same sources. */
  readonly health: Health;
  /** `null` when the agent list failed. */
  readonly agents: AgentList | null;
  /** The agent the orchestrator's workers run. */
  readonly workerAgent: AgentKind;
  /** Skills folder of the worker agent; `null` when it could not be read. */
  readonly skill: SkillCatalog | null;
  /** Live forge check per account; `null` when it failed. */
  readonly forges: readonly ForgeReach[] | null;
  readonly accounts: readonly { readonly id: string; readonly label: string }[];
  readonly at: number;
}

export const SECTIONS: readonly DoctorSection[] = ["forges", "services", "worker"];

const RANK: Readonly<Record<DoctorState, number>> = { ok: 0, attention: 1, problem: 2 };

function item(
  check: DoctorCheck,
  section: DoctorSection,
  state: DoctorState,
  note: DoctorNote,
  extra: Partial<Pick<DoctorItem, "id" | "subject" | "version" | "fix">> = {},
): DoctorItem {
  return {
    id: extra.id ?? check,
    check,
    section,
    subject: extra.subject ?? null,
    state,
    note,
    version: extra.version ?? null,
    fix: extra.fix ?? null,
  };
}

function component(health: Health, id: ComponentHealth["id"]): ComponentHealth | null {
  return health.components.find((c) => c.id === id) ?? null;
}

/** The app reads its own tokens: a keychain fix of the app sync unlocks, it grants no service. */
function appFix(action: FixAction): DoctorFix {
  return action.kind === "grant_keychain"
    ? { kind: "unlock_keychain", account: action.account }
    : action;
}

function appSync(input: DoctorInput, label: (id: string | null) => string | null): DoctorItem {
  const part = component(input.health, "app_sync");
  if ((part?.state === "error" || part?.state === "needs_you") && part.lastError !== null) {
    const { problem, subject, action } = part.lastError;
    return item("app_sync", "forges", part.state === "error" ? "problem" : "attention", problem, {
      subject: label(subject),
      fix: appFix(action),
    });
  }
  return part?.state === "running"
    ? item("app_sync", "forges", "ok", "synced")
    : item("app_sync", "forges", "attention", "not_synced");
}

/** One account's live check: the token as the app reads it, then the forge's answer. */
export function forgeItem(reach: ForgeReach): DoctorItem {
  const at = { id: `forge-${reach.account}`, subject: reach.label };
  const signIn: DoctorFix = { kind: "sign_in", account: reach.account };
  const unlock: DoctorFix = { kind: "unlock_keychain", account: reach.account };
  switch (reach.token) {
    case "missing":
      return item("forge", "forges", "problem", "token_missing", { ...at, fix: signIn });
    case "accessNeeded":
      return item("forge", "forges", "attention", "keychain_approval", { ...at, fix: unlock });
    case "denied":
      return item("forge", "forges", "problem", "keychain_denied", { ...at, fix: unlock });
    case "failed":
      return item("forge", "forges", "problem", "token_failed", { ...at, fix: unlock });
    case "available":
      break;
  }
  switch (reach.reach) {
    case "ok":
      return item("forge", "forges", "ok", "forge_ok", at);
    case "unauthorized":
      return item("forge", "forges", "problem", "token_rejected", { ...at, fix: signIn });
    case "forbidden":
      return item("forge", "forges", "problem", "missing_scope", { ...at, fix: signIn });
    case "rate_limited":
      return item("forge", "forges", "attention", "rate_limited", at);
    case "timeout":
      return item("forge", "forges", "problem", "timeout", at);
    case "unreachable":
    case "tls":
    case "invalid_url":
      return item("forge", "forges", "problem", "network", at);
    default:
      return item("forge", "forges", "problem", "other", at);
  }
}

/** Whether the background services can read one account's token without a prompt (#369). */
function serviceToken(
  account: string,
  access: SetupStatus["token_access"][number]["access"],
  subject: string,
): DoctorItem | null {
  const at = { id: `service_token-${account}`, subject };
  switch (access) {
    case "readable":
      return item("service_token", "services", "ok", "token_readable", at);
    case "needsPrompt":
      return item("service_token", "services", "attention", "keychain_approval", {
        ...at,
        fix: { kind: "grant_keychain", account },
      });
    case "missing":
      return item("service_token", "services", "problem", "token_missing", {
        ...at,
        fix: { kind: "sign_in", account },
      });
    case "failed":
      return item("service_token", "services", "problem", "token_failed", {
        ...at,
        fix: { kind: "grant_keychain", account },
      });
    case "unsupported":
      return null;
  }
}

/**
 * One background service: not set up is `attention` (the direct mode runs without it), set up
 * but failing is a `problem` with the health model's cause and fix.
 */
function service(
  input: DoctorInput,
  name: ServiceName,
  label: (id: string | null) => string | null,
): DoctorItem | null {
  const setup = input.setup;
  if (setup === null) return item(name, "services", "attention", "not_checked");
  const registration = name === "classifier" ? setup.service : setup.dispatcher_service;
  if (registration === "unsupported") return null;
  if (registration === "missing") {
    return item(name, "services", "attention", "not_installed", {
      fix: { kind: "install_service", service: name },
    });
  }
  // Registered as a login item, but macOS runs it only once the user allows it (#594).
  if (setup.login_items_approval === true) {
    return item(name, "services", "attention", "login_items_approval", {
      fix: { kind: "open_login_items" },
    });
  }
  const part = component(input.health, name);
  if (part === null) return item(name, "services", "attention", "not_checked");
  switch (part.state) {
    case "error":
    case "needs_you":
      return item(
        name,
        "services",
        part.state === "error" ? "problem" : "attention",
        part.lastError?.problem ?? "service_stopped",
        {
          subject: label(part.lastError?.subject ?? null),
          version: part.version,
          fix: part.lastError?.action ?? { kind: "restart_service", service: name },
        },
      );
    case "running":
    case "idle":
      return item(name, "services", "ok", "running", { version: part.version });
    case "stopped":
    case "off":
      return item(name, "services", "attention", "stopped", {
        fix: { kind: "restart_service", service: name },
      });
  }
}

function versions(setup: SetupStatus): DoctorItem | null {
  switch (setup.version_state) {
    case "match":
      return item("versions", "services", "ok", "versions_match", { version: setup.app_version });
    case "mismatch":
      return item("versions", "services", "problem", "versions_differ", {
        version: setup.app_version,
        fix: { kind: "reinstall_cli" },
      });
    case "unknown":
      return null;
  }
}

function agent(input: DoctorInput): DoctorItem {
  const kind = input.workerAgent;
  const subject = AGENT_NAME[kind];
  const row =
    input.agents?.workers.find((a) => a.kind === kind) ??
    input.agents?.agents.find((a) => a.kind === kind);
  if (row === undefined) return item("agent", "worker", "attention", "not_checked", { subject });
  switch (row.state) {
    case "ready":
      return item("agent", "worker", "ok", "agent_ready", { subject, version: row.version });
    case "not_installed":
      return item("agent", "worker", "problem", "agent_missing", {
        subject,
        fix: { kind: "open_settings" },
      });
    case "not_logged_in":
      return item("agent", "worker", "problem", "agent_login", {
        subject,
        fix: kind === "claude_code" ? { kind: "claude_login" } : { kind: "open_settings" },
      });
  }
}

function skill(input: DoctorInput): DoctorItem {
  const subject = AGENT_NAME[input.workerAgent];
  if (input.skill === null) {
    return item("skill", "worker", "attention", "not_checked", { subject });
  }
  return workerSeesSkill(input.skill)
    ? item("skill", "worker", "ok", "skill_installed", { subject })
    : item("skill", "worker", "attention", "skill_missing", {
        subject,
        fix: { kind: "install_skill", target: workerSkillTarget(input.workerAgent) },
      });
}

/** The checklist of one `/doctor` run, sections in the order of {@link SECTIONS}. */
export function doctorReport(input: DoctorInput): DoctorReport {
  const names = new Map(input.accounts.map((a) => [a.id, a.label]));
  const label = (id: string | null): string | null => (id === null ? null : (names.get(id) ?? id));
  const items: (DoctorItem | null)[] = [];

  if (input.accounts.length === 0) {
    items.push(
      item("accounts", "forges", "problem", "no_accounts", { fix: { kind: "open_settings" } }),
    );
  } else {
    items.push(appSync(input, label));
    if (input.forges === null) items.push(item("forge", "forges", "attention", "not_checked"));
    else items.push(...input.forges.map(forgeItem));
  }

  // The store build runs no background service and no agent (#355).
  const servicesRun =
    input.setup?.services_supported !== false && input.agents?.store_build !== true;
  if (servicesRun) {
    items.push(service(input, "classifier", label), service(input, "dispatcher", label));
    if (input.setup !== null) {
      items.push(versions(input.setup));
      for (const entry of input.setup.token_access) {
        items.push(
          serviceToken(entry.account, entry.access, label(entry.account) ?? entry.account),
        );
      }
    }
    items.push(agent(input), skill(input));
  }

  const listed = items.filter((i): i is DoctorItem => i !== null);
  const ordered = SECTIONS.flatMap((section) => listed.filter((i) => i.section === section));
  const counts = { ok: 0, attention: 0, problem: 0 };
  for (const i of ordered) counts[i.state] += 1;
  const overall = ordered.reduce<DoctorState>(
    (worst, i) => (RANK[i.state] > RANK[worst] ? i.state : worst),
    "ok",
  );
  return { items: ordered, counts, overall, at: input.at };
}
