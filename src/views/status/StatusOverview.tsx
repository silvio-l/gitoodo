import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { serviceHistory, type ServiceHistory } from "../../core/api";
import { LoadLine } from "../shell/LoadLine";
import type { ServiceProcess } from "../../core/api";
import type { DispatcherStatus, RepoModel } from "../../core/types";
import {
  formatAge,
  formatClock,
  formatCount,
  formatDateTime,
  formatPercent,
  t,
  tp,
  type MessageKey,
} from "../../i18n";
import { useRouter } from "../../state/router";
import { useNow, useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Chip, type ChipTone } from "../../ui/Chip";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { NeedsYouMark } from "../../ui/NeedsYouMark";
import { HelpLink } from "../help/HelpLink";
import { PLACE_TOPICS } from "../help/topics";
import { serviceText, stateText } from "../quit/model";
import { useFixActions, type FixActions } from "./fixAction";
import { ActivityLog } from "../dashboard/ControlPanel";
import { DesktopRecovery } from "./DesktopRecovery";
import { HostWaitHelp } from "./HostWaitHelp";
import { CleanUpButton } from "./Leftovers";
import { ACTION_TEXT, noteText, ROW_NAMES, STATE_TEXT, summaryText } from "./pageTexts";
import { COMPONENT_NAMES, lastErrorText, stepSystemText, subjectText } from "./partTexts";
import {
  dayTotals,
  hasRecords,
  HOURS,
  loadLog,
  markShare,
  systemShare,
  partMarks,
  type Mark,
  type StateLog,
} from "./history";
import type { ComponentHealth, Health, HealthState } from "./model";
import {
  loggedPart,
  rowFacts,
  statusRows,
  statusSummary,
  type FactSources,
  type RowFact,
  type RowId,
  type RowTarget,
  type StatusRow,
} from "./page";
import { MIN_BUSY_MS, refreshState } from "./refresh";
import { useServices } from "./useServices";
import "./StatusOverview.css";

/** Teal for running, magenta only while it waits for you, ink for errors, never red (#735). */
const STATE_TONE: Record<HealthState, ChipTone> = {
  running: "selected",
  needs_you: "waiting",
  idle: "outline",
  stopped: "neutral",
  off: "neutral",
  error: "error",
};

/**
 * The one sentence a line with a problem says, with the button of the step that fixes it;
 * `null` for a line that is fine.
 */
function Problem({
  part,
  testId,
  fix,
  onRefresh,
}: {
  readonly part: ComponentHealth;
  readonly testId: string;
  readonly fix: FixActions;
  readonly onRefresh: () => void;
}) {
  const { accounts } = useSync();
  const error = part.lastError;
  if (error === null) {
    if (!part.note) return null;
    // A low disk holds new workers back: "Clean up now" asks for a cleanup round at once, as the
    // former control page offered it (#771, #933).
    // While the automatic clean-up copes, the note only says so: nothing to press.
    return part.note.kind === "disk_low" && part.note.cleaning !== true ? (
      <div className="status__fix">
        <p className="status__line-text" data-testid={`status-note-${testId}`}>
          {noteText(part.note)}
        </p>
        <CleanUpButton testId={`status-clean-up-${testId}`} onChanged={onRefresh} />
      </div>
    ) : (
      <p
        className="status__line-text"
        data-testid={`status-note-${testId}`}
        title={part.note.kind === "step_activity" ? stepSystemText(part.note.system) : undefined}
      >
        {noteText(part.note)}
      </p>
    );
  }
  const status = fix.status(part.id);
  const { action, hostWaits } = error;
  // Issues waiting for a worker machine (#750): the whole help with "this machine is X" right
  // here, as the former control page had it (#933).
  if (hostWaits !== undefined) {
    return (
      <div
        className="status__problem status__problem--you"
        data-testid={`status-problem-${testId}`}
      >
        <HostWaitHelp
          summary={hostWaits}
          testId={`status-hosts-${testId}`}
          onOpenHosts={() => {
            fix.run(part, action);
          }}
          onOpenStorage={(section) => {
            fix.run(part, { kind: "open_storage", section });
          }}
          onChanged={onRefresh}
        />
      </div>
    );
  }
  return (
    <div className={`status__problem${part.state === "needs_you" ? " status__problem--you" : ""}`}>
      <p className="status__line-text" data-testid={`status-problem-${testId}`}>
        {lastErrorText(error)}
        {error.subject !== null && <> ({subjectText(error.subject, accounts)})</>}
      </p>
      {error.problem === "desktop_session" && (
        <DesktopRecovery error={error} status={status} testId={`status-recovery-${testId}`} />
      )}
      <div className="status__fix">
        <Button
          variant="secondary"
          busy={status === "busy"}
          aria-busy={status === "busy"}
          onClick={() => {
            fix.run(part, action);
          }}
          data-testid={`status-fix-${testId}`}
        >
          {t(ACTION_TEXT[error.action.kind])}
        </Button>
        {error.problem === "disk_low" && error.diskAlert?.host == null && (
          <CleanUpButton testId={`status-clean-up-${testId}`} onChanged={onRefresh} />
        )}
        {error.problem !== "desktop_session" && (status === "done" || status === "failed") && (
          <span className="status__line-text status__line-text--muted" role="status">
            {t(status === "done" ? "health.actionDone" : "health.actionFailed")}
          </span>
        )}
      </div>
    </div>
  );
}

/** What a click on a line opens, for its tooltip. */
const TARGET_TEXT: Record<RowTarget, MessageKey> = {
  stalled: "health.resolverOpen",
};

const MARK_TEXT: Record<Mark, MessageKey> = {
  ok: "health.markOk",
  needs: "health.markNeeds",
  error: "health.markError",
  stopped: "health.markStopped",
  none: "health.markNone",
};

const HOUR_MS = 3_600_000;

/**
 * The last day of one line, one mark per clock hour, the current hour last, with the hours
 * without trouble beside it; one image for screen readers, each hour's state on hover.
 */
function History({
  marks,
  now,
  testId,
}: {
  readonly marks: readonly Mark[];
  readonly now: number;
  readonly testId: string;
}) {
  const { seen, ok } = markShare(marks);
  const first = (Math.floor(now / HOUR_MS) - HOURS + 1) * HOUR_MS;
  const cells = marks.map((mark, index) => ({ mark, at: first + index * HOUR_MS }));
  return (
    <span
      className="status__history"
      role="img"
      aria-label={seen === 0 ? t("health.historyEmpty") : t("health.history", { ok, seen })}
      data-testid={testId}
    >
      <span className="status__marks" aria-hidden="true">
        {cells.map(({ mark, at }) => (
          <span
            key={at}
            className="status__mark"
            data-mark={mark}
            title={t("health.markHour", { time: formatClock(at), state: t(MARK_TEXT[mark]) })}
          />
        ))}
      </span>
      <span className="status__share" aria-hidden="true">
        {seen === 0 ? "–" : t("health.historyShare", { ok, seen })}
      </span>
    </span>
  );
}

function factText(fact: RowFact, now: number): string {
  switch (fact.kind) {
    case "last":
      return t("health.lastActivity", { age: formatAge(Math.max(0, now - fact.at)) });
    case "slots":
      return t("health.factSlots", { used: fact.used, max: fact.max });
    case "starts":
      return tp("health.factStarts", fact.count);
    case "polls":
      return tp("health.factPolls", fact.count);
    case "errors":
      return tp("health.factErrors", fact.count);
  }
}

function Row({
  row,
  facts,
  marks,
  now,
  fix,
  onRefresh,
  onOpen,
}: {
  readonly row: StatusRow;
  readonly facts: readonly RowFact[];
  readonly marks: readonly Mark[];
  readonly now: number;
  readonly fix: FixActions;
  readonly onRefresh: () => void;
  readonly onOpen: (target: RowTarget) => void;
}) {
  const nameId = useId();
  const target = row.open;
  const head = (
    <div className="status__line-head">
      <span className="status__line-name" id={nameId}>
        {t(ROW_NAMES[row.id])}
      </span>
      <History marks={marks} now={now} testId={`status-history-${row.id}`} />
      {row.restarting ? (
        <Chip tone="stale" data-testid={`status-state-${row.id}`}>
          {t("quit.stateRestarting")}
        </Chip>
      ) : (
        <Chip tone={STATE_TONE[row.state]} data-testid={`status-state-${row.id}`}>
          {t(STATE_TEXT[row.state])}
        </Chip>
      )}
    </div>
  );
  return (
    <li
      className={target === undefined ? "status__line" : "status__line status__line--link"}
      aria-labelledby={nameId}
      data-testid={`status-component-${row.id}`}
    >
      {target === undefined ? (
        head
      ) : (
        // The line's head leads on (the stuck issues for the resolver); the hover and the
        // tooltip say so, no arrow, so its state lines up with the other lines' states.
        <button
          type="button"
          className="status__line-open"
          title={t(TARGET_TEXT[target])}
          onClick={() => {
            onOpen(target);
          }}
          data-testid={`status-open-${row.id}`}
        >
          {head}
        </button>
      )}
      {facts.length > 0 && (
        <p className="status__line-facts" data-testid={`status-facts-${row.id}`}>
          {facts.map((fact) => factText(fact, now)).join(" · ")}
        </p>
      )}
      {row.servicesStopped && (
        <p className="status__line-text" data-testid={`status-note-${row.id}`}>
          {t("health.servicesStopped")}
        </p>
      )}
      {row.part !== null && (
        <Problem part={row.part} testId={row.id} fix={fix} onRefresh={onRefresh} />
      )}
    </li>
  );
}

/** One key figure of the whole system: its name, the figure and one line below. */
function Figure({
  id,
  label,
  value,
  unit,
  hint,
}: {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly unit?: string;
  readonly hint: string;
}) {
  return (
    <li className="status__figure" data-testid={`status-figure-${id}`}>
      <span className="status__figure-label">{label}</span>
      <span className="status__figure-value">
        <bdi>{value}</bdi>
        {unit !== undefined && <span className="status__figure-unit">{unit}</span>}
      </span>
      <span className="status__figure-hint">{hint}</span>
    </li>
  );
}

/**
 * The whole system in a few figures: the worker slots in use now, and over the last day the
 * workers started, the errors the services recorded and the hours without trouble. A figure
 * without a source (no orchestrator, no records yet) is left out, never guessed.
 */
function Figures({
  orchestrator,
  dispatcher,
  history,
  system,
}: {
  readonly orchestrator: boolean | null;
  readonly dispatcher: DispatcherStatus | null;
  readonly history: ServiceHistory | null;
  readonly system: { readonly seen: number; readonly ok: number };
}) {
  const day = history !== null && hasRecords(history) ? dayTotals(history) : null;
  const { seen, ok } = system;
  return (
    <ul className="status__figures" aria-label={t("health.figures")} data-testid="status-figures">
      {orchestrator === true && dispatcher !== null && (
        <Figure
          id="workers"
          label={t("health.figureWorkers")}
          value={formatCount(dispatcher.workers)}
          unit={t("health.figureWorkersOf", { max: formatCount(dispatcher.max_workers) })}
          hint={
            dispatcher.queued > 0
              ? tp("health.figureQueue", dispatcher.queued)
              : t("health.figureQueueEmpty")
          }
        />
      )}
      {orchestrator === true && day !== null && (
        <Figure
          id="starts"
          label={t("health.figureStarts")}
          value={formatCount(day.dispatcher.starts)}
          hint={
            day.dispatcher.refused > 0
              ? tp("health.figureRefused", day.dispatcher.refused)
              : t("health.figureRefusedNone")
          }
        />
      )}
      {day !== null && (
        <Figure
          id="errors"
          label={t("health.figureErrors")}
          value={formatCount(day.classifier.errors + day.dispatcher.errors)}
          hint={t("health.figureErrorsHint")}
        />
      )}
      <Figure
        id="clear"
        label={t("health.figureClear")}
        value={seen === 0 ? "–" : formatPercent((ok / seen) * 100)}
        hint={seen === 0 ? t("health.figureNotSeen") : tp("health.figureSeen", seen)}
      />
    </ul>
  );
}

/**
 * The services' last day and the states this device saw, read when the page opens and again
 * with every read of the status; `null` until the first answer.
 */
function useStatusHistory(readAt: number | null): {
  readonly history: ServiceHistory | null;
  readonly log: StateLog | null;
} {
  const [state, setState] = useState<{
    readonly history: ServiceHistory | null;
    readonly log: StateLog | null;
  }>({ history: null, log: null });
  useEffect(() => {
    let live = true;
    serviceHistory().then(
      (history) => {
        if (live) setState({ history, log: loadLog() });
      },
      () => {
        if (live) setState({ history: null, log: loadLog() });
      },
    );
    return () => {
      live = false;
    };
  }, [readAt]);
  return state;
}

/** Relative age with the exact time as tooltip. */
function When({ at, now }: { readonly at: number; readonly now: number }) {
  return (
    <time dateTime={new Date(at).toISOString()} title={formatDateTime(at)}>
      {t("health.lastActivity", { age: formatAge(Math.max(0, now - at)) })}
    </time>
  );
}

/**
 * For support, collapsed (#924): when each part was last active and its version, and the
 * services' process state with their process ids.
 */
function Details({
  health,
  services,
}: {
  readonly health: Health;
  readonly services: readonly ServiceProcess[] | null;
}) {
  const now = useNow();
  // Only what there is to say: a part without known activity or version has no line here.
  const parts = health.components.filter(
    (part) => part.lastActivity !== null || part.version !== null,
  );
  if (parts.length === 0 && (services ?? []).length === 0) return null;
  return (
    <details className="status__details" data-testid="status-details">
      <summary className="status__details-summary" data-testid="status-details-toggle">
        {t("health.details")}
      </summary>
      <dl className="status__facts">
        {parts.map((part) => (
          <div key={part.id} className="status__fact" data-testid={`status-detail-${part.id}`}>
            <dt>{t(COMPONENT_NAMES[part.id])}</dt>
            <dd>
              {part.lastActivity !== null && <When at={part.lastActivity} now={now} />}
              {part.version !== null && (
                // Isolated left to right, so "0.0.0-demo" keeps its order in right-to-left text.
                <span>{t("health.version", { version: `\u2066${part.version}\u2069` })}</span>
              )}
            </dd>
          </div>
        ))}
        {(services ?? []).map((s) => (
          <div
            key={s.service}
            className="status__fact"
            data-testid={`status-detail-service-${s.service}`}
          >
            <dt>
              {t("quit.servicesTitle")}: {t(serviceText(s.service))}
            </dt>
            <dd>
              <span>{t(stateText(s.state))}</span>
              {s.pid !== null && <span>{t("quit.pid", { pid: s.pid })}</span>}
            </dd>
          </div>
        ))}
      </dl>
    </details>
  );
}

/**
 * Every write to the forge, newest first (#568), on demand (#933): folded, and read only once
 * opened, so the status page stays as quick as before.
 */
function ForgeActivity({ repos }: { readonly repos: readonly RepoModel[] }) {
  const [open, setOpen] = useState(false);
  return (
    <details
      className="status__details"
      data-testid="status-activity"
      onToggle={(event) => {
        setOpen(event.currentTarget.open);
      }}
    >
      <summary className="status__details-summary" data-testid="status-activity-toggle">
        {t("control.activityTitle")}
        <span className="status__details-hint">{t("control.activityHint")}</span>
      </summary>
      {open && <ActivityLog repos={repos} />}
    </details>
  );
}

/**
 * Status page (#519, #924): one sentence whether everything runs, in the header's words, a few
 * figures for the whole system, and one line per part, always all of them: its state, what it
 * did last and over the last day, and a strip with one mark per hour; a line with a problem says
 * what it means and offers the one step that fixes it, the same as the hint at the affected
 * repository (#885). With an orchestrator it also offers, on demand, the log of every forge write
 * (#933). The cleanup's leftovers are in Settings › Storage.
 * `orchestrator`: the app mode, `false` in direct mode, which has no dispatcher or workers.
 * `repos`: the read model, for the log's links.
 * `readAt`: when the shown read started, for the "as of" time in the header (#1360).
 */
export function StatusOverview({
  health,
  loaded,
  failed,
  readAt,
  dispatcher,
  orchestrator,
  repos,
  onRefresh,
  onClose,
}: {
  readonly health: Health;
  readonly loaded: boolean;
  readonly failed: boolean;
  readonly readAt: number | null;
  /** The dispatcher's counters, for the worker slots; `null` while unknown. */
  readonly dispatcher: DispatcherStatus | null;
  readonly orchestrator: boolean | null;
  readonly repos: readonly RepoModel[];
  readonly onRefresh: () => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const services = useServices(onRefresh);
  // A step in another view (settings, sign-in, hosts) closes the page first.
  const fix = useFixActions(onRefresh, "status", onClose);
  const router = useRouter();
  // A line's target opens in the app behind the page: the stuck issues sit below the
  // questions, so the list scrolls into view once it is there.
  const open = (target: RowTarget) => {
    onClose();
    const opens: Record<RowTarget, () => void> = {
      stalled: () => {
        router.showTab("questions");
        requestAnimationFrame(() => {
          document
            .querySelector('[data-testid="stalled-issues"]')
            ?.scrollIntoView({ block: "start", behavior: "smooth" });
        });
      },
    };
    opens[target]();
  };

  // The refresh button turns until a read from after the press is shown, at least briefly, and
  // a status line says so (#1360); background reads stay silent.
  const [askedAt, setAskedAt] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const refresh = refreshState(askedAt, readAt, now);
  const busy = refresh === "busy";
  useEffect(() => {
    if (askedAt === null) return;
    const timer = window.setTimeout(() => {
      setNow(Date.now());
    }, MIN_BUSY_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [askedAt]);
  const onRefreshClick = () => {
    if (busy) return;
    const at = Date.now();
    setAskedAt(at);
    setNow(at);
    onRefresh();
  };
  const announced =
    refresh === "busy"
      ? t("health.refreshing")
      : refresh === "done" && askedAt !== null
        ? t("health.refreshed", { time: formatClock(askedAt) })
        : "";

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key === "Escape") {
      // Handled here, so the shell does not also leave the page behind the dialog.
      event.preventDefault();
      event.stopPropagation();
      onClose();
    }
  };

  const rows = statusRows(health, services, orchestrator);
  const summary = statusSummary(health, rows);
  const clock = useNow();
  const { history, log } = useStatusHistory(readAt);
  const day = history !== null && hasRecords(history) ? dayTotals(history) : null;
  const sources: FactSources = { health, dispatcher, day };
  const marksOf = (id: RowId | "all"): Mark[] =>
    log === null
      ? Array.from({ length: HOURS }, () => "none" as const)
      : partMarks(log, history, id === "all" ? "all" : loggedPart(id), clock);
  return (
    <dialog
      ref={dialog}
      className="status"
      aria-labelledby={`${ids}-title`}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      data-testid="status-dialog"
    >
      <header className="status__header" data-tauri-drag-region="deep" data-testid="status-header">
        <div className="status__heading">
          <h2 className="status__title" id={`${ids}-title`} data-testid="status-title">
            {t("health.title")}
          </h2>
          {busy ? (
            <span className="status__stamp" data-testid="status-stamp" data-busy="true">
              {t("health.refreshing")}
            </span>
          ) : (
            readAt !== null &&
            !failed && (
              <time
                className="status__stamp"
                dateTime={new Date(readAt).toISOString()}
                title={formatDateTime(readAt)}
                data-testid="status-stamp"
              >
                {t("health.asOf", { time: formatClock(readAt) })}
              </time>
            )
          )}
          {/* Mounted empty, so the first message is announced; only a press fills it. */}
          <span className="visually-hidden" role="status" data-testid="status-refreshed">
            {announced}
          </span>
        </div>
        <div className="status__header-actions">
          <HelpLink
            target={{ topic: PLACE_TOPICS.status }}
            about={t("health.title")}
            testId="status-help"
          />
          <button
            type="button"
            className={`status__icon-button${busy ? " status__icon-button--spinning" : ""}`}
            aria-label={t("health.refresh")}
            title={t("health.refresh")}
            aria-disabled={busy}
            onClick={onRefreshClick}
            data-testid="status-refresh"
          >
            <Icon name="sync" />
          </button>
          <button
            type="button"
            className="status__icon-button"
            aria-label={t("health.close")}
            title={t("health.close")}
            onClick={onClose}
            data-testid="status-close"
          >
            <Icon name="close" />
          </button>
        </div>
      </header>
      <div
        className="status__body"
        role="region"
        // Focusable so Page Down and the arrow keys scroll it (WebKit does not focus scroll containers).
        tabIndex={0}
        aria-labelledby={`${ids}-title`}
        aria-busy={!loaded || busy}
        data-testid="status-body"
      >
        {failed ? (
          <p className="status__summary" role="alert" data-testid="status-load-failed">
            {t("health.loadFailed")}
          </p>
        ) : !loaded ? (
          <div className="status__loading" data-testid="status-loading">
            <LoadLine what="status" pending />
          </div>
        ) : (
          <p
            className={`status__summary status__summary--${summary.kind}`}
            role="status"
            data-testid="status-summary"
            data-kind={summary.kind}
          >
            {summary.kind === "needs" ? (
              <NeedsYouMark />
            ) : (
              <span className="status__summary-dot" aria-hidden="true" />
            )}
            {summaryText(summary)}
          </p>
        )}
        {loaded && !failed && (
          <Figures
            orchestrator={orchestrator}
            dispatcher={dispatcher}
            history={history}
            system={
              log === null
                ? { seen: 0, ok: 0 }
                : systemShare(
                    log,
                    history,
                    [
                      ...rows.map((row) => loggedPart(row.id)),
                      // A service that wrote records counts even without a line of its own here.
                      ...(history?.classifier.since == null ? [] : (["classifier"] as const)),
                      ...(history?.dispatcher.since == null ? [] : (["dispatcher"] as const)),
                    ],
                    clock,
                  )
            }
          />
        )}
        <Card as="ul" className="status__lines" data-testid="status-parts">
          {rows.map((row) => (
            <Row
              key={row.id}
              row={row}
              facts={rowFacts(row, sources)}
              marks={marksOf(row.id)}
              now={clock}
              fix={fix}
              onRefresh={onRefresh}
              onOpen={open}
            />
          ))}
        </Card>
        {orchestrator === true && <ForgeActivity repos={repos} />}
        <Details health={health} services={services} />
      </div>
      {fix.dialog}
    </dialog>
  );
}
