// The start dialog (#1421, docs/startup.md): while a start is not through, a dialog lies over
// every page and names each step with its state and progress. The window is free once the steps
// that matter are done; a step that fails or hangs says what the user can do (look at the status,
// open the log, go on without it). The user can close it at any time ("Start now", the close
// button, Escape): loading goes on, and a chip in the status bar says how far and opens it again.
// Once a window got past its start, the dialog never comes back there: only a real reload starts
// it again.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  controlGet,
  dispatcherStatus,
  launchState,
  openLog,
  serviceActivity,
  serviceProcesses,
  type ServiceActivity,
  type ServiceProcess,
} from "../../core/api";
import type { DispatcherStatusReply, LaunchState } from "../../core/types";
import {
  formatList,
  formatPercent,
  formatSeconds,
  t,
  tp,
  type MessageKey,
  type PluralKey,
} from "../../i18n";
import { useClassifierPass } from "../../state/classifierPassStore";
import { panelModel } from "../../state/loadPanel";
import { roughSeconds } from "../../state/nextSync";
import {
  BAR_AFTER_MS,
  closedDialog,
  dismissDialog,
  elapsedOf,
  failingSince,
  holds,
  reopenDialog,
  runningSince,
  skipWith,
  startSteps,
  stepDialog,
  stuck,
  type DialogGate,
  type StartStep,
  type StartStepId,
  type StartStepState,
} from "../../state/startDialog";
import {
  keepDurations,
  lastDurations,
  noteDurations,
  overall,
  type Overall,
  type StepDurations,
} from "../../state/startProgress";
import {
  onReopenStartDialog,
  publishStartBackground,
  publishStarting,
} from "../../state/startBackground";
import { useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { focusLost, landOnPage } from "../../ui/focusRescue";
import { currentOpener, showModalWithOpener } from "../../ui/modalDialog";
import { useThrottledAnnouncement } from "../../ui/throttledAnnouncement";
import { useStatusAccess } from "../status/statusAccess";
import { isolate, stepText } from "./loadText";
import { START_CHIP_ID } from "./StartChip";
import "./LoadLine.css";
import "./StartDialog.css";

/** Local storage, if the window may use it (the start's step durations, no contents). */
function storage(): Storage | null {
  try {
    return globalThis.localStorage;
  } catch {
    return null;
  }
}

/** "37 % · about 20 s left"; the time only when this start's rate or the last start says. */
export function overallText(progress: Overall): string {
  const percent = formatPercent(Math.floor(progress.fraction * 100));
  if (progress.etaMs === null) return percent;
  const seconds = roughSeconds(progress.etaMs);
  const left =
    seconds < 120
      ? t("startDialog.etaSeconds", { seconds })
      : t("startDialog.etaMinutes", { minutes: Math.round(seconds / 60) });
  return `${percent} · ${left}`;
}

/** How often the dialog re-reads the clock (the delay, the grace periods). */
const TICK_MS = 500;
/** How often it asks the services, the dispatcher and the app's service step again. */
const POLL_MS = 2_000;

// Once per window: a remount (another view, a new shell) never brings it back; a reload does.
let startOver = false;
// Closed by the user: a remount keeps it closed until the chip opens it again.
let startDismissed = false;
// When this window began loading, the base for "takes longer than usual".
const openedAt = Date.now();

const STEP_TEXT = {
  accounts: "startDialog.stepAccounts",
  repos: "startDialog.stepRepos",
  services: "startDialog.stepServices",
  review: "startDialog.stepReview",
  machines: "startDialog.stepMachines",
  plan: "startDialog.stepPlan",
} as const satisfies Record<StartStepId, MessageKey>;

const STATE_TEXT = {
  waiting: "startDialog.stateWaiting",
  running: "startDialog.stateRunning",
  done: "startDialog.stateDone",
  error: "startDialog.stateError",
  warn: "startDialog.stateWarn",
} as const satisfies Record<StartStepState, MessageKey>;

/** What the dialog shows besides the sync: the services, the dispatcher, the service step. */
interface Sources {
  readonly launch: LaunchState | null | undefined;
  readonly services: readonly ServiceProcess[] | null;
  readonly activity: ServiceActivity | null;
  readonly dispatcher: DispatcherStatusReply | null;
  readonly paused: boolean | null;
}

const NO_SOURCES: Sources = {
  launch: undefined,
  services: null,
  activity: null,
  dispatcher: null,
  paused: null,
};

/** Reads the sources every {@link POLL_MS} while `active`; a failed read keeps the last answer. */
function useSources(active: boolean): Sources {
  const [sources, setSources] = useState<Sources>(NO_SOURCES);
  useEffect(() => {
    if (!active) return undefined;
    let live = true;
    const read = async () => {
      const [launch, services, activity, dispatcher, control] = await Promise.allSettled([
        launchState(),
        serviceProcesses(),
        serviceActivity(),
        dispatcherStatus(),
        controlGet(),
      ]);
      if (!live) return;
      setSources((current) => ({
        launch: launch.status === "fulfilled" ? launch.value : current.launch,
        // Without an answer about the services the start does not wait for them.
        services: services.status === "fulfilled" ? services.value : (current.services ?? []),
        activity: activity.status === "fulfilled" ? activity.value : current.activity,
        dispatcher: dispatcher.status === "fulfilled" ? dispatcher.value : current.dispatcher,
        paused: control.status === "fulfilled" ? control.value.paused : current.paused,
      }));
    };
    void read();
    const id = window.setInterval(() => void read(), POLL_MS);
    return () => {
      live = false;
      window.clearInterval(id);
    };
  }, [active]);
  return sources;
}

const COUNT_TEXT = {
  accounts: "startDialog.ofAccounts",
  repos: "startDialog.ofRepos",
  services: "startDialog.ofAccounts",
  review: "startDialog.ofAutopilotRepos",
  machines: "startDialog.ofMachines",
  plan: "startDialog.ofSlots",
} as const satisfies Record<StartStepId, PluralKey>;

/** "12 of 31 repositories (38 %)": the count under a step's bar. */
function countText(id: StartStepId, done: number, total: number): string {
  return tp(COUNT_TEXT[id], total, {
    done,
    total,
    percent: formatPercent(total > 0 ? Math.floor((done / total) * 100) : 0),
  });
}

/** The step's sentence: what the load does, who does not answer; the count for screen readers. */
export function detailText(step: StartStep): string | null {
  const { detail } = step;
  if (detail === null) return step.slow ? t("startDialog.slow") : null;
  switch (detail.kind) {
    case "count":
      return countText(step.id, detail.done, detail.total);
    case "load":
      return stepText(detail.step);
    case "retry":
      return t("startDialog.retry", { name: isolate(detail.name) });
    case "failed":
      return t("startDialog.failed", { name: isolate(detail.name) });
    case "offline":
      return tp("startDialog.offline", detail.names.length, {
        names: formatList(detail.names.map(isolate)),
      });
    case "service":
      return t("startDialog.service");
    case "finishing":
      return t("startDialog.finishing");
  }
}

/** What screen readers hear: the step that runs now, or the first that needs the user. */
function announcement(steps: readonly StartStep[]): string {
  const step = steps.find(stuck) ?? steps.find((s) => s.state === "running");
  if (step === undefined) return "";
  const detail = detailText(step);
  return [t(STEP_TEXT[step.id]), t(STATE_TEXT[step.state]), detail]
    .filter((part) => part !== null && part !== "")
    .join(", ");
}

export function StartDialog() {
  const { load, progress, accounts, snapshots } = useSync();
  const status = useStatusAccess();
  const [now, setNow] = useState(() => Date.now());
  const [gate, setGate] = useState<DialogGate>(() =>
    startOver ? { ...closedDialog, over: true } : { ...closedDialog, dismissed: startDismissed },
  );
  const [skipped, setSkipped] = useState<ReadonlySet<StartStepId>>(() => new Set());
  const [failing, setFailing] = useState<ReadonlyMap<string, number>>(() => new Map());
  const sources = useSources(!gate.over);
  const pass = useClassifierPass(!gate.over);
  const [since, setSince] = useState<ReadonlyMap<StartStepId, number>>(() => new Map());
  const [last] = useState(() => lastDurations(storage()));
  const [measured, setMeasured] = useState<StepDurations>({});
  const [shownFraction, setShownFraction] = useState(0);

  const label = useCallback(
    (id: string) => accounts.find((a) => a.id === id)?.label ?? id,
    [accounts],
  );
  // Accounts that answered with an error: retried by the sync, an error only once it lasts.
  const failingNow = useMemo(
    () =>
      snapshots
        .filter((s) => s.error !== null && load.answered.has(s.account))
        .map((s) => s.account),
    [snapshots, load.answered],
  );
  const nextFailing = failingSince(failing, failingNow, now);
  if (
    nextFailing.size !== failing.size ||
    [...nextFailing].some(([name, since]) => failing.get(name) !== since)
  ) {
    setFailing(nextFailing);
  }

  const steps = useMemo(() => {
    const step = panelModel({ load, progress, accounts, snapshots, now }).step;
    // Signed in once the forge accepted the token: it listed the account's repositories (or
    // the account answered), long before the account's whole load is through.
    const signedIn = (id: string) => load.answered.has(id) || load.listed.has(id);
    const known = accounts.filter((a) => signedIn(a.id)).length;
    return startSteps({
      now,
      openedAt,
      accounts: {
        total: accounts.length,
        answered: known,
        complete: load.expected !== null && [...load.expected].every(signedIn),
        failing: [...failing].map(([name, since]) => ({ name: label(name), since })),
      },
      repos: { total: progress.total, done: progress.loaded, step, complete: progress.complete },
      ...sources,
      pass,
    });
  }, [load, progress, accounts, snapshots, now, failing, label, sources, pass]);

  // Adjusted while rendering: since when each step runs, for its bar and its time.
  const nextSince = runningSince(since, steps, now);
  if (nextSince !== since) setSince(nextSince);
  const elapsed = new Map(steps.map((s) => [s.id, elapsedOf(s, nextSince, now)] as const));
  // What each step took this time, for the next start's estimate.
  const nextMeasured = noteDurations(measured, since, steps, now);
  if (nextMeasured !== measured) setMeasured(nextMeasured);
  // The overall bar never goes backwards: a step that turns out longer only slows it.
  const progressNow = overall(steps, skipped, elapsed, last);
  const fraction = Math.max(shownFraction, progressNow.fraction);
  if (fraction !== shownFraction) setShownFraction(fraction);

  const held = steps.some((s) => holds(s, skipped));
  // Adjusted while rendering (no extra frame): the gate follows the steps and the clock.
  const next = stepDialog(gate, held, accounts.length > 0, now);
  if (
    next.over !== gate.over ||
    next.shown !== gate.shown ||
    next.heldSince !== gate.heldSince ||
    next.dismissed !== gate.dismissed
  ) {
    setGate(next);
  }
  useEffect(() => {
    if (next.over) startOver = true;
    startDismissed = next.dismissed && !next.over;
    // Views hold back failures that are still retried while the start runs (#1692).
    publishStarting(!next.over);
  }, [next.over, next.dismissed]);
  // The status bar's chip: how far the start is while the dialog is closed.
  const background = next.dismissed && !next.over && accounts.length > 0;
  useEffect(() => {
    publishStartBackground({ loading: background, fraction });
  }, [background, fraction]);
  useEffect(
    () => () => {
      publishStartBackground({ loading: false, fraction: 0 });
      publishStarting(false);
    },
    [],
  );
  useEffect(
    () =>
      onReopenStartDialog(() => {
        setGate((current) => reopenDialog(current));
      }),
    [],
  );
  useEffect(() => {
    if (next.over) keepDurations(storage(), nextMeasured);
  }, [next.over, nextMeasured]);

  useEffect(() => {
    if (next.over) return undefined;
    const id = window.setInterval(() => {
      setNow(Date.now());
    }, TICK_MS);
    return () => {
      window.clearInterval(id);
    };
  }, [next.over]);

  const skip = useCallback((id: StartStepId) => {
    setSkipped((current) => new Set([...current, ...skipWith(id)]));
  }, []);
  const skipAll = useCallback(() => {
    setGate((current) => dismissDialog(current));
  }, []);
  const showStatus = useCallback(() => {
    skipAll();
    status?.open();
  }, [skipAll, status]);

  if (!next.shown) return null;
  return (
    <StartDialogBox
      steps={steps}
      skipped={skipped}
      elapsed={elapsed}
      overall={{ fraction, etaMs: progressNow.etaMs }}
      onSkip={skip}
      onSkipAll={skipAll}
      onStatus={status === null ? undefined : showStatus}
      onLog={() => void openLog()}
    />
  );
}

interface Actions {
  readonly onSkip: (id: StartStepId) => void;
  readonly onSkipAll: () => void;
  readonly onStatus?: (() => void) | undefined;
  readonly onLog: () => void;
}

/** Where the focus goes once the dialog closed (#1692). */
export type FocusReturn = "opener" | "chip" | "page" | "stay";

/**
 * Where the focus goes when the dialog closes: back to the element that had it before it opened,
 * whether that was at the start (a control the user reached during the dialog's delay) or when
 * reopened. The status bar's chip leaves while the dialog is open, so a dialog opened from it hands
 * the focus to the chip shown again; without an opener (opened at start, nothing focused) the page
 * takes it (#1163). Focus that went somewhere else meanwhile stays there.
 */
export function focusReturn(opts: {
  /** The opener is still in the document. */
  readonly openerThere: boolean;
  /** The dialog was opened from the chip. */
  readonly fromChip: boolean;
  /** The chip shows again. */
  readonly chipThere: boolean;
  /** Focus fell to the page (nothing else took it). */
  readonly lost: boolean;
}): FocusReturn {
  if (!opts.lost) return "stay";
  if (opts.fromChip) return opts.chipThere ? "chip" : "page";
  return opts.openerThere ? "opener" : "page";
}

/** The modal around the steps; Escape closes it like "Start now" (loading goes on). */
function StartDialogBox(props: StartViewProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return undefined;
    // Who had the focus before (or the control just pressed): it gets it back on close.
    const opener = currentOpener();
    const fromChip = opener?.dataset["testid"] === START_CHIP_ID;
    const release = showModalWithOpener(node, null);
    // The main way on has the focus (Enter starts at once), not the close button that comes first.
    node.querySelector<HTMLElement>('[data-testid="start-dialog-skip-all"]')?.focus();
    return () => {
      release();
      // The page is no longer inert once closed; the chip is back only after the next render.
      const land = () => {
        const chip = document.querySelector<HTMLElement>(`[data-testid="${START_CHIP_ID}"]`);
        const where = focusReturn({
          openerThere: opener?.isConnected === true,
          fromChip,
          chipThere: chip !== null,
          lost: focusLost(document.activeElement, document.body),
        });
        if (where === "opener") opener?.focus();
        else if (where === "chip") chip?.focus();
        else if (where === "page") landOnPage();
      };
      if (!fromChip && opener?.isConnected === true) land();
      else requestAnimationFrame(land);
    };
  }, []);
  return (
    <dialog
      ref={dialog}
      className="start-dialog"
      aria-labelledby="start-dialog-title"
      aria-describedby="start-dialog-intro"
      onCancel={(event) => {
        // The window keeps the dialog's state: it closes through the gate, not on its own.
        event.preventDefault();
        props.onSkipAll();
      }}
      data-testid="start-dialog"
    >
      <StartView {...props} />
    </dialog>
  );
}

interface StartViewProps extends Actions {
  readonly steps: readonly StartStep[];
  readonly skipped: ReadonlySet<StartStepId>;
  /** How long each running step runs (ms); a step past `BAR_AFTER_MS` shows a bar and its time. */
  readonly elapsed?: ReadonlyMap<StartStepId, number | null>;
  /** Overall progress and time left; absent in views that show only the steps. */
  readonly overall?: Overall;
}

/** The dialog's content, also rendered on its own in tests and the browser demo. */
export function StartView({
  steps,
  skipped,
  elapsed,
  overall: progress,
  onSkip,
  onSkipAll,
  onStatus,
  onLog,
}: StartViewProps) {
  const spoken = useThrottledAnnouncement(announcement(steps));

  return (
    <>
      <div className="start-dialog__head">
        <h2 className="start-dialog__title" id="start-dialog-title">
          {t("startDialog.title")}
        </h2>
        <button
          type="button"
          className="start-dialog__close"
          aria-label={t("startDialog.close")}
          title={t("startDialog.close")}
          onClick={onSkipAll}
          data-testid="start-dialog-close"
        >
          <Icon name="close" />
        </button>
      </div>
      <p className="start-dialog__intro" id="start-dialog-intro">
        {t("startDialog.intro")}
      </p>
      {progress !== undefined && <OverallBar progress={progress} />}
      <ol className="start-dialog__steps" aria-label={t("startDialog.steps")}>
        {steps.map((step) => (
          <StepRow
            key={step.id}
            step={step}
            skipped={skipped.has(step.id)}
            elapsed={elapsed?.get(step.id) ?? null}
            onSkip={onSkip}
            onStatus={onStatus}
            onLog={onLog}
          />
        ))}
      </ol>
      <div className="start-dialog__foot">
        <Button variant="primary" onClick={onSkipAll} data-testid="start-dialog-skip-all">
          {t("startDialog.skipAll")}
        </Button>
      </div>
      <p className="visually-hidden" role="status" aria-live="polite">
        {spoken}
      </p>
    </>
  );
}

function StepRow({
  step,
  skipped,
  elapsed,
  onSkip,
  onStatus,
  onLog,
}: {
  readonly step: StartStep;
  readonly skipped: boolean;
  readonly elapsed: number | null;
  readonly onSkip: (id: StartStepId) => void;
  readonly onStatus?: (() => void) | undefined;
  readonly onLog: () => void;
}) {
  const count = step.detail?.kind === "count" ? step.detail : null;
  // The count goes with the bar; a sentence (what loads, who does not answer) below the name.
  const detail = count === null ? detailText(step) : null;
  const slowNote = step.slow && step.detail !== null ? t("startDialog.slow") : null;
  const offer = stuck(step) && !skipped;
  // Past a moment a running step shows how long it runs and a bar: filled by its count when the
  // source knows one, else a calm running band.
  const long = step.state === "running" && elapsed !== null && elapsed >= BAR_AFTER_MS;
  return (
    <li
      className="start-dialog__step"
      data-state={step.state}
      data-skipped={skipped}
      aria-current={step.state === "running" ? "step" : undefined}
      data-testid={`start-step-${step.id}`}
    >
      <span className="start-dialog__mark" aria-hidden="true">
        {step.state === "done" && <Icon name="check" />}
        {(step.state === "error" || step.state === "warn") && <span>!</span>}
      </span>
      <span className="start-dialog__name">
        {t(STEP_TEXT[step.id])}
        <span className="visually-hidden">{`, ${t(STATE_TEXT[step.state])}`}</span>
      </span>
      {long && (
        <span
          className="start-dialog__detail start-dialog__detail--short"
          data-testid={`start-step-${step.id}-time`}
        >
          {formatSeconds(elapsed)}
        </span>
      )}
      {detail !== null && (
        <span className="start-dialog__detail" data-testid={`start-step-${step.id}-detail`}>
          {detail}
        </span>
      )}
      {(long || (count !== null && step.state === "running")) && (
        <StepBar step={step} count={count} bar={long} />
      )}
      {slowNote !== null && <span className="start-dialog__detail">{slowNote}</span>}
      {offer && (
        <span className="start-dialog__actions">
          {step.state === "error" && onStatus !== undefined && (
            <Button
              variant="secondary"
              onClick={onStatus}
              data-testid={`start-step-${step.id}-status`}
            >
              {t("startDialog.showStatus")}
            </Button>
          )}
          {step.state === "error" && (
            <Button variant="secondary" onClick={onLog} data-testid={`start-step-${step.id}-log`}>
              {t("startDialog.openLog")}
            </Button>
          )}
          <Button
            variant="secondary"
            onClick={() => {
              onSkip(step.id);
            }}
            data-testid={`start-step-${step.id}-skip`}
          >
            {t("startDialog.skipStep")}
          </Button>
        </span>
      )}
    </li>
  );
}

/** A step's bar and its count; before `BAR_AFTER_MS` only the count shows. */
function StepBar({
  step,
  count,
  bar,
}: {
  readonly step: StartStep;
  readonly count: { readonly done: number; readonly total: number } | null;
  readonly bar: boolean;
}) {
  const known = count !== null && count.total > 0;
  const percent = known ? Math.floor((Math.min(count.done, count.total) / count.total) * 100) : 0;
  const text = count === null ? null : countText(step.id, count.done, count.total);
  return (
    <span className="start-dialog__progress" data-testid={`start-step-${step.id}-progress`}>
      {text !== null && (
        <span className="start-dialog__count" data-testid={`start-step-${step.id}-detail`}>
          {text}
        </span>
      )}
      {bar && (
        <span
          className="load-line__track start-dialog__bar"
          role="progressbar"
          aria-label={t(STEP_TEXT[step.id])}
          aria-valuemin={0}
          {...(known
            ? {
                "aria-valuemax": 100,
                "aria-valuenow": percent,
                "aria-valuetext": text ?? undefined,
              }
            : {})}
        >
          <span
            className="load-line__fill"
            data-indeterminate={!known}
            style={known ? { inlineSize: `${String(percent)}%` } : undefined}
          />
        </span>
      )}
    </span>
  );
}

/** The whole start's bar with its percentage and, when known, the time left. */
function OverallBar({ progress }: { readonly progress: Overall }) {
  const percent = Math.floor(progress.fraction * 100);
  const text = overallText(progress);
  return (
    <div className="start-dialog__overall" data-testid="start-dialog-overall">
      <span
        className="load-line__track start-dialog__overall-bar"
        role="progressbar"
        aria-label={t("startDialog.overall")}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        aria-valuetext={text}
      >
        <span className="load-line__fill" style={{ inlineSize: `${String(percent)}%` }} />
      </span>
      <span className="start-dialog__overall-text" data-testid="start-dialog-overall-text">
        {text}
      </span>
    </div>
  );
}
