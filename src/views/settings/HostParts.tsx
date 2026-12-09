// Building blocks shared by the remote machine list and the "Add remote machine" assistant (#429).

import type { ReactNode } from "react";
import { t, type MessageKey } from "../../i18n";
import type { AgentId, AgentReport, DesktopUse, HostRole, UnreachCause } from "../../core/hostsApi";
import {
  checkCommand,
  desktopUseChoices,
  desktopUseOf,
  desktopUseValue,
  errorTitle,
  maxWorkerChoices,
  type Reach,
} from "./hosts";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { RequestDesktopPermissions } from "./DesktopControl";

/** A named failure: the stable reason picks the title, the message goes under details. */
export interface Problem {
  readonly reason: string | null;
  readonly message: string;
  /** Why an unreachable machine was not reached (#2538); absent where it is not known. */
  readonly cause?: UnreachCause | null;
}

/** The next step for each known cause of an unreachable machine (#2538). */
const CAUSE_HINTS: Readonly<Partial<Record<UnreachCause, MessageKey>>> = {
  name_unresolved: "hosts.unreachNameHint",
  no_answer: "hosts.unreachAsleepHint",
  ssh_closed: "hosts.unreachSshHint",
  login_refused: "hosts.unreachLoginHint",
  host_key_changed: "hosts.unreachHostKeyHint",
  satellite_failed: "hosts.unreachSatelliteHint",
};

/** The title of a problem: a machine that was reached but did not start its service says so. */
function titleOf(problem: Problem): MessageKey {
  if (problem.reason === "unreachable" && problem.cause === "satellite_failed") {
    return "hosts.errSatelliteFailed";
  }
  return errorTitle(problem.reason);
}

/** The next step for an unreachable machine: by its cause, else the general check. */
function unreachableHint(problem: Problem, reach: Reach | undefined): string {
  const key = problem.cause == null ? undefined : CAUSE_HINTS[problem.cause];
  if (key !== undefined) return t(key);
  return reach !== undefined && reach.port !== null
    ? t("hosts.unreachableHint", { port: reach.port })
    : t("hosts.unreachableHintNoPort");
}

/** Setup results the person reads in full (one line per part), not technical detail (#995). */
const READABLE = new Set(["setup_incomplete", "desktop_permission", "desktop_update"]);
/** Results a permission on the machine may settle: they offer to ask for it there. */
const PERMISSION = new Set(["setup_incomplete", "desktop_permission"]);

/**
 * Translated title of a named failure, with the technical text folded away below it. A setup
 * result is shown in full instead; with `host`, a permission it names can be requested there.
 * An unreachable machine names the next step (#1335): with `reach`, the port and the command
 * to check it by hand; with `onRetry`, a button that checks it again.
 */
export function ProblemNote({
  problem,
  testId,
  host,
  onApproved,
  reach,
  onRetry,
}: {
  readonly problem: Problem;
  readonly testId: string;
  readonly host?: string;
  readonly onApproved?: () => void;
  readonly reach?: Reach;
  readonly onRetry?: () => void;
}) {
  const readable = READABLE.has(problem.reason ?? "");
  return (
    <div className="automation-failure host-problem" role="alert" data-testid={testId}>
      <p
        className="host-problem__title"
        data-testid={`${testId}-title`}
        data-reason={problem.reason ?? ""}
      >
        {t(titleOf(problem))}
      </p>
      {readable && problem.message !== "" && (
        <p className="host-problem__text" data-testid={`${testId}-message`}>
          {problem.message}
        </p>
      )}
      {readable && (
        <p className="settings-status" data-testid={`${testId}-hint`}>
          {t(
            problem.reason === "desktop_update"
              ? "hosts.desktopUpdateHint"
              : "hosts.permissionHint",
          )}
        </p>
      )}
      {(problem.reason === "no_build" || problem.reason === "no_toolchain") && (
        <p className="settings-status" data-testid={`${testId}-hint`}>
          {t(problem.reason === "no_build" ? "hosts.noBuildHint" : "hosts.noToolchainHint")}
        </p>
      )}
      {problem.reason === "unreachable" && (
        <>
          <p className="settings-status" data-testid={`${testId}-hint`}>
            {unreachableHint(problem, reach)}
          </p>
          {reach !== undefined && (
            <p className="settings-status" data-testid={`${testId}-check`}>
              {t("hosts.unreachableCheck")} <code dir="ltr">{checkCommand(reach)}</code>
            </p>
          )}
          {onRetry !== undefined && (
            <div className="automation-actions">
              <Button variant="secondary" onClick={onRetry} data-testid={`${testId}-retry`}>
                {t("hosts.versionRetry")}
              </Button>
            </div>
          )}
        </>
      )}
      {host !== undefined && PERMISSION.has(problem.reason ?? "") && (
        <RequestDesktopPermissions
          name={host}
          testId={`${testId}-request`}
          onApproved={onApproved}
        />
      )}
      {!readable && problem.message !== "" && (
        <details className="automation-excerpt" data-testid={`${testId}-details`}>
          <summary data-testid={`${testId}-details-toggle`}>{t("hosts.details")}</summary>
          <pre tabIndex={0} data-testid={`${testId}-message`}>
            {problem.message}
          </pre>
        </details>
      )}
    </div>
  );
}

/** A labelled text input with a quiet hint; `testId` prefixes the wrapper and the input. */
export function Field({
  testId,
  label,
  hint,
  value,
  invalid,
  disabled,
  readOnly = false,
  inputRef,
  type = "text",
  inputMode,
  autoComplete = "off",
  onChange,
  onBlur,
}: {
  readonly testId: string;
  readonly label: string;
  readonly hint?: string;
  readonly value: string;
  readonly invalid: boolean;
  readonly disabled: boolean;
  /** Keeps the field focusable while a request runs, unlike `disabled` (#1336). */
  readonly readOnly?: boolean;
  readonly inputRef?: React.Ref<HTMLInputElement>;
  readonly type?: "text" | "password";
  readonly inputMode?: "numeric";
  readonly autoComplete?: string;
  readonly onChange: (value: string) => void;
  readonly onBlur?: () => void;
}) {
  return (
    <div className="settings-labels wizard-field" data-testid={testId}>
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {label}
      </label>
      <Input
        ref={inputRef}
        id={`${testId}-input`}
        type={type}
        inputMode={inputMode}
        autoComplete={autoComplete}
        autoCapitalize="off"
        spellCheck={false}
        value={value}
        disabled={disabled}
        readOnly={readOnly}
        aria-invalid={invalid}
        aria-describedby={hint === undefined ? undefined : `${testId}-hint`}
        onChange={(e) => {
          onChange(e.target.value);
        }}
        onBlur={onBlur}
        data-testid={`${testId}-input`}
      />
      {hint !== undefined && (
        <span
          className={`wizard-hint${invalid ? " wizard-hint--problem" : ""}`}
          id={`${testId}-hint`}
          data-testid={`${testId}-hint`}
        >
          {hint}
        </span>
      )}
    </div>
  );
}

/**
 * "Workers at once" for one machine (#967): automatic (one per `coresPerWorker` cores, shown
 * with its value once known) or a smaller number for a less powerful machine. Saves on change;
 * absent where automatic already means one.
 */
export function MaxWorkersField({
  testId,
  value,
  auto,
  coresPerWorker,
  disabled,
  onChange,
}: {
  readonly testId: string;
  /** The stored maximum; `null` = automatic. */
  readonly value: number | null;
  /** The automatic value on this machine; `null` while its cores are unknown. */
  readonly auto: number | null;
  readonly coresPerWorker: number;
  readonly disabled: boolean;
  readonly onChange: (max: number | null) => void;
}) {
  const choices = maxWorkerChoices(auto, value);
  // A one-worker machine has nothing to lower: no field.
  if (choices.length === 0) return null;
  const id = `${testId}-select`;
  const hint = t("hosts.maxWorkersHint", { cores: coresPerWorker });
  return (
    <div className="host-max-workers" data-testid={testId}>
      <label className="settings-switch__hint" htmlFor={id}>
        {t("hosts.maxWorkers")}
      </label>
      <select
        id={id}
        className="input host-max-workers__select"
        title={hint}
        // Not `disabled` while the choice saves: WebKit would drop the focus to the page and a
        // following Escape would close the settings (#1336).
        aria-disabled={disabled}
        value={value === null ? "" : String(value)}
        onChange={(event) => {
          if (disabled) return;
          const picked = Number.parseInt(event.target.value, 10);
          onChange(Number.isNaN(picked) ? null : picked);
        }}
        data-testid={id}
      >
        <option value="">
          {auto === null
            ? t("hosts.maxWorkersAutoUnknown")
            : t("hosts.maxWorkersAuto", { count: auto })}
        </option>
        {choices.map((n) => (
          <option key={n} value={String(n)}>
            {n}
          </option>
        ))}
      </select>
    </div>
  );
}

/** The translated name of a desktop use, e.g. "When nobody worked there for 2 min". */
export function desktopUseLabel(use: DesktopUse): string {
  if (use.mode === "off") return t("hosts.desktopUseOff");
  if (use.mode === "always") return t("hosts.desktopUseAlways");
  return t("hosts.desktopUseIdle", { minutes: Math.max(1, Math.round(use.idle_seconds / 60)) });
}

/**
 * "Desktop tests" per machine (#995): whether workers may check apps on its desktop, and when.
 * Every ready machine that allows it is a test desktop for its platform.
 */
export function DesktopUseField({
  testId,
  name,
  value,
  disabled,
  onChange,
}: {
  readonly testId: string;
  /** The machine's name, for the hint. */
  readonly name: string;
  readonly value: DesktopUse;
  readonly disabled: boolean;
  readonly onChange: (use: DesktopUse) => void;
}) {
  const id = `${testId}-select`;
  return (
    <div className="host-max-workers" data-testid={testId}>
      <label className="settings-switch__hint" htmlFor={id}>
        {t("hosts.desktopUse")}
      </label>
      <select
        id={id}
        className="input host-max-workers__select"
        title={t("hosts.desktopUseHint", { name })}
        aria-disabled={disabled}
        value={desktopUseValue(value)}
        onChange={(event) => {
          if (disabled) return;
          onChange(desktopUseOf(event.target.value));
        }}
        data-testid={id}
      >
        {desktopUseChoices(value).map((use) => (
          <option key={desktopUseValue(use)} value={desktopUseValue(use)}>
            {desktopUseLabel(use)}
          </option>
        ))}
      </select>
    </div>
  );
}

/**
 * What a worker machine is for: AI agents work there, or it is a test machine where no agent
 * ever starts and workers of other machines only use its desktop.
 */
export function RoleField({
  testId,
  name,
  value,
  disabled,
  onChange,
}: {
  readonly testId: string;
  /** The machine's name, for the hint. */
  readonly name: string;
  readonly value: HostRole;
  readonly disabled: boolean;
  readonly onChange: (role: HostRole) => void;
}) {
  const id = `${testId}-select`;
  return (
    <div className="host-max-workers" data-testid={testId}>
      <label className="settings-switch__hint" htmlFor={id}>
        {t("hosts.roleLabel")}
      </label>
      <select
        id={id}
        className="input host-max-workers__select"
        title={t("hosts.roleHint", { name })}
        aria-disabled={disabled}
        value={value}
        onChange={(event) => {
          if (disabled) return;
          onChange(event.target.value === "test" ? "test" : "worker");
        }}
        data-testid={id}
      >
        <option value="worker">{t("hosts.roleWorker")}</option>
        <option value="test">{t("hosts.roleTest")}</option>
      </select>
    </div>
  );
}

/** Every supported agent, in the order the machine check reports them. */
const AGENT_IDS: readonly AgentId[] = [
  "claude",
  "codex",
  "antigravity",
  "gemini",
  "opencode",
  "pi",
];

/** Product names stay untranslated; the login command is what the user runs on the machine. */
const AGENT_INFO: Readonly<Record<AgentId, { readonly name: string; readonly login: string }>> = {
  claude: { name: "Claude Code", login: "claude" },
  gemini: { name: "Gemini CLI", login: "gemini" },
  codex: { name: "Codex", login: "codex login" },
  antigravity: { name: "Antigravity", login: "agy" },
  opencode: { name: "OpenCode", login: "opencode auth login" },
  pi: { name: "Pi", login: "pi" },
  // Never on a worker machine (#1821); named for completeness only.
  acp: { name: "ACP", login: "" },
};

/** The product name of an agent. */
export function agentName(id: AgentId): string {
  return AGENT_INFO[id].name;
}

/** A translated sentence with the command `{command}` set as code. */
function withCommand(key: MessageKey, command: string): ReactNode {
  const [before = "", after = ""] = t(key, { command: "\u0000" }).split("\u0000");
  return (
    <>
      {before}
      <code dir="ltr">{command}</code>
      {after}
    </>
  );
}

/**
 * The state line of one agent on the machine (#957): ready, what to do, or not installed. A
 * login the agent calls dead behind a good status (#994) asks to sign in again there.
 */
export function agentState(report: AgentReport, signedOut = false): ReactNode {
  const { login } = AGENT_INFO[report.agent];
  if (!report.installed) return t("hosts.agentNotInstalled");
  // The dispatcher's latest word beats the check from when the machine was added.
  if (signedOut || report.login === "expired") {
    return withCommand("hosts.agentLoginExpired", login);
  }
  if (!report.ready) return withCommand("hosts.agentSignedOut", login);
  if (report.login === "unknown") return withCommand("hosts.agentLoginUnknown", login);
  return report.version === null
    ? t("hosts.agentReady")
    : // Isolated, so a right-to-left language keeps the version's own order.
      t("hosts.agentReadyVersion", { version: `\u2068${report.version}\u2069` });
}

/**
 * Read-only status of every coding agent on a remote worker machine (#2505): switching agents on
 * or off lives on the Coding agents page, linked below. Sign-in transfer actions stay here.
 */
export function AgentStatusList({
  testId,
  agents,
  off,
  hint,
  aside,
  titleClassName = "settings-switch__hint",
  signedOut = [],
  logins = {},
  onOpenWorkerAgents,
}: {
  readonly testId: string;
  readonly agents: readonly AgentReport[] | null;
  /** Agents the dispatcher found signed out there since the last check. */
  readonly signedOut?: readonly AgentId[];
  /**
   * Per agent, what this computer's sign-in does there (#1259): a state line in place of the
   * agent's own, and the action that goes with it, below the row.
   */
  readonly logins?: Partial<
    Record<AgentId, { readonly hint?: ReactNode; readonly action?: ReactNode }>
  >;
  readonly off: readonly AgentId[];
  /** Quiet line under the title. */
  readonly hint?: string;
  /** Shown beside the title, e.g. "Checked 2 min ago". */
  readonly aside?: ReactNode;
  /** Style of the visible title: quiet in a list row, a field label in the assistant. */
  readonly titleClassName?: string;
  /** Opens Coding agents -> Workers where agents are switched on or off (#2505). */
  readonly onOpenWorkerAgents?: () => void;
}) {
  const rows = AGENT_IDS.map((id) => {
    const isOff = off.includes(id);
    const report = agents?.find((a) => a.agent === id) ?? null;
    return {
      id,
      isOff,
      state: isOff
        ? t("hosts.agentOff")
        : (logins[id]?.hint ??
          (report === null
            ? t("hosts.agentNotChecked")
            : agentState(report, signedOut.includes(id)))),
      action: isOff ? undefined : logins[id]?.action,
    };
  });
  return (
    <div
      className="host-agents"
      role="group"
      aria-labelledby={`${testId}-title`}
      data-testid={testId}
    >
      <div className="host-agents__head">
        <span className={titleClassName} id={`${testId}-title`}>
          {t("hosts.agentsTitle")}
        </span>
        {aside}
      </div>
      {hint !== undefined && <p className="wizard-hint">{hint}</p>}
      <ul className="host-agents__list">
        {rows.map((row) => (
          <li
            key={row.id}
            className={`host-agents__item${row.isOff ? " host-agents__item--off" : ""}`}
            data-testid={`${testId}-${row.id}`}
          >
            <div className="host-agents__row">
              <span className="host-agents__name">{agentName(row.id)}</span>
              <span
                className="settings-switch__hint host-agents__state"
                data-testid={`${testId}-${row.id}-state`}
              >
                {row.state}
              </span>
            </div>
            {row.action !== undefined && (
              <div
                className="host-agents__login host-agents__login--flat"
                data-testid={`${testId}-${row.id}-login`}
              >
                {row.action}
              </div>
            )}
          </li>
        ))}
      </ul>
      {onOpenWorkerAgents !== undefined && (
        <div className="host-agents__footer">
          <Button
            variant="secondary"
            onClick={onOpenWorkerAgents}
            data-testid={`${testId}-open-agents`}
          >
            {t("hosts.agentsManage")}
          </Button>
        </div>
      )}
    </div>
  );
}

export function WakeHostButton({
  busy,
  onWake,
  testId,
}: {
  readonly busy: boolean;
  readonly onWake: () => void;
  readonly testId: string;
}) {
  return (
    <Button variant="secondary" busy={busy} onClick={onWake} data-testid={`${testId}-wake`}>
      {t("hosts.wakeNow")}
    </Button>
  );
}
