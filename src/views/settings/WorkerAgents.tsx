// The worker agents (#963): one control for which agents the workers start on. Every agent sits in
// its row with its readiness, its share of the new workers and the model its workers run; the
// shares always add up to 100, and they are exactly what the dispatcher follows.

import { useState } from "react";
import type { AgentRow } from "../../core/agent";
import {
  AGENT_NAME,
  AGENTS,
  modelLabel,
  recommendedModel,
  stepModels,
  storedWorkerModel,
  takesModel,
  typedModel,
  workerModel,
} from "../../core/aiModels";
import type { AgentId, HostEntry } from "../../core/hostsApi";
import type { AgentKind, AiConfig, DispatcherStatus, MachineModel } from "../../core/types";
import { t } from "../../i18n";
import { AgentLogo } from "../../ui/AgentLogo";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { AGENT_ID } from "./agentsModel";
import { Switch } from "./GeneralPages";
import { agentState } from "./HostParts";
import { hostSlug, loginRow, signedOutAgents } from "./hosts";
import { ModelSource, useModelCatalogs } from "./ModelSource";
import {
  canToggleAgent,
  comebackShare,
  toggleAgent,
  withShare,
  type RememberedShares,
  type Shares,
} from "./workerPool";

const ID = "settings-worker-agents";

/** No machine saving its switches. */
const NONE_BUSY: ReadonlySet<string> = new Set();

const WHY_KEY = {
  not_offered: "settings.workerModelNotOffered",
  older_version: "settings.workerModelOlder",
  unknown: "settings.workerModelUnknown",
  refused: "settings.workerModelRefused",
} as const;

/**
 * What a machine's workers run instead of the chosen model, and why (its agent there lacks or
 * refused it): "Codex on winpc doesn't offer this model. Its workers there run GPT-6-Astra."
 */
export function machineModelText(note: MachineModel): string {
  const agent = AGENT_NAME[note.agent];
  const why = t(WHY_KEY[note.why], {
    agent,
    machine: note.host,
    version: note.version ?? "?",
  });
  const uses =
    note.uses === undefined
      ? t("settings.workerModelUsesDefault", { agent })
      : t("settings.workerModelUses", { model: modelLabel(note.uses) });
  return `${why} ${uses}`;
}

/** Whether `kind` can start workers here; unknown (still checking) counts as ready. */
function agentReadyIn(rows: readonly AgentRow[], kind: AgentKind): boolean {
  const row = rows.find((candidate) => candidate.kind === kind);
  return row === undefined || row.state === "ready";
}

function stateText(row: AgentRow | undefined): string {
  if (row === undefined) return "";
  if (row.state === "ready") {
    const ready = t("assist.agentReady");
    return row.version === null ? ready : `${ready} · ${row.version}`;
  }
  return t(row.state === "not_installed" ? "assist.agentNotInstalled" : "assist.agentNotLoggedIn");
}

/**
 * The model id of an agent without a list (OpenCode, Pi; #1821), typed as the agent names it
 * (`provider/model`); saved on leaving the field or on Return, empty runs its own default.
 */
export function TypedModel({
  models,
  label,
  value,
  disabled,
  className,
  testId,
  onCommit,
}: {
  readonly models: readonly string[];
  readonly label: string;
  readonly value: string;
  readonly disabled: boolean;
  readonly className: string;
  readonly testId: string;
  readonly onCommit: (model: string) => void;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    if (typed === null) return;
    setTyped(null);
    if (typed.trim() !== value) onCommit(typed.trim());
  };
  if (models.length > 0) {
    const choices = new Set(models);
    if (value !== "") choices.add(value);
    return (
      <select
        className={`input ${className}`}
        aria-label={label}
        disabled={disabled}
        value={value}
        data-testid={testId}
        onChange={(event) => {
          onCommit(event.target.value);
        }}
      >
        <option value="">{t("assist.modelTypedDefault")}</option>
        {[...choices].map((model) => (
          <option key={model} value={model}>
            {model}
          </option>
        ))}
      </select>
    );
  }
  return (
    <Input
      className={className}
      type="text"
      autoComplete="off"
      autoCapitalize="off"
      spellCheck={false}
      aria-label={label}
      placeholder={t("assist.modelTypedDefault")}
      readOnly={disabled}
      aria-disabled={disabled}
      value={typed ?? value}
      onChange={(e) => {
        setTyped(e.target.value);
      }}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          commit();
        }
      }}
      data-testid={testId}
    />
  );
}

/** What Gitoodo cannot see of `kind`'s workers or where they cannot run (#1821). */
function agentNotes(kind: AgentKind): string[] {
  switch (kind) {
    case "claude_code":
    case "codex":
    case "antigravity":
      return [];
    case "gemini":
      return [t("settings.workerPoolNoLimits")];
    case "opencode":
    case "pi":
      return [
        t("settings.workerPoolNoUsage"),
        t("settings.workerPoolNoGuard", { agent: AGENT_NAME[kind] }),
      ];
    case "acp":
      return [t("settings.workerPoolNoUsage"), t("settings.workerPoolAcpGuard")];
  }
}

/** Expandable list of remote worker machines with an on/off switch for one agent (#2505). */
function WorkerAgentMachines({
  id,
  kind,
  hosts,
  dispatcher,
  busy,
  hostBusy,
  hostError,
  onToggle,
}: {
  readonly id: string;
  readonly kind: AgentKind;
  readonly hosts: readonly HostEntry[];
  readonly dispatcher: DispatcherStatus | null | undefined;
  readonly busy: boolean;
  readonly hostBusy: ReadonlySet<string>;
  readonly hostError: { readonly host: string; readonly agent: AgentKind } | null;
  readonly onToggle: (host: string, agent: AgentId, on: boolean) => void;
}) {
  const agentId = AGENT_ID[kind];
  const onCount = hosts.filter((host) => !host.agents_off.includes(agentId)).length;
  return (
    <details className="worker-agent__machines" data-testid={`${id}-machines`}>
      <summary className="worker-agent__machines-summary" data-testid={`${id}-machines-toggle`}>
        {t("agentsPage.workerMachinesSummary", { on: onCount, total: hosts.length })}
      </summary>
      <ul className="worker-agent__machines-list">
        {hosts.map((host) => {
          const slug = hostSlug(host.name);
          const report = host.checked?.agents.find((entry) => entry.agent === agentId) ?? null;
          const signedOut = signedOutAgents(dispatcher, host.name).includes(agentId);
          const login = loginRow(dispatcher, host.name, agentId, host.login_transfer_off ?? []);
          const hint =
            login?.kind === "used"
              ? t("hosts.loginUsed")
              : report === null
                ? t("hosts.agentNotChecked")
                : agentState(report, signedOut);
          return (
            <li key={host.name} className="worker-agent__machine">
              <Switch
                testId={`${id}-machine-${slug}`}
                label={host.name}
                hint={hint}
                checked={!host.agents_off.includes(agentId)}
                disabled={busy || hostBusy.has(host.name)}
                onChange={(on) => {
                  onToggle(host.name, agentId, on);
                }}
              />
              {hostError?.host === host.name && hostError.agent === kind && (
                <p
                  className="worker-agent__machine-error"
                  role="alert"
                  data-testid={`${id}-machine-${slug}-error`}
                >
                  {t("agentsPage.workerMachineSaveFailed", { host: host.name })}
                </p>
              )}
            </li>
          );
        })}
      </ul>
    </details>
  );
}

function WorkerAgent({
  kind,
  row,
  shares,
  ai,
  busy,
  rows,
  listed,
  machines,
  hosts,
  dispatcher,
  hostBusy,
  hostError,
  limits,
  onLimit,
  onToggle,
  onShares,
  onModel,
  onHostAgentToggle,
}: {
  readonly kind: AgentKind;
  readonly row: AgentRow | undefined;
  readonly shares: Shares;
  readonly ai: AiConfig | undefined;
  readonly busy: boolean;
  readonly rows: readonly AgentRow[];
  /** The agents the list shows; only those take a share another one gives up (#2504). */
  readonly listed: readonly AgentKind[];
  /** The machines whose workers of this agent run another model. */
  readonly machines: readonly MachineModel[];
  /** Remote worker machines configured for this computer (#2505). */
  readonly hosts: readonly HostEntry[];
  readonly dispatcher?: DispatcherStatus | null | undefined;
  readonly hostBusy: ReadonlySet<string>;
  readonly hostError: { readonly host: string; readonly agent: AgentKind } | null;
  readonly limits?: Partial<Record<AgentKind, number>> | null | undefined;
  readonly onLimit?: ((kind: AgentKind, cap: number | null) => void) | undefined;
  readonly onToggle: (on: boolean) => void;
  readonly onShares: (shares: Shares) => void;
  readonly onModel: (kind: AgentKind, model: string) => void;
  readonly onHostAgentToggle?: ((host: string, agent: AgentId, on: boolean) => void) | undefined;
}) {
  const id = `${ID}-${kind}`;
  const name = AGENT_NAME[kind];
  const share = shares[kind];
  const enabled = share > 0;
  const unready = row !== undefined && row.state !== "ready" ? row : undefined;
  const ready = unready === undefined;
  // Not ready and without a share: nothing to set until it is; with one, it can still go to 0.
  const locked = !ready && share === 0;
  // Ready but at 0 %: it gets no new workers (#2504); beside its switch, one click gives it
  // an equal share again. An agent still being checked (no row yet) shows nothing.
  const idle = ready && row !== undefined && share === 0;
  const back = comebackShare(shares, kind);
  const takes = (other: AgentKind) => listed.includes(other) && agentReadyIn(rows, other);
  const toggleable = canToggleAgent(shares, kind, ready, takes);
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    if (typed === null) return;
    setTyped(null);
    const value = Number(typed.trim());
    if (typed.trim() === "" || !Number.isFinite(value) || Math.round(value) === share) return;
    onShares(withShare(shares, kind, value, takes));
  };
  // The lists of the installed CLIs; the picker shows them once they arrive.
  useModelCatalogs();
  const models = stepModels("orchestrator", kind);
  const picked = workerModel(ai, kind);
  const recommended = recommendedModel("orchestrator", kind);
  const look =
    unready === undefined
      ? "fits"
      : unready.state === "not_logged_in"
        ? "needs-change"
        : "unsupported";
  return (
    <li
      className={`worker-agent worker-agent--${look}${enabled ? "" : " worker-agent--off"}`}
      data-testid={id}
    >
      <div className="worker-agent__row">
        <div className="worker-agent__head">
          <Switch
            testId={`${id}-enabled`}
            label={t("agentsPage.workerGetsWorkers", { agent: name })}
            hideLabel
            checked={enabled}
            disabled={busy || !toggleable}
            onChange={onToggle}
          />
          <span className="worker-agent__logo" aria-hidden="true">
            <AgentLogo agent={kind} size={20} />
          </span>
          <span className="worker-agent__title">
            <span className="worker-agent__name" id={`${id}-name`}>
              {name}
            </span>
            <span className="worker-agent__state" data-testid={`${id}-state`}>
              {ready && row !== undefined && <Icon name="check" />}
              {stateText(row)}
            </span>
          </span>
        </div>
        <div className="worker-agent__controls">
          <span className="worker-agent__share">
            <Input
              id={`${id}-share`}
              className="worker-agent__share-input"
              type="text"
              inputMode="numeric"
              autoComplete="off"
              aria-label={t("settings.workerPoolShare", { agent: name })}
              aria-describedby={ready ? undefined : `${id}-why`}
              aria-disabled={locked || busy}
              readOnly={locked || busy}
              value={typed ?? String(share)}
              onChange={(e) => {
                setTyped(e.target.value);
              }}
              onBlur={commit}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  commit();
                }
              }}
              data-testid={`${id}-share`}
            />
            <span className="worker-agent__unit" aria-hidden="true">
              %
            </span>
          </span>
          {onLimit && (
            <label className="worker-agent__limit">
              <span className="worker-agent__limit-label">{t("settings.workerLimit")}</span>
              <Input
                className="worker-agent__limit-input"
                data-testid={`${id}-concurrency`}
                key={limits?.[kind] ?? "none"}
                type="number"
                min={1}
                max={4294967295}
                step={1}
                aria-label={name + " · " + t("settings.workerLimit")}
                placeholder="∞"
                disabled={busy}
                defaultValue={limits?.[kind] ?? ""}
                onBlur={({ currentTarget: input }) => {
                  if (!input.reportValidity()) return;
                  const cap = input.value === "" ? null : input.valueAsNumber;
                  if (cap !== (limits?.[kind] ?? null)) onLimit(kind, cap);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter") {
                    event.preventDefault();
                    event.currentTarget.blur();
                  }
                }}
              />
            </label>
          )}
          {typedModel(kind) ? (
            <TypedModel
              models={models}
              className="worker-agent__model"
              label={t("settings.workerPoolModel", { agent: name })}
              value={picked}
              disabled={busy}
              testId={`${id}-model`}
              onCommit={(model) => {
                onModel(kind, model);
              }}
            />
          ) : takesModel(kind) ? (
            <select
              className="input worker-agent__model"
              aria-label={t("settings.workerPoolModel", { agent: name })}
              disabled={busy}
              value={picked}
              onChange={(e) => {
                onModel(kind, e.target.value);
              }}
              data-testid={`${id}-model`}
            >
              {models.map((model) => (
                <option key={model} value={model}>
                  {model === recommended
                    ? t("assist.modelRecommended", { model: modelLabel(model) })
                    : modelLabel(model)}
                </option>
              ))}
            </select>
          ) : (
            <span
              className="worker-agent__model worker-agent__model--none"
              data-testid={`${id}-model`}
            >
              {t("assist.modelByArgs")}
            </span>
          )}
        </div>
      </div>
      {unready !== undefined && (
        <p className="worker-agent__why" id={`${id}-why`} data-testid={`${id}-why`}>
          {share > 0 && <>{t("settings.workerPoolUnready", { agent: name })} </>}
          {t(
            unready.state === "not_installed" ? "assist.agentWhyMissing" : "assist.agentWhyLogin",
            { agent: name },
          )}{" "}
          {unready.fix !== null && <code className="setup-command">{unready.fix}</code>}
        </p>
      )}
      {idle && (
        <p className="worker-agent__note worker-agent__idle" data-testid={`${id}-idle`}>
          {t("settings.workerPoolIdle")}{" "}
          <Button
            variant="secondary"
            className="worker-agent__comeback"
            busy={busy}
            aria-label={t("settings.workerPoolComebackLabel", { agent: name, share: String(back) })}
            data-testid={`${id}-comeback`}
            onClick={() => {
              onShares(withShare(shares, kind, back, (other) => agentReadyIn(rows, other)));
            }}
          >
            {t("settings.workerPoolComeback", { share: String(back) })}
          </Button>
        </p>
      )}
      <ModelSource
        kind={kind}
        stored={storedWorkerModel(ai, kind)}
        recommended={recommended}
        testId={`${id}-models`}
        className="worker-agent__note"
      />
      {machines.map((note) => (
        <p
          key={note.host}
          className="worker-agent__note worker-agent__machine-model"
          data-testid={`${id}-machine-model`}
        >
          {machineModelText(note)}
        </p>
      ))}
      {agentNotes(kind).length > 0 && (
        <p className="worker-agent__note" data-testid={`${id}-limits`}>
          {agentNotes(kind).join(" ")}
        </p>
      )}
      {kind !== "acp" && hosts.length > 0 && onHostAgentToggle !== undefined && (
        <WorkerAgentMachines
          id={id}
          kind={kind}
          hosts={hosts}
          dispatcher={dispatcher}
          busy={busy}
          hostBusy={hostBusy}
          hostError={hostError}
          onToggle={onHostAgentToggle}
        />
      )}
    </li>
  );
}

/**
 * Every agent side by side (Claude Code, Codex, Gemini CLI, OpenCode, Pi, the ACP agent):
 * on/off switch, readiness, share, concurrency limit, model and expandable worker machines (#963,
 * #2505). A share change adjusts the others so the sum stays 100 and saves all of them at once.
 */
export function WorkerAgents({
  shares,
  rows,
  ai,
  redistribute,
  busy,
  machineModels = [],
  hosts = [],
  dispatcher,
  hostBusy = NONE_BUSY,
  hostError = null,
  kinds = AGENTS,
  limits,
  onLimit,
  onShares,
  onModel,
  onHostAgentToggle,
}: {
  readonly shares: Shares;
  /** The worker programs as the agent list found them; empty while it loads. */
  readonly rows: readonly AgentRow[];
  readonly ai: AiConfig | undefined;
  /** Whether an agent that cannot run hands its starts to the others. */
  readonly redistribute: boolean;
  readonly busy: boolean;
  /** The dispatcher's machines that run another model than the chosen one (its status). */
  readonly machineModels?: readonly MachineModel[] | undefined;
  /** Remote worker machines configured for this computer (#2505). */
  readonly hosts?: readonly HostEntry[];
  readonly dispatcher?: DispatcherStatus | null | undefined;
  /** The machines whose switches are being saved. */
  readonly hostBusy?: ReadonlySet<string> | undefined;
  readonly hostError?: { readonly host: string; readonly agent: AgentKind } | null | undefined;
  /** The agents listed, in their order; all by default (#2206: the coding agents page lists the
   * person's own and those with a share). */
  readonly kinds?: readonly AgentKind[];
  readonly limits?: Partial<Record<AgentKind, number>> | null | undefined;
  readonly onLimit?: ((kind: AgentKind, cap: number | null) => void) | undefined;
  readonly onShares: (shares: Shares) => void;
  readonly onModel: (kind: AgentKind, model: string) => void;
  readonly onHostAgentToggle?: ((host: string, agent: AgentId, on: boolean) => void) | undefined;
}) {
  const [remembered, setRemembered] = useState<RememberedShares>({});
  return (
    <div className="worker-agents" data-testid={ID}>
      <p className="settings-switch__hint" data-testid={`${ID}-hint`}>
        {t("settings.workerPoolHint")}{" "}
        {t(redistribute ? "settings.workerPoolShiftOn" : "settings.workerPoolShiftOff")}
      </p>
      <ul className="worker-agents__list">
        {kinds.map((kind) => (
          <WorkerAgent
            key={kind}
            kind={kind}
            row={rows.find((candidate) => candidate.kind === kind)}
            shares={shares}
            ai={ai}
            busy={busy}
            rows={rows}
            listed={kinds}
            machines={machineModels.filter((note) => note.agent === kind)}
            hosts={hosts}
            dispatcher={dispatcher}
            hostBusy={hostBusy}
            hostError={hostError}
            limits={limits}
            onLimit={onLimit}
            onToggle={(on) => {
              const next = toggleAgent(
                shares,
                remembered,
                kind,
                on,
                (other) => kinds.includes(other) && agentReadyIn(rows, other),
              );
              setRemembered(next.remembered);
              if (next.shares !== shares) onShares(next.shares);
            }}
            onShares={onShares}
            onModel={onModel}
            onHostAgentToggle={onHostAgentToggle}
          />
        ))}
      </ul>
    </div>
  );
}
