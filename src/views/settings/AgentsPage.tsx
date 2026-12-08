// The coding agents page (#2206): the person's own agents first as compact cards (sign-in and
// billing, status, usage in the 5-hour and weekly windows, roles, the worker machines where each
// one is ready), the agents not installed yet collapsed below with what they are for and how to
// install and sign in, then which role runs on which agent and model with its fallbacks, and the
// rarely changed programs and the ACP agent behind "Advanced". Google's agents share one card:
// Antigravity is the way of a Google subscription, Gemini CLI its variant with an API key.
// What goes where is decided in `agentsModel.ts`; this file only renders it.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { agentList, agentSpend, type AgentList, type AgentRow } from "../../core/agent";
import {
  AGENT_NAME,
  AGENTS,
  modelLabel,
  pickedModel,
  recommendedModel,
  stepAgent,
  stepModels,
  stepWaitsForOrchestrator,
  storedStepModel,
  takesModel,
  takesTools,
  typedModel,
  withStepAgent,
  withStepModel,
  type AiStep,
} from "../../core/aiModels";
import { agentViews, type AgentView } from "../../core/agentUsage";
import { monthOf, type AgentSpendReply, type DetectedBilling } from "../../core/apiBudget";
import type { DispatcherForm } from "../../core/api";
import {
  hostAgentsSet,
  hostsList,
  isTestMachine,
  type AgentId,
  type HostEntry,
} from "../../core/hostsApi";
import { copyText } from "../../core/share";
import type { AgentKind, AiConfig, DispatcherStatus, Settings } from "../../core/types";
import { formatPercent, formatSoon, t, type MessageKey } from "../../i18n";
import { useRouter } from "../../state/router";
import { useNow } from "../../state/sync";
import { AgentLogo } from "../../ui/AgentLogo";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { SectionHeader } from "../../ui/SectionHeader";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import { AdvancedSection } from "./AdvancedSection";
import {
  agentStatus,
  billingHere,
  cardAgents,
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
  type CardId,
  type CardStatus,
  type ChatRole,
  type MachineState,
  type Role,
} from "./agentsModel";
import { PROGRAM_FIELD } from "./dispatcher";
import { LeavePrompt, TextInput, useDispatcherForm, type TextField } from "./dispatcherForm";
import { ModelPick, Page, SaveFailedBar, Switch, useSave, type PageProps } from "./GeneralPages";
import { KIND_OF } from "./hosts";
import { ModelSource, useModelCatalogs } from "./ModelSource";
import { OrchestratorOnlyNote } from "./OrchestratorOnlyNote";
import { SaveStatus } from "./SaveStatus";
import { entryLink } from "./structure";
import { TypedModel, WorkerAgents } from "./WorkerAgents";
import { poolAgents, poolShares, type Shares } from "./workerPool";
import { WorkerModelRulesSection } from "./WorkerModelRulesSection";

const ID = "settings-agents";

const AI_DEFAULT: AiConfig = { language: "app", custom_language: "" };

/**
 * The command that signs an agent in, to offer before it is installed (the agent list names it
 * only for an installed agent): `login_command` in crates/core/src/agent/profile.rs.
 */
const LOGIN_COMMAND: Readonly<Record<AgentKind, string | null>> = {
  claude_code: "claude",
  codex: "codex login",
  antigravity: "agy",
  gemini: "gemini",
  opencode: "opencode auth login",
  pi: "pi",
  acp: null,
};

/** One sentence on what each agent is for, in the list of agents to add. */
const PURPOSE: Readonly<Record<AgentKind, MessageKey>> = {
  claude_code: "agentsPage.purposeClaude",
  codex: "agentsPage.purposeCodex",
  antigravity: "agentsPage.purposeAntigravity",
  gemini: "agentsPage.purposeGemini",
  opencode: "agentsPage.purposeOpencode",
  pi: "agentsPage.purposePi",
  acp: "agentsPage.purposeAcp",
};

const ROLE_LABEL: Readonly<Record<Role, MessageKey>> = {
  workers: "agentsPage.roleWorkers",
  chat: "agentsPage.roleChat",
  drafting: "agentsPage.roleDrafting",
  titles: "agentsPage.roleTitles",
};

const BILLING_LABEL: Readonly<Record<DetectedBilling, MessageKey>> = {
  subscription: "assist.billingSubscription",
  api_key: "assist.billingApiKey",
  unknown: "assist.billingUnknown",
};

const MACHINE_LABEL: Readonly<Record<MachineState, MessageKey>> = {
  ready: "agentsPage.machineReady",
  uses_this: "agentsPage.machineUsesThis",
  transfer: "agentsPage.machineTransfer",
  signed_out: "agentsPage.machineSignedOut",
  not_installed: "agentsPage.machineNotInstalled",
  off: "agentsPage.machineOff",
  unknown: "agentsPage.machineUnknown",
};

const AGENT_STATE: Readonly<Record<AgentRow["state"], MessageKey>> = {
  ready: "assist.agentReady",
  not_installed: "assist.agentNotInstalled",
  not_logged_in: "assist.agentNotLoggedIn",
};

/** Why an agent cannot run, before the command that fixes it. */
const AGENT_WHY: Readonly<Record<Exclude<AgentRow["state"], "ready">, MessageKey>> = {
  not_installed: "assist.agentWhyMissing",
  not_logged_in: "assist.agentWhyLogin",
};

const STEP_LABEL: Readonly<Record<AiStep, MessageKey>> = {
  chat: "agentsPage.roleChat",
  drafting: "agentsPage.roleDrafting",
  orchestrator: "agentsPage.roleWorkers",
};

/** A status as words, and its look: ready, waiting for the person, or not there. */
function statusText(status: CardStatus, now: number): { text: string; look: string } {
  switch (status.kind) {
    case "ready":
      return {
        text:
          status.version === null
            ? t("assist.agentReady")
            : `${t("assist.agentReady")} · ${status.version}`,
        look: "ready",
      };
    case "not_logged_in":
      return { text: t("assist.agentNotLoggedIn"), look: "attention" };
    case "not_installed":
      return { text: t("assist.agentNotInstalled"), look: "off" };
    case "limit":
      return {
        text:
          status.until === null
            ? t("agentsPage.statusLimitOpen")
            : t("agentsPage.statusLimit", { time: formatSoon(status.until, now) }),
        look: "attention",
      };
    case "subscription_ended":
      return { text: t("agentsPage.statusSubscriptionEnded"), look: "attention" };
    case "checking":
      return { text: t("assist.statusChecking"), look: "off" };
  }
}

/** A command to run in a terminal, with a button that copies it. */
function CommandLine({ command, testId }: { readonly command: string; readonly testId: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <span className="agent-command" data-testid={testId}>
      <code className="setup-command" dir="ltr" data-testid={`${testId}-text`}>
        {command}
      </code>
      <Button
        variant="secondary"
        className="agent-command__copy"
        aria-label={t("agentsPage.copyCommand", { command })}
        onClick={() => {
          void copyText(command).then(setCopied);
        }}
        data-testid={`${testId}-copy`}
      >
        <Icon name={copied ? "check" : "copy"} />
        {copied ? t("agentsPage.copied") : t("agentsPage.copy")}
      </Button>
    </span>
  );
}

/** Why an agent cannot run and the command that fixes it, or nothing while it can. */
function FixLine({ kind, status, id }: { kind: AgentKind; status: CardStatus; id: string }) {
  if (status.kind !== "not_installed" && status.kind !== "not_logged_in") return null;
  const name = AGENT_NAME[kind];
  return (
    <p className="agent-card__fix" data-testid={`${id}-reason`}>
      {t(AGENT_WHY[status.kind], { agent: name })}{" "}
      {status.fix !== null && <CommandLine command={status.fix} testId={`${id}-fix`} />}
    </p>
  );
}

/** "5 Std. 40 % · Woche 12 %", or why there is no value; `null` without a dispatcher. */
function usageText(view: AgentView | undefined): string | null {
  if (view === undefined) return null;
  const parts: string[] = [];
  if (view.view.fiveHour !== null) {
    parts.push(`${t("limits.fiveHourShort")} ${formatPercent(view.view.fiveHour.percent)}`);
  }
  if (view.view.sevenDay !== null) {
    parts.push(`${t("limits.weekShort")} ${formatPercent(view.view.sevenDay.percent)}`);
  }
  if (parts.length > 0) return parts.join(" · ");
  return view.reason?.kind === "unsupported"
    ? t("limits.shortUnsupported")
    : t("limits.shortWaiting");
}

interface AgentFacts {
  readonly row: AgentRow | undefined;
  readonly view: AgentView | undefined;
  readonly billing: DetectedBilling | null;
  readonly roles: readonly Role[];
  readonly hosts: readonly HostEntry[];
  readonly machines: ReturnType<typeof machineLines>;
}

/** The facts of one agent as a description list: sign-in, usage, roles, machines. */
function FactList({ kind, facts, id }: { kind: AgentKind; facts: AgentFacts; id: string }) {
  const { row, view, billing, roles, hosts, machines } = facts;
  const usage = usageText(view);
  const signedIn = row?.state === "ready";
  return (
    <dl className="agent-card__facts">
      {row !== undefined && (
        <div className="agent-card__fact" data-testid={`${id}-signin`}>
          <dt>{t("agentsPage.signIn")}</dt>
          <dd>
            {!signedIn
              ? t("agentsPage.signInNone")
              : billing === null
                ? t("agentsPage.signInHere")
                : t("agentsPage.signInBilled", { kind: t(BILLING_LABEL[billing]) })}
          </dd>
        </div>
      )}
      {usage !== null && (
        <div className="agent-card__fact" data-testid={`${id}-usage`}>
          <dt>{t("agentsPage.usage")}</dt>
          <dd>{usage}</dd>
        </div>
      )}
      <div className="agent-card__fact" data-testid={`${id}-roles`}>
        <dt>{t("agentsPage.rolesShort")}</dt>
        <dd>
          {roles.length === 0
            ? t("agentsPage.noRole")
            : roles.map((role) => t(ROLE_LABEL[role])).join(", ")}
        </dd>
      </div>
      {kind !== "acp" && hosts.length > 0 && (
        <div className="agent-card__fact" data-testid={`${id}-machines`}>
          <dt>{t("agentsPage.machines")}</dt>
          <dd>
            <ul className="agent-card__machines">
              {machines.map((line) => (
                <li
                  key={line.name}
                  className={`agent-machine agent-machine--${line.state}`}
                  data-testid={`${id}-machine-${line.name}`}
                >
                  <span className="agent-machine__name">{line.name}</span>
                  <span className="agent-machine__state">{t(MACHINE_LABEL[line.state])}</span>
                </li>
              ))}
            </ul>
          </dd>
        </div>
      )}
    </dl>
  );
}

interface CardContext {
  readonly rows: readonly AgentRow[];
  readonly views: readonly AgentView[];
  readonly spend: AgentSpendReply | null;
  readonly settings: Settings;
  readonly roles: ReadonlyMap<AgentKind, readonly Role[]>;
  readonly hosts: readonly HostEntry[];
  readonly status: ReturnType<typeof useDispatcherStatus>["reply"];
  readonly now: number;
}

function factsOf(kind: AgentKind, ctx: CardContext): AgentFacts {
  return {
    row: ctx.rows.find((row) => row.kind === kind),
    view: ctx.views.find((view) => view.id === kind),
    billing: billingHere(kind, ctx.spend, ctx.settings.agent_billing?.[kind]?.mode),
    roles: ctx.roles.get(kind) ?? [],
    hosts: ctx.hosts,
    machines: machineLines(kind, ctx.hosts, ctx.status?.status),
  };
}

/** One agent's own card: logo, name, status, facts and what fixes it. */
function AgentCard({
  card,
  ctx,
  gemini,
}: {
  readonly card: CardId;
  readonly ctx: CardContext;
  /** Google's card: Gemini CLI as the variant with an API key, under Antigravity. */
  readonly gemini: ReactNode;
}) {
  const id = `${ID}-card-${card}`;
  const facts = factsOf(card, ctx);
  const status = agentStatus(facts.row, facts.view);
  const shown = statusText(status, ctx.now);
  return (
    <li className="agent-card" data-testid={id} aria-labelledby={`${id}-name`}>
      <div className="agent-card__head">
        <span className="agent-card__logo" aria-hidden="true">
          <AgentLogo agent={card} size={28} />
        </span>
        <h4 className="agent-card__name" id={`${id}-name`}>
          {AGENT_NAME[card]}
        </h4>
        <span
          className={`agent-card__status agent-card__status--${shown.look}`}
          data-testid={`${id}-status`}
        >
          {shown.text}
        </span>
      </div>
      {card === "antigravity" && (
        <p className="agent-card__note" data-testid={`${id}-google`}>
          {t("agentsPage.googleWay")}
        </p>
      )}
      <FactList kind={card} facts={facts} id={id} />
      <FixLine kind={card} status={status} id={id} />
      {gemini}
    </li>
  );
}

/**
 * Gemini CLI on Google's card (#2206): the variant with an API key, billed by use. A sign-in with
 * a Google account no longer works there; the note says so and moves its roles to Antigravity.
 */
function GeminiVariant({
  ctx,
  inUse,
  busy,
  onSwitch,
}: {
  readonly ctx: CardContext;
  readonly inUse: boolean;
  readonly busy: boolean;
  readonly onSwitch: () => void;
}) {
  const id = `${ID}-card-gemini`;
  const facts = factsOf("gemini", ctx);
  const status = agentStatus(facts.row, facts.view);
  const shown = statusText(status, ctx.now);
  return (
    <section className="agent-variant" aria-labelledby={`${id}-name`} data-testid={id}>
      <div className="agent-card__head">
        <span className="agent-card__logo" aria-hidden="true">
          <AgentLogo agent="gemini" size={20} />
        </span>
        <h5 className="agent-variant__name" id={`${id}-name`}>
          {t("agentsPage.geminiVariant")}
        </h5>
        <span
          className={`agent-card__status agent-card__status--${shown.look}`}
          data-testid={`${id}-status`}
        >
          {shown.text}
        </span>
      </div>
      {status.kind === "subscription_ended" && (
        <div className="agent-card__ended" role="note" data-testid={`${id}-ended`}>
          <p>{t("agentsPage.geminiEnded")}</p>
          {inUse && (
            <Button variant="primary" busy={busy} onClick={onSwitch} data-testid={`${id}-switch`}>
              {t("agentsPage.geminiSwitch")}
            </Button>
          )}
        </div>
      )}
      <FactList kind="gemini" facts={facts} id={id} />
      <FixLine kind="gemini" status={status} id={id} />
    </section>
  );
}

/** One agent to add: what it is for, how to install it and how to sign in. */
function MoreItem({ kind, row }: { readonly kind: AgentKind; readonly row: AgentRow | undefined }) {
  const id = `${ID}-more-${kind}`;
  const install = row?.state === "not_installed" ? row.fix : null;
  const login = LOGIN_COMMAND[kind];
  return (
    <li className="agent-more" data-testid={id}>
      <div className="agent-card__head">
        <span className="agent-card__logo" aria-hidden="true">
          <AgentLogo agent={kind} size={24} />
        </span>
        <h4 className="agent-card__name">
          {kind === "gemini" ? t("agentsPage.geminiVariant") : AGENT_NAME[kind]}
        </h4>
      </div>
      <p className="agent-more__purpose">{t(PURPOSE[kind])}</p>
      <dl className="agent-card__facts">
        <div className="agent-card__fact">
          <dt>{t("agentsPage.install")}</dt>
          <dd>
            {install === null ? (
              t("agentsPage.installSee")
            ) : (
              <CommandLine command={install} testId={`${id}-install`} />
            )}
          </dd>
        </div>
        <div className="agent-card__fact">
          <dt>{t("agentsPage.signIn")}</dt>
          <dd>
            {login === null ? (
              t("agentsPage.loginAcp")
            ) : (
              <CommandLine command={login} testId={`${id}-login`} />
            )}
          </dd>
        </div>
      </dl>
    </li>
  );
}

/** An agent as a step option: its name, plus its state while it cannot run that step. */
function agentOption(
  kind: AgentKind,
  rows: readonly AgentRow[],
): { value: AgentKind; label: string } {
  const row = rows.find((candidate) => candidate.kind === kind);
  const label =
    row === undefined || row.state === "ready"
      ? AGENT_NAME[kind]
      : `${AGENT_NAME[kind]} · ${t(AGENT_STATE[row.state])}`;
  return { value: kind, label };
}

/**
 * One chat role (#442, #2206): which agent runs it, whether that agent can, and its model. The
 * workers are not a step here: the worker pool decides them.
 */
function StepItem({
  step,
  ai,
  rows,
  disabled,
  busy,
  onChange,
  children,
}: {
  readonly step: ChatRole;
  readonly ai: AiConfig;
  readonly rows: readonly AgentRow[];
  readonly disabled: boolean;
  /** Only while saving: the model of a Claude step stays choosable in the store build. */
  readonly busy: boolean;
  readonly onChange: (ai: AiConfig) => void;
  readonly children?: ReactNode;
}) {
  const id = `${ID}-role-${step}`;
  const label = t(STEP_LABEL[step]);
  const agent = stepAgent(ai, step);
  const name = AGENT_NAME[agent];
  const row = rows.find((candidate) => candidate.kind === agent);
  // The lists of the installed CLIs; the picker shows them once they arrive.
  useModelCatalogs();
  const models = stepModels(step, agent);
  const picked = pickedModel(ai, step, agent);
  const recommended = recommendedModel(step, agent);
  return (
    <div className="settings-step agent-role" data-testid={id}>
      <p className="settings-status">{label}</p>
      <p className="settings-step__note">
        {t(step === "chat" ? "agentsPage.roleChatHint" : "agentsPage.roleDraftingHint")}
      </p>
      <div className="agent-role__picks">
        {/* The orchestrator chat works through Gitoodo's tools, so an agent without them is
            offered only while it is picked. */}
        <ModelPick
          page={`agents-${step}-agent`}
          name={t("assist.agentPick", { step: label })}
          options={AGENTS.filter(
            (kind) => step !== "chat" || takesTools(kind) || kind === agent,
          ).map((kind) => agentOption(kind, rows))}
          current={agent}
          disabled={disabled}
          onPick={(kind) => {
            onChange(withStepAgent(ai, step, kind as AgentKind));
          }}
        />
        {typedModel(agent) ? (
          <TypedModel
            models={models}
            className="settings-step__select"
            label={t("assist.modelPick", { step: label })}
            value={picked}
            disabled={busy}
            testId={`${ID}-${step}-model`}
            onCommit={(model) => {
              onChange(withStepModel(ai, step, model));
            }}
          />
        ) : takesModel(agent) ? (
          <ModelPick
            page={`agents-${step}`}
            name={t("assist.modelPick", { step: label })}
            options={models.map((model) => ({
              value: model,
              label:
                model === recommended
                  ? t("assist.modelRecommended", { model: modelLabel(model) })
                  : modelLabel(model),
            }))}
            current={picked}
            disabled={busy}
            onPick={(model) => {
              onChange(withStepModel(ai, step, model));
            }}
          />
        ) : (
          <p className="settings-step__note" data-testid={`${ID}-${step}-model`}>
            {t("assist.modelByArgs")}
          </p>
        )}
      </div>
      {step === "chat" && !takesTools(agent) && (
        <p className="settings-step__note" role="status" data-testid={`${id}-no-tools`}>
          {t("assist.agentNoTools", { agent: name })}
        </p>
      )}
      {row !== undefined && row.state !== "ready" && (
        <p className="settings-step__note" role="status" data-testid={`${id}-unready`}>
          {t("assist.agentPickedUnready", { agent: name })}{" "}
          {t(AGENT_WHY[row.state], { agent: name })}{" "}
          {row.fix !== null && <CommandLine command={row.fix} testId={`${id}-fix`} />}
        </p>
      )}
      <ModelSource
        kind={agent}
        stored={storedStepModel(ai, step)}
        recommended={recommended}
        testId={`${id}-models`}
      />
      {children}
    </div>
  );
}

/**
 * The fallback order of a chat role (#2206): the agents tried in turn when the role's own agent
 * cannot take the chat (missing, signed out, at its limit). Up, down and remove per entry, and a
 * list to add one of the installed agents.
 */
function FallbackEditor({
  role,
  ai,
  rows,
  disabled,
  onChange,
}: {
  readonly role: ChatRole;
  readonly ai: AiConfig;
  readonly rows: readonly AgentRow[];
  readonly disabled: boolean;
  readonly onChange: (ai: AiConfig) => void;
}) {
  const id = `${ID}-role-${role}-fallbacks`;
  const order = fallbackOrder(ai, role);
  const choices = fallbackChoices(ai, role, rows);
  const list = useRef<HTMLOListElement>(null);
  // After a move the focus stays on the moved entry's button, in its new place; after a removal
  // it goes to the next entry. The order changes once the save returns, so every render looks.
  const refocus = useRef<{ readonly testId: string; readonly index: number } | null>(null);
  useEffect(() => {
    const wanted = refocus.current;
    if (wanted === null) return;
    const items = [...(list.current?.children ?? [])];
    const target = items[wanted.index]?.querySelector<HTMLElement>(
      `[data-testid="${wanted.testId}"]`,
    );
    if (target === null || target === undefined) return;
    refocus.current = null;
    if (document.activeElement !== target) target.focus();
  });
  const store = (next: readonly AgentKind[]) => {
    onChange(withFallbacks(ai, role, next));
  };
  const roleName = t(STEP_LABEL[role]);
  return (
    <div className="agent-fallbacks" data-testid={id}>
      <p className="agent-fallbacks__title" id={`${id}-title`}>
        {t("agentsPage.fallbacks")}
      </p>
      <p className="settings-step__note" id={`${id}-hint`}>
        {t(order.length === 0 ? "agentsPage.fallbacksNone" : "agentsPage.fallbacksHint", {
          agent: AGENT_NAME[stepAgent(ai, role)],
        })}
      </p>
      {order.length > 0 && (
        <ol
          ref={list}
          className="agent-fallbacks__list"
          aria-labelledby={`${id}-title`}
          data-testid={`${id}-list`}
        >
          {order.map((kind, index) => {
            const agent = AGENT_NAME[kind];
            const first = index === 0;
            const last = index === order.length - 1;
            const entry = `${id}-${kind}`;
            return (
              <li key={kind} className="agent-fallbacks__item" data-testid={entry}>
                <span className="agent-fallbacks__rank" aria-hidden="true">
                  {index + 1}.
                </span>
                <span className="agent-fallbacks__name">{agent}</span>
                <span className="agent-fallbacks__actions">
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("agentsPage.fallbackUp", { agent })}
                    title={t("agentsPage.fallbackUp", { agent })}
                    aria-disabled={disabled || first}
                    onClick={() => {
                      if (disabled || first) return;
                      refocus.current = { testId: `${entry}-up`, index: index - 1 };
                      store(moveInOrder(order, index, -1));
                    }}
                    data-testid={`${entry}-up`}
                  >
                    <Icon name="up" />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("agentsPage.fallbackDown", { agent })}
                    title={t("agentsPage.fallbackDown", { agent })}
                    aria-disabled={disabled || last}
                    onClick={() => {
                      if (disabled || last) return;
                      refocus.current = { testId: `${entry}-down`, index: index + 1 };
                      store(moveInOrder(order, index, 1));
                    }}
                    data-testid={`${entry}-down`}
                  >
                    <Icon name="down" />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("agentsPage.fallbackRemove", { agent })}
                    title={t("agentsPage.fallbackRemove", { agent })}
                    aria-disabled={disabled}
                    onClick={() => {
                      if (disabled) return;
                      const next = order.filter((other) => other !== kind);
                      const after = next[Math.min(index, next.length - 1)];
                      if (after !== undefined) {
                        refocus.current = {
                          testId: `${id}-${after}-up`,
                          index: next.indexOf(after),
                        };
                      }
                      store(next);
                    }}
                    data-testid={`${entry}-remove`}
                  >
                    <Icon name="remove" />
                  </button>
                </span>
              </li>
            );
          })}
        </ol>
      )}
      {choices.length > 0 && (
        <select
          className="input agent-fallbacks__add"
          aria-label={t("agentsPage.fallbackAdd", { role: roleName })}
          disabled={disabled}
          value=""
          onChange={(event) => {
            const kind = event.target.value as AgentKind;
            if (kind !== ("" as AgentKind)) store([...order, kind]);
          }}
          data-testid={`${id}-add`}
        >
          <option value="">{t("agentsPage.fallbackAdd", { role: roleName })}</option>
          {choices.map((kind) => (
            <option key={kind} value={kind}>
              {AGENT_NAME[kind]}
            </option>
          ))}
        </select>
      )}
    </div>
  );
}

/** The workers' role: the pool of agents with switch, share, model and expandable worker machines. */
function WorkersRole({
  form,
  settings,
  rows,
  kinds,
  shares,
  hosts,
  dispatcher,
  hostBusy,
  hostError,
  onHostAgentToggle,
  focus,
}: {
  readonly form: ReturnType<typeof useDispatcherForm>;
  readonly settings: Settings;
  readonly rows: readonly AgentRow[];
  readonly kinds: readonly AgentKind[];
  readonly shares: Shares | null;
  readonly hosts: readonly HostEntry[];
  readonly dispatcher: DispatcherStatus | null | undefined;
  readonly hostBusy: ReadonlySet<string>;
  readonly hostError: { readonly host: string; readonly agent: AgentKind } | null;
  readonly onHostAgentToggle: (host: string, agent: AgentId, on: boolean) => void;
  readonly focus: boolean;
}) {
  const id = `${ID}-role-workers`;
  const machineModels = dispatcher?.machine_models;
  const draft = form.draft;
  useEffect(() => {
    if (!focus) return;
    document.querySelector(`[data-testid="${id}"]`)?.scrollIntoView({ block: "start" });
  }, [focus, id]);
  return (
    <div className="settings-step agent-role" data-testid={id}>
      <p className="settings-status">{t("agentsPage.roleWorkers")}</p>
      {form.load.state === "failed" && (
        <ErrorBar message={t("settings.dispatcherLoadFailed")} testId={`${id}-error`} />
      )}
      {form.load.state === "loading" && (
        <p className="settings-step__note" role="status">
          {t("settings.dispatcherLoading")}
        </p>
      )}
      {draft !== null && shares !== null && (
        <>
          <WorkerAgents
            shares={shares}
            rows={rows}
            ai={settings.ai}
            redistribute={draft.redistribute ?? true}
            machineModels={machineModels}
            hosts={hosts}
            dispatcher={dispatcher}
            hostBusy={hostBusy}
            hostError={hostError}
            kinds={kinds}
            busy={false}
            limits={draft.agent_worker_limits}
            onLimit={(kind, cap) => {
              const limits = { ...draft.agent_worker_limits };
              if (cap === null) Reflect.deleteProperty(limits, kind);
              else limits[kind] = cap;
              form.onCommit("agent_worker_limits", limits);
            }}
            onShares={form.commitShares}
            onModel={(kind, model) => {
              form.commitModel(kind, model, settings);
            }}
            onHostAgentToggle={onHostAgentToggle}
          />
          <Switch
            testId={`${ID}-redistribute`}
            label={t("settings.workerPoolRedistribute")}
            hint={t("settings.workerPoolRedistributeHint")}
            checked={draft.redistribute ?? true}
            disabled={false}
            onChange={(value) => {
              form.onCommit("redistribute", value);
            }}
          />
          <Switch
            testId={`${ID}-pause-unknown-usage`}
            label={t("settings.workerPoolUnknown")}
            hint={t("settings.workerPoolUnknownHint")}
            checked={draft.pause_unknown_usage ?? true}
            disabled={false}
            onChange={(value) => {
              form.onCommit("pause_unknown_usage", value);
            }}
          />
        </>
      )}
    </div>
  );
}

/** The task titles follow the orchestrator chat's agent and its fallbacks. */
function TitlesRole({ ai }: { readonly ai: AiConfig }) {
  const id = `${ID}-role-titles`;
  return (
    <div className="settings-step agent-role" data-testid={id}>
      <p className="settings-status">{t("agentsPage.roleTitles")}</p>
      <p className="settings-step__note" data-testid={`${id}-agent`}>
        {t("agentsPage.roleTitlesHint", { agent: AGENT_NAME[stepAgent(ai, "chat")] })}
      </p>
    </div>
  );
}

/** Programs of the agents and the ACP agent's command line, behind "Advanced". */
function AdvancedPrograms({
  form,
  rows,
}: {
  readonly form: ReturnType<typeof useDispatcherForm>;
  readonly rows: readonly AgentRow[];
}) {
  const { load, draft, errors } = form;
  if (load.state !== "ready" || draft === null) return null;
  const stored = load.stored;
  const problem = (field: TextField) => errors.find((error) => error.field === field)?.problem;
  const props = (field: TextField) => ({
    field,
    value: draft[field] ?? "",
    problem: problem(field),
    onChange: form.onChange,
    onFlush: form.onFlush,
    onCommit: form.onCommit,
  });
  return (
    <Card as="ul" className="agent-advanced">
      {AGENTS.filter((kind) => kind !== "acp").map((kind) => {
        const field = PROGRAM_FIELD[kind];
        const row = rows.find((candidate) => candidate.kind === kind);
        const agent = AGENT_NAME[kind];
        const set = (stored[field] ?? "").trim() !== "";
        return (
          <li key={kind}>
            <TextInput
              {...props(field)}
              label={t("settings.dispatcherAgentProgram", { agent })}
              hint={
                !set ? (
                  row?.state === "not_installed" ? (
                    <>
                      {t("settings.dispatcherAgentMissing", { agent })}{" "}
                      {row.fix !== null && <code className="setup-command">{row.fix}</code>}
                    </>
                  ) : (
                    t("agentsPage.programFound", { agent })
                  )
                ) : row?.state === "not_installed" ? (
                  t("settings.dispatcherAgentSetMissing", { agent })
                ) : (
                  t("settings.dispatcherAgentSet", { agent })
                )
              }
            />
          </li>
        );
      })}
      {/* The ACP agent (#1821): any agent that speaks ACP, set up by its command line. Absent
          in older cores. */}
      {stored.acp_program !== undefined && stored.acp_program !== null && (
        <>
          <li>
            <p className="settings-status">{t("settings.dispatcherAcpTitle")}</p>
            <p className="settings-switch__hint" data-testid={`${ID}-acp-hint`}>
              {t("settings.dispatcherAcpHint")}
            </p>
          </li>
          <li>
            <TextInput
              {...props("acp_program")}
              label={t("settings.dispatcherAcpProgram")}
              hint={
                (stored.acp_program ?? "").trim() !== "" &&
                rows.find((row) => row.kind === "acp")?.state === "not_installed"
                  ? t("settings.dispatcherAgentSetMissing", { agent: AGENT_NAME.acp })
                  : t("settings.dispatcherAcpProgramHint")
              }
            />
          </li>
          <li>
            <TextInput
              {...props("acp_args")}
              label={t("settings.dispatcherAcpArgs")}
              hint={t("settings.dispatcherAcpArgsHint")}
            />
          </li>
          <li>
            <TextInput
              {...props("acp_guarded")}
              label={t("settings.dispatcherAcpGuarded")}
              hint={t("settings.dispatcherAcpGuardedHint")}
            />
          </li>
        </>
      )}
    </Card>
  );
}

/** The agent list, asked again on "Check again" and once a saved program path changes. */
function useAgentList(programsKey: string) {
  const [list, setList] = useState<AgentList | null | "failed">(null);
  const [round, setRound] = useState(0);
  const [checking, setChecking] = useState(false);
  useEffect(() => {
    let live = true;
    agentList().then(
      (next) => {
        if (live) {
          setList(next);
          setChecking(false);
        }
      },
      () => {
        if (live) {
          setList("failed");
          setChecking(false);
        }
      },
    );
    return () => {
      live = false;
    };
  }, [round, programsKey]);
  const recheck = () => {
    setChecking(true);
    setRound((n) => n + 1);
  };
  return { list, checking, recheck };
}

/** The worker machines and this month's spend; both quietly empty when they cannot be read. */
function useMachinesAndSpend() {
  const [hosts, setHosts] = useState<readonly HostEntry[]>([]);
  const [spend, setSpend] = useState<AgentSpendReply | null>(null);
  // Every machine with a save under way, so one finishing never unlocks another (#2505).
  const [hostBusy, setHostBusy] = useState<ReadonlySet<string>>(() => new Set());
  const [hostError, setHostError] = useState<{
    readonly host: string;
    readonly agent: AgentKind;
  } | null>(null);
  useEffect(() => {
    let live = true;
    hostsList().then(
      (reply) => {
        // Test machines never run an agent: their switches would promise what cannot happen.
        if (live) setHosts(reply.hosts.filter((host) => !isTestMachine(host)));
      },
      () => undefined,
    );
    agentSpend(monthOf(Date.now()).start).then(
      (reply) => {
        if (live) setSpend(reply);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const toggleHostAgent = (hostName: string, agent: AgentId, on: boolean) => {
    const target = hosts.find((entry) => entry.name === hostName);
    if (target === undefined) return;
    const nextOff = on
      ? target.agents_off.filter((entry) => entry !== agent)
      : target.agents_off.includes(agent)
        ? [...target.agents_off]
        : [...target.agents_off, agent];
    if (hostBusy.has(hostName)) return;
    setHostBusy((current) => new Set(current).add(hostName));
    setHostError(null);
    hostAgentsSet(hostName, nextOff)
      .then(
        (stored) => {
          setHosts((current) =>
            current.map((entry) =>
              entry.name === hostName ? { ...entry, agents_off: stored } : entry,
            ),
          );
        },
        () => {
          setHostError({ host: hostName, agent: KIND_OF[agent] });
        },
      )
      .finally(() => {
        setHostBusy((current) => {
          const next = new Set(current);
          next.delete(hostName);
          return next;
        });
      });
  };
  return { hosts, spend, hostBusy, hostError, toggleHostAgent };
}

/**
 * For one agent: the worker program's row (what the workers start), else the chat program's: an
 * agent counts as there when either is found.
 */
function mergedRows(list: AgentList | null | "failed"): AgentRow[] {
  if (list === null || list === "failed") return [];
  return AGENTS.flatMap((kind) => {
    const worker = list.workers.find((row) => row.kind === kind);
    const chat = list.agents.find((row) => row.kind === kind);
    const row = worker?.state === "not_installed" && chat !== undefined ? chat : (worker ?? chat);
    if (row === undefined) return [];
    // The notice is read for the chat program; it is the same sign-in.
    return [
      row.notice === undefined && chat?.notice !== undefined
        ? { ...row, notice: chat.notice }
        : row,
    ];
  });
}

export function AgentsPage({ settings, onSaved, onBack, focusSection }: PageProps) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const form = useDispatcherForm(onBack, onSaved);
  const { openSettingsAt } = useRouter();
  const stored: DispatcherForm | null = form.load.state === "ready" ? form.load.stored : null;
  const programsKey =
    stored === null ? "" : AGENTS.map((kind) => stored[PROGRAM_FIELD[kind]] ?? "").join("\n");
  const { list, checking, recheck } = useAgentList(programsKey);
  const { hosts, spend, hostBusy, hostError, toggleHostAgent } = useMachinesAndSpend();
  const status = useDispatcherStatus();
  const now = useNow();
  const ai = settings.ai ?? AI_DEFAULT;
  const store = list !== null && list !== "failed" && list.store_build;
  const rows = mergedRows(list);
  const chatRows = list === null || list === "failed" ? [] : list.agents;
  const workerRows = list === null || list === "failed" ? [] : list.workers;
  const lead = stepAgent(ai, "orchestrator");
  const draft = form.draft;
  const shares = draft === null ? null : poolShares(draft, lead);
  const roles = rolesOf(ai, shares);
  const { yours, more } = placeCards(rows, roles);
  const ctx: CardContext = {
    rows,
    views: agentViews(status.reply, now),
    spend,
    settings,
    roles,
    hosts,
    status: status.reply,
    now,
  };
  const direct = stepWaitsForOrchestrator("orchestrator", settings.app_mode);
  const change = (next: AiConfig) => {
    save({ ...settings, ai: next });
  };
  const geminiRow = rows.find((row) => row.kind === "gemini");
  const showGemini =
    (geminiRow !== undefined && geminiRow.state !== "not_installed") || roles.has("gemini");
  const switchToAntigravity = () => {
    change(movedToAntigravity(ai));
    if (shares !== null && shares.gemini > 0) form.commitShares(sharesToAntigravity(shares));
  };
  // The pool lists the person's own agents, any with a share and any a worker machine has or
  // has switched off (#2505: its machine switches live only here), in the usual order.
  const poolKinds = AGENTS.filter(
    (kind) =>
      (shares !== null && poolAgents(shares).includes(kind)) ||
      onWorkerMachines(kind, hosts) ||
      yours.some((card) => cardAgents(card).includes(kind) && (kind !== "gemini" || showGemini)),
  );
  const moreKinds = more.flatMap((card) =>
    cardAgents(card).filter((kind) => card !== "antigravity" || kind === "antigravity"),
  );
  // Gemini CLI stays offered with an API key while Antigravity is the person's own.
  const moreGemini = yours.includes("antigravity") && !showGemini;
  const chatItem = (
    <StepItem
      key="chat"
      step="chat"
      ai={ai}
      rows={chatRows}
      disabled={busy || store}
      busy={busy}
      onChange={change}
    >
      <FallbackEditor
        role="chat"
        ai={ai}
        rows={chatRows}
        disabled={busy || store}
        onChange={change}
      />
    </StepItem>
  );
  const draftingItem = (
    <StepItem
      key="drafting"
      step="drafting"
      ai={ai}
      rows={chatRows}
      disabled={busy || store}
      busy={busy}
      onChange={change}
    >
      <FallbackEditor
        role="drafting"
        ai={ai}
        rows={chatRows}
        disabled={busy || store}
        onChange={change}
      />
    </StepItem>
  );
  const workersItem = (
    <WorkersRole
      key="workers"
      form={form}
      settings={settings}
      rows={workerRows}
      kinds={poolKinds}
      shares={shares}
      hosts={hosts}
      dispatcher={status.reply?.status}
      hostBusy={hostBusy}
      hostError={hostError}
      onHostAgentToggle={toggleHostAgent}
      focus={focusSection === "workerAgents"}
    />
  );
  return (
    <Page
      page="codingAgents"
      title={t("agentsPage.title")}
      hint={t("agentsPage.hint")}
      onBack={form.leave}
    >
      {form.leaving !== null && (
        <LeavePrompt
          reason={form.leaving.reason}
          onStay={() => {
            form.setLeaving(null);
          }}
          onRetry={() => {
            form.setLeaving(null);
            form.save.retry();
          }}
          onDiscard={() => {
            const go = form.leaving?.go;
            if (go !== undefined) form.discard(go);
          }}
        />
      )}
      <section
        className="settings-section"
        aria-labelledby={`${ID}-yours-title`}
        data-testid={`${ID}-yours`}
      >
        <SectionHeader title={t("agentsPage.yours")} id={`${ID}-yours-title`}>
          <Button
            variant="secondary"
            aria-disabled={checking}
            onClick={() => {
              if (!checking) recheck();
            }}
            data-testid={`${ID}-recheck`}
          >
            {t("setup.recheck")}
          </Button>
        </SectionHeader>
        <p
          className="settings-status agent-cards__status"
          role="status"
          data-testid={`${ID}-checking`}
        >
          {list === null || checking ? t("assist.statusChecking") : ""}
        </p>
        {store && (
          <EmptyState role="status" data-testid={`${ID}-store`}>
            {t("assist.statusStore")}
          </EmptyState>
        )}
        {list === "failed" && (
          <ErrorBar message={t("assist.agentsFailed")} testId={`${ID}-error`} />
        )}
        {list !== null && list !== "failed" && !store && yours.length === 0 && (
          <EmptyState data-testid={`${ID}-none`}>{t("agentsPage.noneYet")}</EmptyState>
        )}
        {!store && yours.length > 0 && (
          <ul className="agent-cards" data-testid={`${ID}-cards`}>
            {yours.map((card) => (
              <AgentCard
                key={card}
                card={card}
                ctx={ctx}
                gemini={
                  card === "antigravity" && showGemini ? (
                    <GeminiVariant
                      ctx={ctx}
                      inUse={geminiInUse(ai, shares)}
                      busy={busy}
                      onSwitch={switchToAntigravity}
                    />
                  ) : null
                }
              />
            ))}
          </ul>
        )}
      </section>
      {!store && (moreKinds.length > 0 || moreGemini) && (
        <AdvancedSection testId={`${ID}-more`} label={t("agentsPage.more")}>
          <p className="settings-page__hint" data-testid={`${ID}-more-hint`}>
            {t("agentsPage.moreHint")}
          </p>
          <ul className="agent-cards agent-cards--more">
            {[...moreKinds, ...(moreGemini ? (["gemini"] as const) : [])].map((kind) => (
              <MoreItem key={kind} kind={kind} row={rows.find((row) => row.kind === kind)} />
            ))}
          </ul>
        </AdvancedSection>
      )}
      <section
        className="settings-section"
        aria-labelledby={`${ID}-roles-title`}
        data-testid={`${ID}-roles`}
      >
        <SectionHeader title={t("agentsPage.roles")} id={`${ID}-roles-title`} />
        <p className="settings-page__hint">{t("agentsPage.rolesHint")}</p>
        {/* In direct mode the roles the orchestrator runs follow the note that says so (#1372). */}
        <Card>
          {direct
            ? [draftingItem, <TitlesRole key="titles" ai={ai} />]
            : [workersItem, chatItem, draftingItem, <TitlesRole key="titles" ai={ai} />]}
        </Card>
        {direct && (
          <>
            <OrchestratorOnlyNote
              testId={`${ID}-orchestrator-only`}
              onOpenMode={() => {
                form.leaveTo(() => {
                  openSettingsAt(entryLink("mode"));
                });
              }}
            />
            <Card>{[chatItem, workersItem]}</Card>
          </>
        )}
      </section>
      <WorkerModelRulesSection
        ai={ai}
        busy={busy}
        onChange={(rules) => {
          change({ ...ai, worker_model_rules: rules });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId={`${ID}-error-save`} />}
      {!store && (
        <AdvancedSection testId={`${ID}-advanced`} label={t("agentsPage.advanced")}>
          <p className="settings-page__hint">{t("agentsPage.advancedHint")}</p>
          <AdvancedPrograms form={form} rows={workerRows} />
        </AdvancedSection>
      )}
      {form.load.state === "ready" && (
        <SaveStatus
          state={form.save.state}
          onRetry={form.save.retry}
          testId={ID}
          message={t("settings.dispatcherSaveFailed")}
        />
      )}
    </Page>
  );
}
