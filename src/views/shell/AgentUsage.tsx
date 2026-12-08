import {
  Fragment,
  useEffect,
  useEffectEvent,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { useDispatcherStatus } from "./useDispatcherStatus";
import {
  agentViews,
  compactLine,
  checkAllowed,
  CHECK_PAUSE_MS,
  meteredAgents,
  highestPercent,
  inLabel,
  resumeResult,
  signInCommand,
  usageView,
  type AgentView,
  type MachineWindows,
  type Pause,
  type ResumeResult,
  type UsageReason,
  type UsageView,
  type WindowView,
} from "../../core/agentUsage";
import { AGENT_NAME } from "../../core/aiModels";
import { agentLogin, dispatcherRecheck, limitOpenPending, subscribe } from "../../core/api";
import type { AgentKind, LimitWarning } from "../../core/types";
import {
  formatAge,
  formatCount,
  formatPercent,
  formatSoon,
  t,
  tp,
  type MessageKey,
} from "../../i18n";
import { isHalted, useControlState } from "../../state/halt";
import { useRouter } from "../../state/router";
import { useNow } from "../../state/sync";
import { workerCount, type WorkerCount } from "./workerPlaces";
import { AgentIcon } from "../../ui/AgentIcon";
import { Button } from "../../ui/Button";
import "./AgentUsage.css";

type Ready = Extract<UsageView, { kind: "ready" }>;

const TONE_TEXT: Readonly<Record<Ready["tone"], MessageKey>> = {
  ok: "limits.ok",
  throttled: "limits.throttled",
  locked: "limits.locked",
};

/** A value younger than this reads "current" instead of its age. */
const FRESH_MS = 90_000;

function reasonText(reason: UsageReason, name: string, now: number): string {
  switch (reason.kind) {
    case "not_signed_in":
      return t("limits.reasonNotSignedIn", { agent: name });
    case "rate_limited":
      return t("limits.reasonRateLimited", { time: formatSoon(reason.until, now) });
    case "failed":
      return reason.retryAt === null
        ? t("limits.reasonFailed", { time: "–" })
        : t("limits.reasonFailed", { time: formatSoon(reason.retryAt, now) });
    case "not_installed":
      return t("limits.reasonNotInstalled");
    case "unsupported":
      return t("limits.reasonUnsupported");
    case "waiting":
      return t("limits.reasonWaiting");
  }
}

function shortReason(reason: UsageReason, now: number): string {
  switch (reason.kind) {
    case "not_signed_in":
      return t("limits.shortNotSignedIn");
    case "rate_limited":
      return t("limits.shortRateLimited", { time: formatSoon(reason.until, now) });
    case "failed":
      return t("limits.shortFailed");
    case "not_installed":
      return t("limits.shortNotInstalled");
    case "unsupported":
      return t("limits.shortUnsupported");
    case "waiting":
      return t("limits.shortWaiting");
  }
}

/** "paused until 14:20", or "paused until reset" when the end is unknown. */
function pausedShort(paused: Pause, now: number): string {
  return paused.until === null
    ? t("limits.lockedOpenShort")
    : t("limits.lockedShort", { time: formatSoon(paused.until, now) });
}

/** "5 Std. 34 % · Woche 21 %", the lock, or the age of an old value. */
function windowsSummary(view: Ready, now: number): string {
  if (view.lockedUntil !== null) {
    return t("limits.lockedShort", { time: formatSoon(view.lockedUntil, now) });
  }
  const parts: string[] = [];
  if (view.fiveHour !== null) {
    parts.push(`${t("limits.fiveHourShort")} ${formatPercent(view.fiveHour.percent)}`);
  }
  if (view.sevenDay !== null) {
    parts.push(`${t("limits.weekShort")} ${formatPercent(view.sevenDay.percent)}`);
  }
  if (view.stale && view.updatedAt !== null) {
    parts.push(formatAge(Math.max(0, now - view.updatedAt)));
  }
  return parts.join(" · ");
}

function agentSummary(agent: AgentView, now: number): string {
  if (agent.paused !== null) return pausedShort(agent.paused, now);
  if (agent.empty && agent.view.lockedUntil === null) {
    return shortReason(agent.reason ?? { kind: "waiting" }, now);
  }
  return windowsSummary(agent.view, now);
}

/** One agent's part of the label when several report: its highest value, lock or reason. */
interface BarPart {
  readonly id: AgentKind;
  readonly name: string;
  readonly value: string;
  /** Paused at its limit: the part takes the waiting colour. */
  readonly paused: boolean;
}

/** The label's parts when several agents report (#966: the bar shows their icons); else null. */
function barParts(agents: readonly AgentView[], now: number): readonly BarPart[] | null {
  const shown = agents.filter(inLabel);
  if (shown.length <= 1) return null;
  return shown.map((agent) => {
    const highest = highestPercent(agent);
    const value =
      agent.paused !== null
        ? pausedShort(agent.paused, now)
        : highest === null
          ? shortReason(agent.reason ?? { kind: "waiting" }, now)
          : formatPercent(highest);
    return { id: agent.id, name: agent.name, value, paused: agent.paused !== null };
  });
}

/**
 * The compact label: one agent with its windows, several with their highest value each.
 * Agents that can never report (not installed, no limits) stay out unless nothing else is left.
 */
function barSummary(view: Ready, agents: readonly AgentView[], now: number): string {
  if (agents.length === 0) {
    return windowsSummary(view, now) || shortReason({ kind: "waiting" }, now);
  }
  const parts = barParts(agents, now);
  if (parts === null) {
    const only = agents.find(inLabel) ?? agents[0];
    return only === undefined ? "" : agentSummary(only, now);
  }
  return parts.map((part) => `${part.name} ${part.value}`).join(" · ");
}

/** The visible label: with several agents each one's icon stands in for its name (#966). */
function BarLabel({ text, parts }: { text: string; parts: readonly BarPart[] | null }) {
  if (parts === null) return <span className="usage__summary">{text}</span>;
  const [before = "", after = ""] = t("limits.bar", { summary: "\u0000" }).split("\u0000");
  return (
    <span className="usage__summary usage__summary--parts">
      {before}
      {parts.map((part, index) => (
        <Fragment key={part.id}>
          {index > 0 && " · "}
          <span className="usage__part" data-paused={part.paused ? "true" : undefined}>
            <AgentIcon agent={part.id} model={null} decorative />
            {part.value}
          </span>
        </Fragment>
      ))}
      {after}
    </span>
  );
}

function WindowRow({
  label,
  window,
  threshold,
  now,
  testId,
}: {
  label: string;
  window: WindowView | null;
  threshold: number;
  now: number;
  testId: string;
}) {
  if (window === null) return null;
  return (
    <div className="usage__row" data-testid={testId}>
      <dt>{label}</dt>
      <dd>
        <span className="usage__value">{formatPercent(window.percent)}</span>
        {window.resetsAt !== null && (
          <span className="usage__reset">
            {t("limits.resets", { time: formatSoon(window.resetsAt, now) })}
          </span>
        )}
        <span
          className="usage__meter"
          data-high={window.percent >= threshold ? "true" : undefined}
          aria-hidden="true"
        >
          <span style={{ inlineSize: `${String(Math.min(100, window.percent))}%` }} />
        </span>
      </dd>
    </div>
  );
}

/** "Check limits now" for all agents: on its way, done at `at` (epoch ms), or failed at `at`. */
type CheckAll =
  | { readonly kind: "idle" }
  | { readonly kind: "checking" }
  | { readonly kind: "done"; readonly at: number }
  | { readonly kind: "failed"; readonly at: number };

/**
 * "Check limits now" under the title: asks every agent's usage again on every machine, e.g.
 * after a plan change, instead of waiting for the known reset. At most every 30 seconds; the
 * note says when it last checked.
 */
function CheckAllAction({
  check,
  resting: rested,
  now,
  onCheck,
}: {
  check: CheckAll;
  /** Within 30 seconds of the last check: the button waits. */
  resting: boolean;
  now: number;
  onCheck: () => void;
}) {
  const checking = check.kind === "checking";
  const resting = !checking && rested;
  const note =
    check.kind === "done"
      ? t("limits.checkAllDone", { age: formatAge(Math.max(0, now - check.at)) })
      : check.kind === "failed"
        ? t("limits.checkAllFailed")
        : null;
  return (
    <div className="usage__check">
      <Button
        variant="secondary"
        className="usage__check-button"
        aria-disabled={checking || resting}
        aria-busy={checking}
        title={t("limits.checkAllHint")}
        onClick={() => {
          // Stays focusable while it checks (a disabled button would drop the focus).
          if (!checking && !resting) onCheck();
        }}
        data-testid="shell-usage-check-all"
      >
        {checking && <span className="usage__spinner" aria-hidden="true" />}
        {checking ? t("limits.checkAllChecking") : t("limits.checkAll")}
      </Button>
      <p className="usage__check-note" role="status" data-testid="shell-usage-check-note">
        {note}
      </p>
    </div>
  );
}

/** "Sign in with another account": the terminal is open, or it could not be opened. */
type SignIn = "opened" | "failed";

/** "Resume now" of one agent: the check is on its way, or what it found. */
type Resume = { readonly kind: "checking" } | ResumeResult;

/** The state line: paused with its end, or the tone of the values. */
function stateText(agent: AgentView, now: number): string {
  const { view, paused } = agent;
  if (paused !== null) {
    return paused.until === null
      ? t("limits.lockedOpen")
      : t("limits.locked", { time: formatSoon(paused.until, now) });
  }
  return view.tone === "locked" && view.lockedUntil !== null
    ? t("limits.locked", { time: formatSoon(view.lockedUntil, now) })
    : t(TONE_TEXT[view.tone], { threshold: formatPercent(view.thresholdPercent) });
}

/** What the last "Resume now" found while the agent is still paused; `null` before one. */
function resumeNote(resume: Resume | undefined, now: number): string | null {
  switch (resume?.kind) {
    case "still":
      return resume.until === null
        ? t("limits.stillLimitedOpen")
        : t("limits.stillLimited", { time: formatSoon(resume.until, now) });
    case "rate_limited":
      return t("limits.reasonRateLimited", { time: formatSoon(resume.until, now) });
    default:
      return null;
  }
}

/** "Resume now" under the state line of a paused agent, with what the last check found. */
function ResumeAction({
  agent,
  resume,
  signIn,
  now,
  onResume,
  onSignIn,
}: {
  agent: AgentView;
  resume: Resume | undefined;
  signIn: SignIn | undefined;
  now: number;
  onResume: (agent: AgentKind) => void;
  onSignIn: (agent: AgentKind) => void;
}) {
  const checking = resume?.kind === "checking";
  const command = signInCommand(agent.id);
  const note =
    resumeNote(resume, now) ??
    (signIn === "opened"
      ? t("limits.switchAccountNote")
      : signIn === "failed" && command !== null
        ? t("limits.switchAccountFailed", { command })
        : null);
  return (
    <div className="usage__resume">
      <div className="usage__resume-actions">
        <Button
          variant="secondary"
          className="usage__resume-button"
          aria-disabled={checking}
          aria-busy={checking}
          title={t("limits.resumeHint")}
          onClick={() => {
            // Stays focusable while it checks (a disabled button would drop the focus).
            if (!checking) onResume(agent.id);
          }}
          data-testid={`shell-usage-resume-${agent.id}`}
        >
          {checking ? t("limits.resumeChecking") : t("limits.resumeNow")}
        </Button>
        {command !== null && (
          <Button
            variant="secondary"
            title={t("limits.switchAccountHint", { agent: agent.name })}
            onClick={() => {
              onSignIn(agent.id);
            }}
            data-testid={`shell-usage-sign-in-${agent.id}`}
          >
            {t("limits.switchAccount")}
          </Button>
        )}
      </div>
      <p
        className="usage__resume-note"
        role="status"
        data-testid={`shell-usage-resume-note-${agent.id}`}
      >
        {note}
      </p>
    </div>
  );
}

/** "5 Std. 12 % · Woche 3 %" of one worker machine, or its pause. */
function machineSummary(machine: MachineWindows, now: number): string {
  if (machine.lockedUntil !== null) {
    return t("limits.lockedShort", { time: formatSoon(machine.lockedUntil, now) });
  }
  const parts: string[] = [];
  if (machine.fiveHour !== null) {
    parts.push(`${t("limits.fiveHourShort")} ${formatPercent(machine.fiveHour.percent)}`);
  }
  if (machine.sevenDay !== null) {
    parts.push(`${t("limits.weekShort")} ${formatPercent(machine.sevenDay.percent)}`);
  }
  return parts.join(" · ");
}

/** The worker machines' own windows of one agent, one line each. */
function MachineRows({ agent, now }: { agent: AgentView; now: number }) {
  if (agent.machines.length === 0) return null;
  return (
    <dl className="usage__list usage__machines" data-testid={`shell-usage-machines-${agent.id}`}>
      {agent.machines.map((machine) => (
        <div className="usage__row usage__machine" key={machine.name}>
          <dt>{machine.name}</dt>
          <dd className="usage__value">{machineSummary(machine, now)}</dd>
        </div>
      ))}
    </dl>
  );
}

/**
 * An agent that can never show a value, or whose sign-in is no longer served, as one line: its
 * name and why; the ended Gemini CLI sign-in links to the settings of the worker agents.
 */
function CompactAgent({ agent, now }: { agent: AgentView; now: number }) {
  const { openSettingsAt } = useRouter();
  return (
    <section
      className="usage__agent usage__agent--compact"
      data-testid={`shell-usage-agent-${agent.id}`}
    >
      <p className="usage__compact" data-testid={`shell-usage-reason-${agent.id}`}>
        <AgentIcon agent={agent.id} model={null} decorative />
        <span className="usage__compact-name">{agent.name}:</span>{" "}
        <span className="usage__compact-text">
          {agent.subscriptionEnded
            ? t("limits.subscriptionEnded")
            : shortReason(agent.reason ?? { kind: "unsupported" }, now)}
        </span>
      </p>
      {agent.subscriptionEnded && (
        <Button
          variant="secondary"
          className="usage__compact-link"
          onClick={() => {
            openSettingsAt("worker-agents");
          }}
          data-testid={`shell-usage-settings-${agent.id}`}
        >
          {t("limits.toSettings")}
        </Button>
      )}
    </section>
  );
}

/** One coding agent: name and age, its windows or why there are none, one stale note. */
function AgentSection({
  agent,
  now,
  resume,
  signIn,
  onResume,
  onSignIn,
}: {
  agent: AgentView;
  now: number;
  resume: Resume | undefined;
  signIn: SignIn | undefined;
  onResume: (agent: AgentKind) => void;
  onSignIn: (agent: AgentKind) => void;
}) {
  const { view } = agent;
  if (compactLine(agent)) return <CompactAgent agent={agent} now={now} />;
  const age = view.updatedAt === null ? null : Math.max(0, now - view.updatedAt);
  // The stale note already names a rate limit; the resume note does not repeat it.
  const staleSaysWhy = view.stale && agent.reason?.kind === "rate_limited";
  return (
    <section className="usage__agent" data-testid={`shell-usage-agent-${agent.id}`}>
      <header className="usage__agent-head" data-testid={`shell-usage-agent-${agent.id}-head`}>
        <h3 className="usage__agent-name">
          <AgentIcon agent={agent.id} model={null} decorative />
          {agent.name}
        </h3>
        {!agent.empty && age !== null && (
          <span className="usage__age" data-testid={`shell-usage-age-${agent.id}`}>
            {age < FRESH_MS && !view.stale ? t("limits.current") : formatAge(age)}
          </span>
        )}
      </header>
      {agent.empty && view.lockedUntil === null && agent.paused === null ? (
        <>
          <p className="usage__reason" data-testid={`shell-usage-reason-${agent.id}`}>
            {reasonText(agent.reason ?? { kind: "waiting" }, agent.name, now)}
          </p>
          <MachineRows agent={agent} now={now} />
        </>
      ) : (
        <>
          <p
            className="usage__state"
            data-tone={view.tone}
            data-testid={`shell-usage-state-${agent.id}`}
          >
            <span className="usage__dot" data-tone={view.tone} aria-hidden="true" />
            {stateText(agent, now)}
          </p>
          {agent.paused !== null && (
            <ResumeAction
              agent={agent}
              resume={staleSaysWhy && resume?.kind === "rate_limited" ? undefined : resume}
              signIn={signIn}
              now={now}
              onResume={onResume}
              onSignIn={onSignIn}
            />
          )}
          <dl className="usage__list">
            <WindowRow
              label={t("limits.fiveHour")}
              window={view.fiveHour}
              threshold={view.thresholdPercent}
              now={now}
              testId={`shell-usage-${agent.id}-five-hour`}
            />
            <WindowRow
              label={t("limits.week")}
              window={view.sevenDay}
              threshold={view.thresholdPercent}
              now={now}
              testId={`shell-usage-${agent.id}-week`}
            />
          </dl>
          <MachineRows agent={agent} now={now} />
          {view.stale && (
            <p className="usage__stale" data-testid={`shell-usage-stale-${agent.id}`}>
              {agent.reason === null
                ? t("limits.staleNote")
                : reasonText(agent.reason, agent.name, now)}
            </p>
          )}
        </>
      )}
    </section>
  );
}

/**
 * The workers over all machines, as the status bar counts them: "10 of 10 · all busy", with
 * each machine's workers and places below.
 */
function workersValue(count: WorkerCount, view: Ready): { value: string; machines: string } {
  switch (count.kind) {
    case "counting": {
      const value = t("limits.workersValue", {
        count: formatCount(count.running),
        max: formatCount(count.places),
      });
      const rest = count.free > 0 ? tp("workerBar.free", count.free) : t("workerBar.full");
      return { value: `${value} · ${rest}`, machines: machinesText(count) };
    }
    case "stopped":
      return {
        value: count.reason === "halted" ? t("limits.workersHalted") : t("limits.workersPaused"),
        machines: machinesText(count),
      };
    default:
      return {
        value: t("limits.workersValue", { count: view.workers, max: view.maxWorkers }),
        machines: "",
      };
  }
}

function machinesText(count: Extract<WorkerCount, { machines: unknown }>): string {
  return count.machines
    .map((m) =>
      m.online
        ? t("workerBar.machine", {
            name: m.name,
            running: formatCount(m.running),
            places: formatCount(m.places),
          })
        : t("workerBar.machineOffline", { name: m.name }),
    )
    .join(" · ");
}

function Panel({
  view,
  count,
  agents,
  now,
  id,
  titleId,
  resumes,
  signIns,
  onResume,
  onSignIn,
  check,
  checkResting,
  onCheck,
}: {
  view: Ready;
  count: WorkerCount;
  agents: readonly AgentView[];
  now: number;
  id: string;
  titleId: string;
  resumes: Partial<Record<AgentKind, Resume>>;
  signIns: Partial<Record<AgentKind, SignIn>>;
  onResume: (agent: AgentKind) => void;
  onSignIn: (agent: AgentKind) => void;
  check: CheckAll;
  checkResting: boolean;
  onCheck: () => void;
}) {
  // An older dispatcher reports no agent list: its single view is Claude Code's.
  const shown: readonly AgentView[] =
    agents.length > 0
      ? agents
      : [
          {
            id: "claude_code",
            name: AGENT_NAME.claude_code,
            subscriptionEnded: false,
            machines: [],
            view,
            // It cannot be checked again on request: its lock shows in the state line only.
            paused: null,
            empty: view.fiveHour === null && view.sevenDay === null,
            reason: view.fiveHour === null && view.sevenDay === null ? { kind: "waiting" } : null,
          },
        ];
  const workers = workersValue(count, view);
  return (
    <div
      id={id}
      className="usage__panel"
      role="dialog"
      aria-labelledby={titleId}
      tabIndex={-1}
      data-testid="shell-usage-panel"
    >
      <h2 id={titleId} className="usage__title">
        {t("limits.title")}
      </h2>
      <CheckAllAction check={check} resting={checkResting} now={now} onCheck={onCheck} />
      {shown.map((agent) => (
        <AgentSection
          key={agent.id}
          agent={agent}
          now={now}
          resume={resumes[agent.id]}
          signIn={signIns[agent.id]}
          onResume={onResume}
          onSignIn={onSignIn}
        />
      ))}
      <dl className="usage__list usage__footer">
        <div className="usage__row" data-testid="shell-usage-workers">
          <dt>{t("limits.workersAll")}</dt>
          <dd className="usage__value">{workers.value}</dd>
          {workers.machines !== "" && (
            <dd className="usage__reset" data-testid="shell-usage-workers-machines">
              {workers.machines}
            </dd>
          )}
        </div>
        <div className="usage__row" data-testid="shell-usage-queue">
          <dt>{t("limits.queue")}</dt>
          <dd className="usage__value">{view.queued}</dd>
        </div>
      </dl>
    </div>
  );
}

/** Title and text of the in-app banner, as the system notification words it. */
function warningTexts(warning: LimitWarning, now: number): { title: string; body: string } {
  const percent = (n: number) => t("limits.percent", { n });
  const window = warning.window === "five_hour" ? t("limits.fiveHour") : t("limits.week");
  const title = t("limits.warnTitle", {
    agent: AGENT_NAME[warning.agent],
    window,
    percent: percent(warning.percent),
  });
  const reset = warning.resets_at === null ? null : formatSoon(warning.resets_at * 1000, now);
  const parts = [
    t("limits.warnBody", { threshold: percent(warning.threshold), time: reset ?? "–" }),
  ];
  if (warning.paused && reset !== null) parts.push(t("limits.warnPaused", { time: reset }));
  if (warning.age_secs !== null) {
    parts.push(t("limits.warnAge", { minutes: Math.floor(warning.age_secs / 60) }));
  }
  return { title, body: parts.join(" ") };
}

function Banner({
  warning,
  now,
  onShow,
  onDismiss,
}: {
  warning: LimitWarning;
  now: number;
  onShow: () => void;
  onDismiss: () => void;
}) {
  const { title, body } = warningTexts(warning, now);
  return (
    <div className="limit-banner" role="status" data-testid="limit-warning-banner">
      <div className="limit-banner__text">
        <strong>{title}</strong>
        <span>{body}</span>
      </div>
      <div className="limit-banner__actions">
        <Button variant="secondary" onClick={onShow} data-testid="limit-warning-show">
          {t("limits.warnShow")}
        </Button>
        <Button variant="secondary" onClick={onDismiss} data-testid="limit-warning-dismiss">
          {t("limits.warnDismiss")}
        </Button>
      </div>
    </div>
  );
}

/** Whether a warning still applies: its window has not reset and is still near the threshold. */
function stillHigh(warning: LimitWarning, agents: readonly AgentView[]): boolean {
  const agent = agents.find((a) => a.id === warning.agent);
  if (agent === undefined) return true;
  const window = warning.window === "five_hour" ? agent.view.fiveHour : agent.view.sevenDay;
  return window === null || window.percent >= warning.threshold - 5;
}

/**
 * Usage limits of the coding agents in the status bar (#307, #759), orchestrator mode only:
 * "Limits: 5 Std. 34 % · Woche 21 %" at a glance, a click opens one section per agent (windows,
 * resets, age, or why there is no value). A crossed warning threshold shows a banner and
 * emphasizes the label; a click on its system notification opens the popover.
 */
export function AgentUsage() {
  const { orchestrator, reply, update } = useDispatcherStatus();
  const halted = isHalted(useControlState());
  const now = useNow(15_000);
  const [open, setOpen] = useState(false);
  const [resumes, setResumes] = useState<Partial<Record<AgentKind, Resume>>>({});
  const onResume = (agent: AgentKind) => {
    setResumes((current) => ({ ...current, [agent]: { kind: "checking" } }));
    dispatcherRecheck(agent)
      .then((answer) => {
        update(answer);
        setResumes((current) => ({ ...current, [agent]: resumeResult(answer, agent, Date.now()) }));
      })
      .catch(() => {
        // Logged by the api layer; the button is offered again.
        setResumes((current) =>
          Object.fromEntries(Object.entries(current).filter(([id]) => id !== agent)),
        );
      });
  };
  // "Sign in with another account": the terminal opened per agent. Back in the window, the
  // agents signed in there are checked at once, so a free new account resumes the workers now
  // instead of at the next usage round.
  const [signIns, setSignIns] = useState<Partial<Record<AgentKind, SignIn>>>({});
  const onSignIn = (agent: AgentKind) => {
    agentLogin(agent)
      .then(() => {
        setSignIns((current) => ({ ...current, [agent]: "opened" }));
      })
      .catch(() => {
        // Logged by the api layer; the note names the command to run by hand.
        setSignIns((current) => ({ ...current, [agent]: "failed" }));
      });
  };
  // Only agents still paused: once free, coming back to the window asks nothing.
  const recheckSignedIn = useEffectEvent((opened: readonly AgentKind[]) => {
    const paused = agentViews(reply, Date.now()).filter((agent) => agent.paused !== null);
    for (const agent of paused) if (opened.includes(agent.id)) onResume(agent.id);
  });
  useEffect(() => {
    const opened = (Object.keys(signIns) as AgentKind[]).filter((id) => signIns[id] === "opened");
    if (opened.length === 0) return undefined;
    const onFocus = () => {
      recheckSignedIn(opened);
    };
    window.addEventListener("focus", onFocus);
    return () => {
      window.removeEventListener("focus", onFocus);
    };
  }, [signIns]);
  const [check, setCheck] = useState<CheckAll>({ kind: "idle" });
  // The 30-second pause after a check ends on time, not only at the next minute tick.
  const [resting, setResting] = useState(false);
  useEffect(() => {
    if (check.kind !== "done" && check.kind !== "failed") return undefined;
    const left = check.at + CHECK_PAUSE_MS - Date.now();
    if (left <= 0) return undefined;
    const timer = window.setTimeout(() => {
      setResting(false);
    }, left);
    return () => {
      window.clearTimeout(timer);
    };
  }, [check]);
  const onCheckAll = (ids: readonly AgentKind[]) => {
    const lastAt = check.kind === "done" || check.kind === "failed" ? check.at : null;
    if (check.kind === "checking" || !checkAllowed(lastAt, Date.now())) return;
    setCheck({ kind: "checking" });
    // Each request asks its agent on this machine and every worker machine; they run together.
    Promise.all(ids.map((agent) => dispatcherRecheck(agent).then((answer) => ({ agent, answer }))))
      .then((answers) => {
        const at = Date.now();
        const last = answers.at(-1);
        if (last !== undefined) update(last.answer);
        // A still paused agent says what the check found, as after its own "Resume now".
        setResumes(
          Object.fromEntries(
            answers.map(({ agent, answer }) => [agent, resumeResult(answer, agent, at)]),
          ),
        );
        setCheck({ kind: "done", at });
        setResting(true);
      })
      .catch(() => {
        // Logged by the api layer.
        setCheck({ kind: "failed", at: Date.now() });
        setResting(true);
      });
  };
  const [warning, setWarning] = useState<LimitWarning | null>(null);
  const [banner, setBanner] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const panelId = useId();
  const titleId = useId();
  const view = usageView(orchestrator === true, reply, now);
  const ready = view.kind === "ready";

  // Focus the panel on open; a click outside closes.
  useEffect(() => {
    if (!open || !ready) return undefined;
    root.current?.querySelector<HTMLElement>(".usage__panel")?.focus();
    const onPointer = (event: PointerEvent) => {
      if (event.target instanceof Node && root.current?.contains(event.target) === true) return;
      setOpen(false);
    };
    window.addEventListener("pointerdown", onPointer);
    return () => {
      window.removeEventListener("pointerdown", onPointer);
    };
  }, [open, ready]);

  // A crossed threshold: banner and emphasized label.
  useEffect(
    () =>
      subscribe("limit-warning", (next) => {
        setWarning(next);
        setBanner(true);
      }),
    [],
  );

  // The click on a warning notification brings the window forward: open the details once.
  useEffect(() => {
    const onFocus = () => {
      limitOpenPending()
        .then((pending) => {
          if (pending) setOpen(true);
        })
        .catch(() => {
          // Logged by the api layer.
        });
    };
    window.addEventListener("focus", onFocus);
    return () => {
      window.removeEventListener("focus", onFocus);
    };
  }, []);

  if (view.kind === "hidden") return null;
  if (view.kind === "offline") {
    return (
      <span
        className="usage usage--offline"
        title={t("limits.offlineHint")}
        data-testid="shell-usage-offline"
      >
        {t("limits.offline")}
      </span>
    );
  }

  const agents = agentViews(reply, now);
  const summary = barSummary(view, agents, now);
  const parts = agents.length === 0 ? null : barParts(agents, now);
  const text = t("limits.bar", { summary });
  const label = t("limits.open", { summary });
  const warned = warning !== null && stillHigh(warning, agents);
  // One agent in the label that is paused at its limit colours the whole label.
  const labelled = agents.filter(inLabel);
  const tone = labelled.length === 1 && labelled[0]?.paused != null ? "locked" : view.tone;
  const stale = agents.length > 0 ? agents.filter(inLabel).every((a) => a.view.stale) : view.stale;
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Escape" || !open) return;
    // Handled here, so the shell does not also leave the settings page.
    event.preventDefault();
    event.stopPropagation();
    setOpen(false);
    button.current?.focus();
  };

  return (
    <div
      className="usage"
      ref={root}
      onKeyDown={onKey}
      onBlur={(event) => {
        // Tab past the panel closes it, like a click outside (#337); it would stay open behind.
        const next = event.relatedTarget;
        if (open && next instanceof Node && root.current?.contains(next) !== true) setOpen(false);
      }}
    >
      <button
        ref={button}
        type="button"
        className="usage__button"
        data-tone={tone}
        data-stale={stale}
        data-warn={warned ? "true" : undefined}
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={label}
        title={label}
        onClick={() => {
          setOpen((wasOpen) => !wasOpen);
          setBanner(false);
          // What an earlier "Resume now" found is not carried into the next look.
          setResumes({});
        }}
        data-testid="shell-usage"
      >
        <span className="usage__dot" data-tone={warned ? "throttled" : tone} aria-hidden="true" />
        <BarLabel text={text} parts={parts} />
      </button>
      {open && (
        <Panel
          view={view}
          count={workerCount(reply, orchestrator === true, halted)}
          agents={agents}
          now={now}
          id={panelId}
          titleId={titleId}
          resumes={resumes}
          signIns={signIns}
          onResume={onResume}
          onSignIn={onSignIn}
          check={check}
          checkResting={resting}
          onCheck={() => {
            onCheckAll(meteredAgents(agents));
          }}
        />
      )}
      {banner && warning !== null && (
        <Banner
          warning={warning}
          now={now}
          onShow={() => {
            setBanner(false);
            setOpen(true);
          }}
          onDismiss={() => {
            setBanner(false);
            setWarning(null);
          }}
        />
      )}
    </div>
  );
}
