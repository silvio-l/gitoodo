// The overview on the phone (#2060): the desktop's overview page in short. What waits for you
// (from the phone's own list), the workers running now, the computer's state in one sentence,
// each release's progress and what the releases finished lately. Every section leads to its
// page; nothing here changes anything.

import type { MobileItem, Session } from "./client";
import type { Sections } from "./model";
import { PageFailure, Skeleton, usePageRead } from "./page";
import type { Platform } from "./platform";
import { PullHint } from "./pull";
import { ROW_STATE, questionsInShort, releaseName, type OverviewReply } from "./releaseModel";
import { Counts, ProgressLine } from "./Releases";
import { WorkerRow } from "./Status";
import { summaryTone } from "./statusModel";
import { lang, m } from "./texts";

function Questions({
  list,
  onOpen,
  onAll,
}: {
  readonly list: Sections | null;
  readonly onOpen: (item: MobileItem) => void;
  readonly onAll: () => void;
}) {
  const short = questionsInShort(list);
  return (
    <section className="m-status-section" data-testid="mobile-overview-questions">
      <div className="m-bar">
        <h2 className="m-subtitle">{m("overviewQuestions")}</h2>
        <button
          type="button"
          className="m-link"
          data-testid="mobile-overview-all-questions"
          onClick={onAll}
        >
          {m("overviewAllQuestions")}
        </button>
      </div>
      {short === null ? (
        <Skeleton testid="mobile-overview-questions-loading" rows={1} />
      ) : short.count === 0 ? (
        <p className="m-muted">{m("overviewNoQuestions")}</p>
      ) : (
        <>
          <p className="m-overview-count" data-testid="mobile-overview-question-count">
            {m("overviewQuestionsCount", { count: short.count })}
          </p>
          <ul className="m-list">
            {short.newest.map((item) => (
              <li key={`${item.account}/${item.repo}#${String(item.number)}`}>
                <button
                  type="button"
                  className="m-row"
                  data-testid={`mobile-overview-question-${item.repo}-${String(item.number)}`}
                  onClick={() => {
                    onOpen(item);
                  }}
                >
                  <span className="m-row-repo">
                    <bdi>
                      {item.repo}#{item.number}
                    </bdi>
                  </span>
                  <span className="m-row-title">
                    <bdi>{item.title}</bdi>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

export function Overview({
  session,
  revision,
  platform,
  list,
  onOpen,
  onQuestions,
  onStatus,
  onReleases,
}: {
  readonly session: Session;
  /** The overview's version from `sync`: a new one reads it again. */
  readonly revision: string;
  readonly platform: Pick<Platform, "feel">;
  /** The phone's question list in its sections; `null` before it arrived. */
  readonly list: Sections | null;
  readonly onOpen: (item: MobileItem) => void;
  readonly onQuestions: () => void;
  /** Opens the status page; `null` on a desktop without one. */
  readonly onStatus: (() => void) | null;
  readonly onReleases: () => void;
}) {
  const read = usePageRead<OverviewReply>(
    session,
    { op: "overview", args: { lang } },
    revision,
    platform,
  );
  const reply = read.reply;
  return (
    <main className="m-main" data-testid="mobile-overview">
      <PullHint pull={read.pull} loading={read.loading} />
      <div className="m-bar">
        <h1 className="m-title">{m("overview")}</h1>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-overview-refresh"
          onClick={read.refresh}
          disabled={read.loading}
        >
          {m("refresh")}
        </button>
      </div>
      <PageFailure error={read.error} />
      <Questions list={list} onOpen={onOpen} onAll={onQuestions} />
      {reply === null ? (
        read.error === null ? (
          <Skeleton testid="mobile-overview-loading" />
        ) : null
      ) : (
        <>
          {reply.orchestrator ? (
            <section className="m-status-section" data-testid="mobile-overview-workers">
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
                      now={read.at}
                    />
                  ))}
                </ul>
              )}
            </section>
          ) : null}
          <section className="m-status-section" data-testid="mobile-overview-computer">
            <div className="m-bar">
              <h2 className="m-subtitle">{m("overviewComputer")}</h2>
              {onStatus === null ? null : (
                <button
                  type="button"
                  className="m-link"
                  data-testid="mobile-overview-open-status"
                  onClick={onStatus}
                >
                  {m("overviewOpenStatus")}
                </button>
              )}
            </div>
            {reply.desktop === null ? (
              <p className="m-muted">{m("statusWaiting")}</p>
            ) : (
              <div className="m-status-summary" data-tone={summaryTone(reply.desktop)}>
                <span className="m-status-dot" aria-hidden="true" />
                <p>{reply.desktop.text}</p>
              </div>
            )}
          </section>
          {reply.releases.length === 0 ? null : (
            <section className="m-status-section" data-testid="mobile-overview-releases">
              <div className="m-bar">
                <h2 className="m-subtitle">{m("releases")}</h2>
                <button
                  type="button"
                  className="m-link"
                  data-testid="mobile-overview-open-releases"
                  onClick={onReleases}
                >
                  {m("overviewOpenReleases")}
                </button>
              </div>
              <ul className="m-status-lines">
                {reply.releases.map((release) => {
                  const name = releaseName(release);
                  return (
                    <li
                      key={`${release.account}/${release.repo}`}
                      className="m-status-line"
                      data-testid={`mobile-overview-release-${release.repo}`}
                    >
                      <div className="m-status-head">
                        <bdi className="m-status-name">{release.repo}</bdi>
                        <bdi className="m-muted m-small">{m(name.key, name.vars)}</bdi>
                      </div>
                      {release.progress.total === 0 ? (
                        <p className="m-muted m-small">{m("releaseNoItems")}</p>
                      ) : (
                        <>
                          <ProgressLine progress={release.progress} />
                          <Counts progress={release.progress} />
                        </>
                      )}
                    </li>
                  );
                })}
              </ul>
            </section>
          )}
          {reply.orchestrator ? (
            <section className="m-status-section" data-testid="mobile-overview-done">
              <h2 className="m-subtitle">{m("overviewDone")}</h2>
              {reply.done.length === 0 ? (
                <p className="m-muted">{m("overviewNoDone")}</p>
              ) : (
                <>
                  <p className="m-muted m-small">{m("overviewDoneHint")}</p>
                  <ul className="m-status-lines">
                    {reply.done.map((issue) => (
                      <li
                        key={`${issue.account}/${issue.repo}#${String(issue.number)}`}
                        className="m-status-line"
                      >
                        <div className="m-status-head">
                          <bdi className="m-release-title">
                            #{issue.number} {issue.title}
                          </bdi>
                          <span className="m-muted m-small">{m(ROW_STATE[issue.state])}</span>
                        </div>
                        <p className="m-muted m-small">
                          <bdi>{issue.repo}</bdi>
                        </p>
                      </li>
                    ))}
                  </ul>
                </>
              )}
            </section>
          ) : null}
        </>
      )}
    </main>
  );
}
