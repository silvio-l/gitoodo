// The releases on the phone (#2060): per repository the release the autopilot works towards,
// how far it is (done, in progress, waiting for you, open) and its issues with their state, what
// they wait for and blockers planned for another release. Only read: planning stays on the
// computer.

import { useState } from "react";
import type { Session } from "./client";
import { PageFailure, Skeleton, usePageRead } from "./page";
import type { Platform } from "./platform";
import { PullHint } from "./pull";
import {
  ROW_STATE,
  bar,
  finished,
  percent,
  releaseName,
  rowNotes,
  rowPart,
  rowTone,
  type Progress,
  type ReleaseRow,
  type ReleasesReply,
  type RepoRelease,
} from "./releaseModel";
import { formatDay, m } from "./texts";

/** The release's bar: done, in progress, waiting for you and open side by side. */
function ProgressBar({ progress }: { readonly progress: Progress }) {
  const parts = bar(progress);
  return (
    <div className="m-release-bar" aria-hidden="true">
      {parts.map((part) => (
        <span
          key={part.part}
          data-part={part.part}
          style={{ inlineSize: `${String(part.share * 100)}%` }}
        />
      ))}
    </div>
  );
}

/** "3 of 8 done · 38 %" and the bar. */
export function ProgressLine({ progress }: { readonly progress: Progress }) {
  return (
    <div className="m-release-progress">
      <ProgressBar progress={progress} />
      <p className="m-small">
        {m("releaseProgress", { done: progress.done, total: progress.total })}
        {" · "}
        <bdi>{percent(progress)} %</bdi>
      </p>
    </div>
  );
}

/** The legend: each part's swatch with its count. */
export function Counts({ progress }: { readonly progress: Progress }) {
  const counts = [
    { part: "done", key: "releaseDoneCount", count: progress.done },
    { part: "working", key: "releaseWorkingCount", count: progress.working },
    { part: "waiting", key: "releaseWaitingCount", count: progress.waiting },
    { part: "open", key: "releaseOpenCount", count: progress.open },
  ] as const;
  return (
    <ul className="m-release-counts">
      {counts.map((entry) => (
        <li
          key={entry.part}
          data-part={entry.part}
          data-testid={`mobile-release-count-${entry.part}`}
        >
          <span className="m-release-swatch" aria-hidden="true" />
          {m(entry.key, { count: entry.count })}
        </li>
      ))}
    </ul>
  );
}

function Row({ row }: { readonly row: ReleaseRow }) {
  const notes = rowNotes(row);
  return (
    <li
      className="m-release-row"
      data-outside={row.outside === true ? "true" : undefined}
      data-testid={`mobile-release-item-${String(row.number)}`}
    >
      <div className="m-status-head">
        <bdi className="m-release-title">
          #{row.number} {row.title}
        </bdi>
        <span
          className="m-status-state"
          data-tone={rowTone(row.state)}
          data-part={rowPart(row.state)}
        >
          <span className="m-release-swatch" aria-hidden="true" />
          {m(ROW_STATE[row.state])}
        </span>
      </div>
      {notes.map((note) => (
        <p key={note.key + JSON.stringify(note.vars)} className="m-muted m-small">
          {m(note.key, note.vars)}
        </p>
      ))}
    </li>
  );
}

function Release({ release }: { readonly release: RepoRelease }) {
  const [showDone, setShowDone] = useState(false);
  const name = releaseName(release);
  const open = release.items.filter((row) => !finished(row.state));
  const done = release.items.filter((row) => finished(row.state));
  const key = `${release.account}/${release.repo}`;
  return (
    <section className="m-card m-release" data-testid={`mobile-release-${release.repo}`}>
      <div>
        <p className="m-row-repo">
          <bdi>{release.repo}</bdi>
        </p>
        <h2 className="m-release-name">
          <bdi>{m(name.key, name.vars)}</bdi>
        </h2>
        {release.due === undefined ? null : (
          <p className="m-muted m-small">{m("releaseDue", { date: formatDay(release.due) })}</p>
        )}
      </div>
      {release.items.length === 0 ? (
        <p className="m-muted">{m("releaseNoItems")}</p>
      ) : (
        <>
          <ProgressLine progress={release.progress} />
          <Counts progress={release.progress} />
        </>
      )}
      {release.items.length === 0 ? null : (
        <>
          {open.length === 0 ? null : (
            <ul className="m-status-lines">
              {open.map((row) => (
                <Row key={`${key}#${String(row.number)}/${row.repo ?? ""}`} row={row} />
              ))}
            </ul>
          )}
          {done.length === 0 ? null : (
            <>
              <button
                type="button"
                className="m-link"
                aria-expanded={showDone}
                data-testid={`mobile-release-done-${release.repo}`}
                onClick={() => {
                  setShowDone((shown) => !shown);
                }}
              >
                {showDone ? m("releaseHideDone") : m("releaseShowDone", { count: done.length })}
              </button>
              {showDone ? (
                <ul className="m-status-lines">
                  {done.map((row) => (
                    <Row key={`${key}#${String(row.number)}/${row.repo ?? ""}`} row={row} />
                  ))}
                </ul>
              ) : null}
            </>
          )}
          {release.more === undefined || release.more === 0 ? null : (
            <p className="m-muted m-small">{m("releaseMore", { count: release.more })}</p>
          )}
        </>
      )}
    </section>
  );
}

export function Releases({
  session,
  revision,
  platform,
}: {
  readonly session: Session;
  /** The releases' version from `sync`: a new one reads them again. */
  readonly revision: string;
  readonly platform: Pick<Platform, "feel">;
}) {
  const read = usePageRead<ReleasesReply>(session, { op: "releases" }, revision, platform);
  const reply = read.reply;
  return (
    <main className="m-main" data-testid="mobile-releases">
      <PullHint pull={read.pull} loading={read.loading} />
      <div className="m-bar">
        <h1 className="m-title">{m("releases")}</h1>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-releases-refresh"
          onClick={read.refresh}
          disabled={read.loading}
        >
          {m("refresh")}
        </button>
      </div>
      <PageFailure error={read.error} />
      {reply === null ? (
        read.error === null ? (
          <Skeleton testid="mobile-releases-loading" />
        ) : null
      ) : !reply.orchestrator ? (
        <p className="m-empty">{m("releasesDirect")}</p>
      ) : reply.repos.length === 0 ? (
        <p className="m-empty" data-testid="mobile-releases-empty">
          {m(reply.classifier ? "releasesEmpty" : "releasesReading")}
        </p>
      ) : (
        <div className="m-releases">
          {reply.repos.map((release) => (
            <Release key={`${release.account}/${release.repo}`} release={release} />
          ))}
        </div>
      )}
    </main>
  );
}
