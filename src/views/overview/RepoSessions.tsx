// The work area (#879, #880): the sessions running in one repository, or in all of them on the
// "Sessions" page of "All repositories", as live tiles that shrink as they add up (a click
// enlarges one), and beside them the queue the autopilot takes next. An enlarged session is the
// whole view (#944): the queue waits beside the tiles, the page hides the rest (`onZoom`). Review stays in the pull
// request on the forge; this area only shows the work.

import { useCallback, useEffect, useId, useState, type ReactNode } from "react";
import { overlapWaitHint } from "../dashboard/overlapWait";
import { openUrl } from "../../core/api";
import { usageGates, type AgentGateView } from "../../core/agentUsage";
import type { RepoModel } from "../../core/types";
import { formatDate, formatSoon, t } from "../../i18n";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import { WorkerDashboard, type OwnGrid } from "../dashboard/WorkerDashboard";
import { passKnows } from "../../state/classifierPass";
import { useClassifierPass } from "../../state/classifierPassStore";
import { passLine } from "../../state/loadLine";
import { LoadLineView, useLoadLine } from "../shell/LoadLine";
import {
  partitionQueue,
  repoQueue,
  type QueueEntry,
  type WorkerTileModel,
} from "../dashboard/workerGrid";
import { HostWaitReason } from "../dashboard/ControlPanel";
import {
  focusHeld,
  focusWait,
  focusWaitText,
  type FocusHeldView,
  type FocusWait,
} from "../dashboard/releaseFocus";
import { FocusHeldCard } from "./FocusHeldCard";
import { TriageRow } from "../shell/TriageStatus";
import { OwnSessions } from "../agentSession/OwnSessions";
import { openAgentSession } from "../agentSession/sessionStore";
import { Icon } from "../../ui/Icon";
import { WorkKindMark, workKindName } from "../../ui/WorkKindMark";
import {
  usePendingPriorities,
  usePriorityNames,
  withPendingPriorities,
} from "../../state/priority";
import { ReleaseAssignButton } from "../dashboard/ReleaseAssign";
import { PriorityActions, priorityStepOf, takePriorityStep } from "./PriorityActions";
import "./RepoSessions.css";

/** How many queued issues show (#977); the rest unfolds on request. */
export const QUEUE_ROWS = 4;

/** The queued entries on screen: the next four, or all of them once unfolded (#977). */
/** The queue entry's accessible description: a link out to the browser says so first (#1076). */
export function queueEntryDescription(
  opensBrowser: boolean,
  kind: string | null,
): string | undefined {
  const parts = [opensBrowser ? t("workers.queueOpensBrowser") : null, kind].filter(
    (part): part is string => part !== null,
  );
  return parts.length === 0 ? undefined : parts.join(". ");
}

export function shownQueue<T>(queue: readonly T[], open: boolean): readonly T[] {
  return open ? queue : queue.slice(0, QUEUE_ROWS);
}

/** One agent's part of the wait line (#988), e.g. "Codex: checking usage …". */
export function gateText(view: AgentGateView, now: number): string {
  const { gate, name: agent } = view;
  switch (gate.kind) {
    case "checking":
      return t("workers.gateChecking", { agent });
    case "not_signed_in":
      return t("workers.gateNotSignedIn", { agent });
    case "not_installed":
      return t("workers.gateNotInstalled", { agent });
    case "budget":
      return t("workers.gateBudget", { agent, date: formatDate(new Date(gate.until)) });
    case "limit": {
      const time = gate.until === null ? null : formatSoon(gate.until, now);
      if (gate.window === "week") {
        return time === null
          ? t("workers.gateWeek", { agent })
          : t("workers.gateWeekUntil", { agent, time });
      }
      if (gate.window === "five_hour") {
        return time === null
          ? t("workers.gateFiveHour", { agent })
          : t("workers.gateFiveHourUntil", { agent, time });
      }
      return time === null
        ? t("workers.gateLimit", { agent })
        : t("workers.gateLimitUntil", { agent, time });
    }
  }
}

export function RepoSessions({
  scope,
  readModel,
  now,
  actions,
  onZoom,
  onSession,
  openSession = null,
  onSessionOpened,
  resetRequest,
  onOpenItem,
  loading = false,
  showQueue = true,
}: {
  /** One repository (`owner/name`), or `null` for all of them, whose page heading names it. */
  readonly scope: { readonly account: string; readonly repo: string } | null;
  readonly readModel: readonly RepoModel[];
  readonly now: number;
  /** Controls for the session opened large. */
  readonly actions?: ((tile: WorkerTileModel) => ReactNode) | undefined;
  /** Told when a session opens large or closes again, so the page can hide the rest. */
  readonly onZoom?: ((zoomed: boolean) => void) | undefined;
  /** Told the issue key of the worker's session opened large, `null` once none is. */
  readonly onSession?: ((key: string | null) => void) | undefined;
  /**
   * The worker's session to open large (its issue key), as Enter on its tile does;
   * `onSessionOpened` says whether a running worker had it.
   */
  readonly openSession?: string | null | undefined;
  readonly onSessionOpened?: ((found: boolean) => void) | undefined;
  /** Changes when the page is opened again from the navigation: back to its start (#947). */
  readonly resetRequest?: number | undefined;
  /**
   * Opens a queued issue of this repository in the page's sheet, which says its place in the
   * queue; without it a queue entry opens the issue on the forge.
   */
  readonly onOpenItem?: ((number: number) => void) | undefined;
  /** The queue's own source (the orchestrator's read model) has not answered yet (#1421). */
  readonly loading?: boolean | undefined;
  /**
   * Whether to show the queue column beside the sessions (the shared "Sessions" board keeps it;
   * a single repository's page shows the work order in its issue list below and gives the sessions
   * the full width, #2410).
   */
  readonly showQueue?: boolean | undefined;
}) {
  const uid = useId();
  // A tile opened large takes the whole width; the queue comes back with the tiles. A worker and
  // one of the person's own sessions (#991) open large on their own.
  const [workerZoomed, setWorkerZoomed] = useState(false);
  const [ownZoomed, setOwnZoomed] = useState(false);
  const zoomed = workerZoomed || ownZoomed;
  useEffect(() => {
    onZoom?.(zoomed);
  }, [zoomed, onZoom]);
  const zoom = useCallback(
    (key: string | null) => {
      setWorkerZoomed(key !== null);
      onSession?.(key);
    },
    [onSession],
  );
  const zoomOwn = useCallback((on: boolean) => {
    setOwnZoomed(on);
  }, []);
  const sessionsId = `${uid}-sessions`;
  const queueId = `${uid}-queue`;
  // A priority step re-sorts the queue at once, on every page that shows it.
  const priorityNames = usePriorityNames();
  const steps = usePendingPriorities();
  const queue = showQueue
    ? partitionQueue(repoQueue(withPendingPriorities(readModel, steps, priorityNames, now), scope))
    : null;
  // Ready issues the autopilot's release focus leaves out (#1442): one line, not the issues.
  const inView = !showQueue
    ? []
    : scope === null
      ? readModel
      : readModel.filter((r) => r.account_id === scope.account && r.full_name === scope.repo);
  const wait = showQueue ? focusWait(inView) : null;
  // A focus with nothing to start holds the repository: say so, what the autopilot does now and
  // the few issues that hold the release up.
  const held = showQueue ? focusHeld(inView) : [];
  // Ready issues wait, but every agent waits for its usage: say why in one line (#988).
  const gates = usageGates(useDispatcherStatus().reply, now);
  const dashboard = (own?: OwnGrid) => (
    <WorkerDashboard
      repos={readModel}
      now={now}
      scope={scope ?? undefined}
      actions={actions}
      onZoom={zoom}
      openKey={openSession}
      onOpened={onSessionOpened}
      resetRequest={resetRequest}
      loading={loading}
      own={own}
    />
  );
  return (
    <div
      className={`repo-sessions${zoomed ? " repo-sessions--zoomed" : ""}${
        showQueue ? "" : " repo-sessions--solo"
      }`}
      data-testid="repo-work"
    >
      <section
        className="repo-sessions__sessions"
        {...(scope === null
          ? { "aria-label": t("workers.repoSessions") }
          : { "aria-labelledby": sessionsId })}
      >
        {scope !== null && !ownZoomed && (
          <div className="repo-sessions__head">
            <h2 className="overview__section-title" id={sessionsId}>
              {t("workers.repoSessions")}
            </h2>
            <button
              type="button"
              className="button button--secondary repo-sessions__new"
              title={t("ownSession.newFor", { repo: scope.repo })}
              onClick={() => {
                openAgentSession({ account: scope.account, repo: scope.repo });
              }}
              data-testid="repo-agent-session"
            >
              <Icon name="plus" />
              <span>{t("ownSession.new")}</span>
            </button>
          </div>
        )}
        {gates !== null && !ownZoomed && (
          <p className="repo-sessions__gate" role="status" data-testid="repo-usage-gate">
            <span>{t("workers.gateTitle")}</span>{" "}
            {gates.map((gate, index) => (
              <span key={gate.id} data-testid={`repo-usage-gate-${gate.id}`}>
                {index > 0 && " · "}
                {gateText(gate, now)}
              </span>
            ))}
          </p>
        )}
        {/* Triage runs no session and takes no slot: one calm line of its own (#1471). */}
        {!zoomed && <TriageRow scope={scope} now={now} />}
        {scope === null ? (
          dashboard()
        ) : (
          <OwnSessions
            account={scope.account}
            repo={scope.repo}
            now={now}
            onZoom={zoomOwn}
            resetRequest={resetRequest}
          >
            {dashboard}
          </OwnSessions>
        )}
      </section>
      {queue !== null && (
        <section
          className="repo-sessions__queue"
          hidden={zoomed}
          aria-labelledby={queueId}
          data-testid="repo-queue"
        >
          {/* Issues that wait for a worker machine are left out: the autopilot starts them by itself
              once one is there, and a fault the user must fix shows as a notice. */}
          <QueueGroup
            queue={queue.next}
            scope={scope}
            id={queueId}
            wait={wait}
            held={held}
            onOpen={onOpenItem}
            loading={loading}
          />
        </section>
      )}
    </div>
  );
}

/** What a queue entry of a non-worker kind waits for, said on hover and to assistive technology. */
function kindHint(kind: QueueEntry["kind"]): string | undefined {
  if (kind === "triage") return t("workers.kindTriageHint");
  return kind === "resolver" ? t("workers.kindResolverHint") : undefined;
}

function QueueGroup({
  queue,
  scope,
  id,
  wait,
  held,
  onOpen,
  loading,
}: {
  readonly queue: readonly QueueEntry[];
  readonly scope: { readonly account: string; readonly repo: string } | null;
  readonly id: string;
  /** Ready issues outside the release focus (#1442), `null` when none waits. */
  readonly wait: FocusWait | null;
  /** Cards for repositories whose focus holds: nothing in it can start. */
  readonly held: readonly FocusHeldView[];
  readonly onOpen?: ((number: number) => void) | undefined;
  readonly loading: boolean;
}) {
  const [queueOpen, setQueueOpen] = useState(false);
  // Until every repository answered and the classifier read them in this run, an empty queue is
  // not known to be empty (#1421): the queue is the classifier's picture.
  const appLine = useLoadLine(loading);
  const pass = useClassifierPass();
  const line = appLine ?? (passKnows(pass, scope) ? null : passLine(pass));
  const shown = shownQueue(queue, queueOpen);
  const priorityNames = usePriorityNames();
  return (
    <section className="repo-sessions__queue" aria-labelledby={id} data-testid="repo-next">
      <h2 className="overview__section-title" id={id}>
        {t("workers.queueTitle")}
        {queue.length > 0 && <span className="overview__count">{queue.length}</span>}
      </h2>
      <p className="repo-sessions__hint" id={`${id}-hint`}>
        {t("workers.queueHint")}
      </p>
      {wait !== null && (
        <p
          className="repo-sessions__hint repo-sessions__focus"
          title={t("releaseFocus.queueTip")}
          data-testid="repo-queue-focus"
        >
          {focusWaitText(wait)}
        </p>
      )}
      {held.map((view) => (
        <FocusHeldCard key={view.key} view={view} onOpen={onOpen} />
      ))}
      {line !== null && <LoadLineView what="queue" model={line} />}
      {queue.length === 0 ? (
        line === null && (
          <p className="repo-sessions__hint" data-testid="repo-queue-empty">
            {t("workers.queueEmpty")}
          </p>
        )
      ) : (
        <ol className="repo-sessions__list" aria-describedby={`${id}-hint`}>
          {shown.map((entry) => {
            // A queued issue moves up or down the queue by its priority.
            const target =
              entry.account === undefined
                ? null
                : {
                    account: entry.account,
                    repo: entry.repo,
                    number: entry.number,
                    kind: "issue" as const,
                  };
            const labels = entry.labels ?? [];
            // A stuck issue has no queue priority: the resolver takes it ahead of new work.
            const priority = target === null || entry.kind === "resolver" ? null : target;
            const id = `${entry.repo}-${String(entry.number)}`;
            const kind = workKindName(entry.kind);
            return (
              <li
                key={`${entry.repo}#${String(entry.number)}`}
                className={`repo-sessions__item repo-sessions__item--${entry.kind}${entry.kind === "worker" ? "" : " kind-tint"}${priority === null ? "" : " repo-sessions__item--priority priority-host"}`}
                data-kind={entry.kind}
                onKeyDown={
                  priority === null
                    ? undefined
                    : (event) => {
                        const step = priorityStepOf(event);
                        if (step === null) return;
                        event.preventDefault();
                        takePriorityStep(priority, labels, step, priorityNames);
                      }
                }
              >
                <button
                  type="button"
                  className={`repo-sessions__open${scope === null ? " repo-sessions__open--all" : ""}`}
                  aria-description={queueEntryDescription(
                    onOpen === undefined,
                    kind === null ? null : `${kind}: ${kindHint(entry.kind)}`,
                  )}
                  title={overlapWaitHint(entry.overlapWait)}
                  onClick={() => {
                    if (onOpen !== undefined) onOpen(entry.number);
                    else openUrl(entry.url).catch(() => undefined);
                  }}
                  data-testid={
                    scope === null
                      ? `repo-queue-${entry.repo}-${String(entry.number)}`
                      : `repo-queue-${String(entry.number)}`
                  }
                >
                  <span className="repo-sessions__number">
                    {scope === null
                      ? `${entry.repo} #${String(entry.number)}`
                      : `#${String(entry.number)}`}
                  </span>
                  <span className="repo-sessions__title">{entry.title}</span>
                  {onOpen === undefined && (
                    <span className="repo-sessions__external" aria-hidden="true">
                      ↗
                    </span>
                  )}
                </button>
                <WorkKindMark
                  kind={entry.kind}
                  title={kindHint(entry.kind)}
                  decorative
                  testId={`repo-queue-kind-${id}`}
                />
                {entry.boosted && (
                  <span className="repo-sessions__note">{t("workers.queueBoosted")}</span>
                )}
                {entry.hostWait !== null && (
                  <HostWaitReason
                    wait={entry.hostWait}
                    testId={`queue-wait-${entry.repo}-${String(entry.number)}`}
                  />
                )}
                {priority !== null && (
                  <PriorityActions
                    target={priority}
                    labels={labels}
                    names={priorityNames}
                    testId={`repo-queue-priority-${entry.repo}-${String(entry.number)}`}
                  />
                )}
                {priority !== null && (
                  <ReleaseAssignButton
                    target={priority}
                    testId={`repo-queue-release-${entry.repo}-${String(entry.number)}`}
                  />
                )}
              </li>
            );
          })}
          {queue.length > QUEUE_ROWS && (
            <li className="repo-sessions__more">
              <button
                type="button"
                className="repo-sessions__toggle"
                aria-expanded={queueOpen}
                onClick={() => {
                  setQueueOpen((open) => !open);
                }}
                data-testid="repo-queue-more"
              >
                {queueOpen
                  ? t("workers.queueLess")
                  : t("workers.queueMore", { count: queue.length - QUEUE_ROWS })}
              </button>
            </li>
          )}
        </ol>
      )}
    </section>
  );
}
