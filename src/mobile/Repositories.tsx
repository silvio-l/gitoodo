import { useCallback, useEffect, useState } from "react";
import { MobileError, type Session } from "./client";
import { failureText } from "./model";
import { PageFailure, Skeleton, usePageRead } from "./page";
import type { Platform } from "./platform";
import { PullHint } from "./pull";
import { pilotLabel, type Repository } from "./repositoryModel";
import { m } from "./texts";

interface RepoList {
  readonly repos: readonly Repository[];
  readonly dispatcher: boolean;
}

interface Worker {
  readonly number: number;
  readonly title: string;
  readonly host?: string;
  readonly state:
    | "working"
    | "needs_you"
    | "at_prompt"
    | "held"
    | "limited"
    | "disk_paused"
    | "in_review"
    | "needs_human"
    | "stalled";
}

interface Workers {
  readonly running: readonly Worker[];
  readonly recent: readonly Worker[];
}

function message(error: unknown) {
  const failure = error instanceof MobileError ? error : new MobileError("malformed");
  return m(failureText(failure) ?? "failed", { reason: failure.category });
}

/** Keep the last read visible during sync, and discard replies for an older revision. */
function useView<T>(read: () => Promise<T>, revision: string, pageError: string | null) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    void read().then(
      (value) => {
        if (live) {
          setData(value);
          setError(null);
        }
      },
      (err: unknown) => {
        if (live) setError(message(err));
      },
    );
    return () => {
      live = false;
    };
  }, [revision, read, attempt]);
  const status =
    error !== null ? (
      <div>
        {error !== pageError && (
          <p role="alert" className="m-failure">
            {error}
          </p>
        )}
        <button
          type="button"
          data-testid="mobile-repo-retry"
          className="m-button m-quiet"
          onClick={() => {
            setAttempt((n) => n + 1);
          }}
        >
          {m("tryAgain")}
        </button>
      </div>
    ) : data === null ? (
      <p role="status">{m("loading")}</p>
    ) : null;
  return { data, status };
}

function SessionList({
  session,
  account,
  repo,
  revision,
  pageError,
}: {
  readonly session: Session;
  readonly account: string;
  readonly repo: string;
  readonly revision: string;
  readonly pageError: string | null;
}) {
  const read = useCallback(
    () => session.call<Workers>({ op: "sessions", args: { account, repo } }),
    [session, account, repo],
  );
  const { data, status } = useView(read, revision, pageError);
  const workers = data && [...data.running, ...data.recent];
  return (
    <>
      {status}
      {workers &&
        (workers.length === 0 ? (
          <p className="m-muted">{m("noSessions")}</p>
        ) : (
          <ul className="m-list">
            {workers.map((worker) => (
              <li key={worker.number}>
                <bdi>
                  #{worker.number} {worker.title}
                </bdi>
                <p className="m-muted">
                  {m(worker.state)}{" "}
                  {worker.host && (
                    <>
                      · <bdi>{worker.host}</bdi>
                    </>
                  )}
                </p>
              </li>
            ))}
          </ul>
        ))}
    </>
  );
}

function Pilot({
  session,
  repo,
  onChange,
}: {
  readonly session: Session;
  readonly repo: Repository;
  readonly onChange: () => void;
}) {
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function apply() {
    setBusy(true);
    setError(null);
    try {
      await session.call({
        op: "autopilot",
        args: { account: repo.account, repo: repo.repo, on: !repo.autopilot },
      });
      setConfirm(false);
      onChange();
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div>
      {error && <p role="alert">{error}</p>}
      {confirm ? (
        <>
          <p>{m(repo.autopilot ? "pausePilot" : "startPilot", { repo: repo.repo })}</p>
          <div className="m-actions">
            <button
              type="button"
              data-testid="mobile-pilot-confirm"
              className="m-button"
              disabled={busy}
              onClick={() => void apply()}
            >
              {m("yes")}
            </button>
            <button
              type="button"
              data-testid="mobile-pilot-cancel"
              className="m-button m-quiet"
              disabled={busy}
              onClick={() => {
                setConfirm(false);
              }}
            >
              {m("cancel")}
            </button>
          </div>
        </>
      ) : (
        <button
          type="button"
          data-testid="mobile-pilot"
          role="switch"
          aria-label={m("pilotName", { repo: repo.repo })}
          aria-checked={repo.autopilot}
          className="m-button m-quiet"
          onClick={() => {
            setConfirm(true);
          }}
        >
          <span className="m-switch-track" aria-hidden="true" />
          {m(pilotLabel(repo))}
        </button>
      )}
    </div>
  );
}

export function Repositories({
  session,
  revision,
  platform,
  onChange,
}: {
  readonly session: Session;
  readonly revision: string;
  readonly platform: Pick<Platform, "feel">;
  readonly onChange: () => void;
}) {
  // The same read as the other pages (#2193): a refresh button, pull to refresh and the
  // skeleton until the first reply.
  const read = usePageRead<RepoList>(session, { op: "repos" }, revision, platform);
  const data = read.reply;
  const [expanded, setExpanded] = useState<string | null>(null);
  return (
    <main data-testid="mobile-repositories" className="m-main">
      <PullHint pull={read.pull} loading={read.loading} />
      <div className="m-bar">
        <h1 className="m-title">{m("repositories")}</h1>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-repos-refresh"
          onClick={read.refresh}
          disabled={read.loading}
        >
          {m("refresh")}
        </button>
      </div>
      <PageFailure error={read.error} />
      {data === null ? (
        read.error === null ? (
          <Skeleton testid="mobile-repos-loading" rows={3} />
        ) : null
      ) : (
        <>
          {!data.dispatcher && <p className="m-muted">{m("dispatcherOffline")}</p>}
          {data.repos.length === 0 && <p className="m-empty">{m("reposEmpty")}</p>}
          {data.repos.map((repo) => {
            const id = JSON.stringify([repo.account, repo.repo]);
            return (
              <section key={id} className="m-repository">
                <h2 className="m-subtitle">
                  <bdi>{repo.repo}</bdi>
                </h2>
                <Pilot key={repo.state} repo={repo} session={session} onChange={onChange} />
                <button
                  type="button"
                  data-testid="mobile-repo-sessions"
                  className="m-button m-quiet"
                  aria-expanded={expanded === id}
                  onClick={() => {
                    setExpanded(expanded === id ? null : id);
                  }}
                >
                  {m("repoSessions", { count: repo.running })}
                </button>
                {expanded === id && (
                  <SessionList
                    session={session}
                    account={repo.account}
                    repo={repo.repo}
                    revision={revision}
                    pageError={read.error === null ? null : message(read.error)}
                  />
                )}
              </section>
            );
          })}
        </>
      )}
    </main>
  );
}
