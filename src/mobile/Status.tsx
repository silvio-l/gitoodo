// The status page on the phone (#2115): is everything running at the computer? The desktop's
// lines (app sync, dispatcher, workers, services, …) with their state and short reason, its key
// figures and the workers running now. Only read: a line with a problem says what to do at the
// computer, the repair itself stays there.

import { useCallback, useEffect, useState } from "react";
import { MobileError, type Session } from "./client";
import { failureText } from "./model";
import { keepReply, keptReply } from "./page";
import type { Platform } from "./platform";
import { PullHint, usePullToRefresh } from "./pull";
import {
  repoName,
  stateTone,
  summaryTone,
  type DesktopPage,
  type StatusLine,
  type StatusReply,
  type StatusWorker,
} from "./statusModel";
import { formatSpan, formatTime, lang, m } from "./texts";

function Skeleton() {
  return (
    <div
      className="m-skeleton"
      role="status"
      aria-label={m("loading")}
      data-testid="mobile-status-loading"
    >
      {[0, 1, 2, 3].map((row) => (
        <div key={row} className="m-skeleton-row" aria-hidden="true">
          <span />
          <span />
        </div>
      ))}
    </div>
  );
}

function Line({ line }: { readonly line: StatusLine }) {
  return (
    <li className="m-status-line" data-testid={`mobile-status-line-${line.id}`}>
      <div className="m-status-head">
        <span className="m-status-name">{line.name}</span>
        <span
          className="m-status-state"
          data-tone={stateTone(line)}
          data-testid={`mobile-status-state-${line.id}`}
        >
          <span className="m-status-dot" aria-hidden="true" />
          {line.state_text}
        </span>
      </div>
      {line.reason === undefined ? null : <p className="m-small">{line.reason}</p>}
      {line.todo === undefined ? null : (
        <p className="m-status-todo m-small" data-testid={`mobile-status-todo-${line.id}`}>
          {line.todo}
        </p>
      )}
    </li>
  );
}

function Figures({ page }: { readonly page: DesktopPage }) {
  if (page.figures.length === 0) return null;
  return (
    <ul
      className="m-status-figures"
      aria-label={m("statusFigures")}
      data-testid="mobile-status-figures"
    >
      {page.figures.map((figure) => (
        <li
          key={figure.id}
          className="m-status-figure"
          data-testid={`mobile-status-figure-${figure.id}`}
        >
          <span className="m-muted m-small">{figure.label}</span>
          <span className="m-status-value">
            <bdi>{figure.value}</bdi>
          </span>
          <span className="m-muted m-small">{figure.hint}</span>
        </li>
      ))}
    </ul>
  );
}

function Workers({ reply, now }: { readonly reply: StatusReply; readonly now: Date }) {
  if (!reply.orchestrator) return null;
  return (
    <section className="m-status-section" data-testid="mobile-status-workers">
      <h2 className="m-subtitle">{m("statusWorkers")}</h2>
      {!reply.dispatcher ? (
        <p className="m-muted">{m("dispatcherOffline")}</p>
      ) : reply.workers.length === 0 ? (
        <p className="m-muted">{m("statusNoWorkers")}</p>
      ) : (
        <ul className="m-list">
          {reply.workers.map((worker) => (
            <WorkerRow
              key={`${worker.account}/${worker.repo}#${String(worker.number)}`}
              worker={worker}
              now={now}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

export function WorkerRow({ worker, now }: { readonly worker: StatusWorker; readonly now: Date }) {
  const span = worker.since === undefined ? null : formatSpan(new Date(worker.since * 1000), now);
  const facts = [
    m(worker.state),
    span === null ? null : m("workerSince", { span }),
    worker.host === undefined ? null : m("workerOn", { host: worker.host }),
  ].filter((fact): fact is string => fact !== null);
  return (
    <li className="m-status-worker" data-testid="mobile-status-worker">
      <span className="m-muted m-small">
        <bdi>{repoName(worker.repo)}</bdi>
      </span>
      <bdi>
        #{worker.number} {worker.title}
      </bdi>
      <p className="m-muted m-small">{facts.join(" · ")}</p>
    </li>
  );
}

export function Status({
  session,
  revision,
  platform,
}: {
  readonly session: Session;
  /** The status page's version from `sync`: a new one reads the page again. */
  readonly revision: string;
  readonly platform: Pick<Platform, "feel">;
}) {
  const key = JSON.stringify({ op: "status", args: { lang } });
  const [reply, setReply] = useState<StatusReply | null>(
    () => (keptReply(session, key)?.value as StatusReply | undefined) ?? null,
  );
  const [error, setError] = useState<MobileError | null>(null);
  const [loading, setLoading] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    let current = true;
    session.call<StatusReply>({ op: "status", args: { lang } }).then(
      (value) => {
        if (!current) return;
        keepReply(session, key, value, new Date());
        setReply(value);
        setError(null);
        setLoading(false);
        setNow(new Date());
      },
      (err: unknown) => {
        if (!current) return;
        setError(err instanceof MobileError ? err : new MobileError("malformed"));
        setLoading(false);
      },
    );
    return () => {
      current = false;
    };
  }, [session, key, revision, attempt]);
  // The running times move on between two reads.
  useEffect(() => {
    const timer = window.setInterval(() => {
      setNow(new Date());
    }, 30_000);
    return () => {
      window.clearInterval(timer);
    };
  }, []);
  const refresh = useCallback(() => {
    setLoading(true);
    setAttempt((n) => n + 1);
  }, []);
  const pull = usePullToRefresh(refresh, platform);
  const failure = error === null ? null : failureText(error);
  const page = reply?.desktop ?? null;
  return (
    <main className="m-main" data-testid="mobile-status">
      <PullHint pull={pull} loading={loading} />
      <div className="m-bar">
        <h1 className="m-title">{m("status")}</h1>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-status-refresh"
          onClick={refresh}
          disabled={loading}
        >
          {m("refresh")}
        </button>
      </div>
      {error === null ? null : (
        <div role="alert" className="m-failure">
          <p>{m(failure ?? "failed", { reason: error.category })}</p>
        </div>
      )}
      {reply === null ? (
        error === null ? (
          <Skeleton />
        ) : null
      ) : (
        <>
          {page === null ? (
            <p className="m-empty" data-testid="mobile-status-waiting">
              {m("statusWaiting")}
            </p>
          ) : (
            <>
              <div
                className="m-status-summary"
                data-tone={summaryTone(page)}
                data-testid="mobile-status-summary"
              >
                <span className="m-status-dot" aria-hidden="true" />
                <p role="status">{page.text}</p>
              </div>
              {page.read_at === undefined ? null : (
                <p className="m-muted m-small" data-testid="mobile-status-stamp">
                  {m("statusAsOf", { time: formatTime(new Date(page.read_at)) })}
                </p>
              )}
              <Figures page={page} />
              <section className="m-status-section" data-testid="mobile-status-parts">
                <h2 className="m-subtitle">{m("statusParts")}</h2>
                <ul className="m-status-lines">
                  {page.rows.map((line) => (
                    <Line key={line.id} line={line} />
                  ))}
                </ul>
              </section>
            </>
          )}
          <Workers reply={reply} now={now} />
          <p className="m-muted m-small">{m("statusReadOnly")}</p>
        </>
      )}
    </main>
  );
}
