// Issues the autopilot gave up on (#919): they count as "needs you" in the header, the badge and
// the repos' marks, so "Asked of me" lists them too. Each line shows only why in a few words and
// one button: "Solve" opens the ways out that fit the cause, the recommended one first. Solving
// with an agent opens a session of the person's own in the issue's worktree (the autopilot leaves
// the issue alone meanwhile); while it runs the line opens it, after it the line hands the issue
// back to the autopilot in one click. Trying again is offered only when another run can go
// differently, and says why; several such issues can be tried again at once. Stuck issues the
// resolver still takes are nobody's to look at yet: they count nowhere and wait behind one quiet
// line at the end, "N the resolver is taking – show".

import { useCallback, useEffect, useId, useState } from "react";
import { ownSessionClose, ownSessionList, type OwnSession } from "../../core/agentSession";
import { builtAt } from "../../core/buildIdentity";
import { repoKey } from "../../core/repoGroups";
import type { RepoModel } from "../../core/types";
import { t, tp, type MessageKey } from "../../i18n";
import { useBuildIdentity } from "../../state/buildIdentity";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { WorkingMark } from "../../ui/WorkingMark";
import { WorkKindMark } from "../../ui/WorkKindMark";
import { announceStarted } from "../agentSession/ownSessionModel";
import type { NeedRef } from "../sidebar/repoActivity";
import { say, useNeedRun, useSolveStart } from "./needActions";
import { NeedWays } from "./NeedWays";
import {
  issueOf,
  needKey,
  retryAllOf,
  solveState,
  resolverReason,
  stallAction,
  stallReason,
  stallWays,
  type RetryWhy,
  type StallWay,
} from "./needsModel";

const LABEL: Readonly<Record<StallWay, MessageKey>> = {
  solve: "needs.waySolve",
  retry: "needs.retry",
  hand_back: "needs.handBack",
  pause: "needs.pause",
  open: "needs.open",
};

const RETRY_WHY: Readonly<Record<RetryWhy, MessageKey>> = {
  fixed: "needs.retryFixed",
  passing: "needs.retryPassing",
  signed_in: "needs.retrySignedIn",
};

/** What a way out does, said under its button; `null` for looking at the issue. */
function whyOf(way: StallWay, retry: RetryWhy | null): MessageKey | null {
  switch (way) {
    case "solve":
      return "needs.waySolveWhy";
    case "retry":
      return retry === null ? null : RETRY_WHY[retry];
    case "hand_back":
      return "needs.handBackWhy";
    case "pause":
      return "needs.pauseWhy";
    case "open":
      return null;
  }
}

/** When this machine last started "Solve with an agent" per issue key (ms); kept across starts. */
const STARTED_KEY = "gitoodo.stallSolveStarted";

function loadStarted(): Readonly<Record<string, number>> {
  try {
    const raw: unknown = JSON.parse(window.localStorage.getItem(STARTED_KEY) ?? "{}");
    if (typeof raw !== "object" || raw === null) return {};
    return Object.fromEntries(
      Object.entries(raw).filter((e): e is [string, number] => typeof e[1] === "number"),
    );
  } catch {
    return {};
  }
}

function storeStarted(started: Readonly<Record<string, number>>): void {
  try {
    window.localStorage.setItem(STARTED_KEY, JSON.stringify(started));
  } catch {
    // Private mode or full storage: a closed session no longer offers handing back here.
  }
}

/** The "Solve with an agent" sessions of the stalled issues' repositories, read every few seconds. */
function useSolveSessions(stalled: readonly NeedRef[]): {
  readonly sessions: readonly OwnSession[];
  readonly reload: () => void;
} {
  const repos = [...new Set(stalled.map((r) => JSON.stringify([r.account, r.repo])))].sort();
  const reposKey = repos.join("\n");
  const [sessions, setSessions] = useState<readonly OwnSession[]>([]);
  const [tick, setTick] = useState(0);
  const reload = useCallback(() => {
    setTick((n) => n + 1);
  }, []);
  useEffect(() => {
    let live = true;
    const pairs = reposKey === "" ? [] : reposKey.split("\n");
    const read = () => {
      void Promise.all(
        pairs.map((pair) => {
          const [account, repo] = JSON.parse(pair) as [string, string];
          return ownSessionList(account, repo).catch((): OwnSession[] => []);
        }),
      ).then((lists) => {
        if (live) setSessions(lists.flat().filter((s) => s.workspace === "issue"));
      });
    };
    read();
    const timer = setInterval(read, 5000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [reposKey, tick]);
  return { sessions, reload };
}

export function StalledIssues({
  stalled,
  taken = [],
  readModel,
}: {
  readonly stalled: readonly NeedRef[];
  /** Stuck issues the resolver still takes (`resolverTakes`): shown on demand, counted nowhere. */
  readonly taken?: readonly NeedRef[];
  readonly readModel: readonly RepoModel[];
}) {
  const router = useRouter();
  const need = useNeedRun();
  const ids = useId();
  const build = useBuildIdentity();
  const built = build === null || build === "failed" ? null : builtAt(build);
  const { sessions, reload } = useSolveSessions(stalled);
  const [started, setStarted] = useState(loadStarted);
  const [open, setOpen] = useState<string | null>(null);
  const solver = useSolveStart();
  const { solving, error: solveError } = solver;
  const rows = stalled.map((ref) => ({ ref, stall: issueOf(readModel, ref)?.stall }));
  const retryAll = retryAllOf(rows, built);
  const allBusy = need.busy === "all";
  const [showTaken, setShowTaken] = useState(false);

  const sessionsOf = (ref: NeedRef) =>
    sessions.filter(
      (s) => s.account === ref.account && s.repo === ref.repo && s.issue === ref.number,
    );

  const show = (session: OwnSession) => {
    announceStarted(session);
    router.openRepo(repoKey(session.account, session.repo));
  };

  const solve = (ref: NeedRef) => {
    const key = needKey(ref);
    solver.start(ref, (session) => {
      setOpen(null);
      const next = { ...loadStarted(), [key]: Date.now() };
      storeStarted(next);
      setStarted(next);
      reload();
      show(session);
    });
  };

  // Handing back: the issue goes to the queue; the ended sessions of it close (their worktree
  // stays for the next worker) and this machine forgets the start.
  const run = (ref: NeedRef, way: StallWay) => {
    const action = stallAction(way);
    if (action === null) return;
    if (way === "hand_back") {
      const key = needKey(ref);
      for (const s of sessionsOf(ref)) {
        if (s.ended) void ownSessionClose(s.id, true).catch(() => undefined);
      }
      const rest = Object.fromEntries(Object.entries(loadStarted()).filter(([k]) => k !== key));
      storeStarted(rest);
      setStarted(rest);
    }
    need.run(ref, action);
  };

  // The live region stays after the last line went, so its "done" is still said.
  const live = (
    <span className="visually-hidden" role="status" aria-live="polite">
      {need.announcement}
    </span>
  );
  return (
    <>
      {live}
      {stalled.length > 0 && (
        <section className="intake-bundle merge-blocks" data-testid="stalled-issues">
          <h3 className="intake-bundle__heading">{tp("needs.stalledTitle", stalled.length)}</h3>
          <p className="intake-bundle__hint">{t("needs.stalledHint")}</p>
          {retryAll.length > 1 && (
            <div className="merge-block__actions need-lines__all">
              <Button
                variant="secondary"
                busy={need.busy !== null}
                aria-description={t("needs.retryAllHint")}
                title={t("needs.retryAllHint")}
                data-testid="stalled-issues-retry-all"
                onClick={() => {
                  need.runAll(retryAll, { kind: "retry" });
                }}
              >
                {allBusy ? t("needs.busy") : tp("needs.retryAll", retryAll.length)}
              </Button>
            </div>
          )}
          <ul className="intake-bundle__rows">
            {rows.map(({ ref, stall }) => {
              const key = needKey(ref);
              const issue = issueOf(readModel, ref);
              const title = issue?.title ?? "";
              const own = sessionsOf(ref);
              const state = solveState(stall, own, started[key] ?? null, issue?.resolver);
              const { ways, retry } = stallWays(stall, built, state);
              const running = own.find((s) => !s.ended);
              // After a session, handing back is one click on the line; "Solve" keeps the rest.
              const handBack = ways[0] === "hand_back";
              const shown = handBack ? ways.slice(1) : ways;
              const busy = need.busy === key || allBusy || solving === key;
              // Someone works on the issue right now: the resolver's run or the person's own
              // session. The row turns like the sidebar's repos with work going on.
              const working =
                state === "running" ||
                (state === "resolver" && issue?.resolver?.state === "running");
              const expanded = open === key;
              const panel = `${ids}-${key}`;
              const reason =
                state === "running"
                  ? t("needs.working")
                  : state === "worked"
                    ? t("needs.worked")
                    : state === "resolver" && issue?.resolver !== undefined
                      ? say(resolverReason(issue.resolver, say(stallReason(stall))))
                      : say(stallReason(stall));
              return (
                <li
                  key={key}
                  className={`merge-block need-line${state === "resolver" ? " kind-tint" : ""}`}
                  data-kind={state === "resolver" ? "resolver" : undefined}
                  data-testid="stalled-issue"
                  data-cause={stall?.cause ?? "unknown"}
                  data-state={state}
                  data-working={working ? "true" : undefined}
                >
                  <div className="need-line__head">
                    <p className="merge-block__place need-line__place">
                      {working && <WorkingMark testId="stalled-issue-working" />}
                      {`${ref.repo} #${String(ref.number)}`}
                      {state === "resolver" && (
                        <WorkKindMark kind="resolver" decorative testId="stalled-issue-kind" />
                      )}
                    </p>
                    {title !== "" && (
                      <p className="need-line__title" title={title}>
                        {title}
                      </p>
                    )}
                  </div>
                  <div className="need-line__body">
                    <p className="need-line__why" data-testid="stalled-issue-reason">
                      {reason}
                    </p>
                    <div className="merge-block__actions">
                      {state === "resolver" ? null : running !== undefined ? (
                        <Button
                          variant="primary"
                          data-testid="stalled-issue-open-session"
                          onClick={() => {
                            show(running);
                          }}
                        >
                          {t("needs.openSession")}
                        </Button>
                      ) : (
                        <>
                          {handBack && (
                            <Button
                              variant="primary"
                              busy={busy}
                              title={t("needs.handBackWhy")}
                              aria-description={t("needs.handBackWhy")}
                              data-testid="stalled-issue-hand-back"
                              onClick={() => {
                                run(ref, "hand_back");
                              }}
                            >
                              {busy ? t("needs.busy") : t("needs.handBack")}
                            </Button>
                          )}
                          <Button
                            variant={expanded || handBack ? "secondary" : "primary"}
                            aria-expanded={expanded}
                            aria-controls={expanded ? panel : undefined}
                            busy={busy}
                            data-testid="stalled-issue-solve"
                            onClick={() => {
                              setOpen(expanded ? null : key);
                            }}
                          >
                            {busy && !handBack ? t("needs.busy") : t("needs.solve")}
                          </Button>
                        </>
                      )}
                    </div>
                  </div>
                  {expanded && running === undefined && (
                    <NeedWays
                      id={panel}
                      label={t("needs.ways", { repo: ref.repo, number: ref.number })}
                      recommendFirst={!handBack}
                      testId="stalled-issue-ways"
                      ways={shown.map((way) => {
                        const why = whyOf(way, retry);
                        return {
                          id: way,
                          label: t(LABEL[way]),
                          why: why === null ? null : t(why),
                          disabled: busy && way !== "open",
                          testId: `stalled-issue-way-${way.replace("_", "-")}`,
                          onChoose: () => {
                            if (way === "open") {
                              router.openRepo(repoKey(ref.account, ref.repo), ref.number);
                            } else if (way === "solve") {
                              solve(ref);
                            } else {
                              run(ref, way);
                            }
                          },
                        };
                      })}
                    />
                  )}
                  {solveError?.key === key && (
                    <p className="merge-block__hint" role="alert">
                      {solveError.text}
                    </p>
                  )}
                  {need.failed.has(key) && (
                    <p className="merge-block__hint" role="alert">
                      {t("needs.failed")}
                    </p>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      )}
      {taken.length > 0 && (
        <section
          className="questions-others stalled-taken"
          aria-label={t("needs.resolverTakesTitle")}
          data-testid="stalled-taken"
        >
          <button
            type="button"
            className="questions-others__toggle"
            aria-expanded={showTaken}
            onClick={() => {
              setShowTaken((v) => !v);
            }}
            data-testid="stalled-taken-toggle"
          >
            <Icon name="chevron" />
            {showTaken ? t("needs.resolverTakesHide") : tp("needs.resolverTakesShow", taken.length)}
          </button>
          {showTaken && (
            <div className="intake-bundle merge-blocks stalled-taken__list">
              <ul className="intake-bundle__rows">
                {taken.map((ref) => (
                  <TakenLine key={needKey(ref)} ref_={ref} readModel={readModel} />
                ))}
              </ul>
            </div>
          )}
        </section>
      )}
    </>
  );
}

/** A stuck issue the resolver takes: where it stands, turning while its run works on it. */
function TakenLine({
  ref_: ref,
  readModel,
}: {
  readonly ref_: NeedRef;
  readonly readModel: readonly RepoModel[];
}) {
  const router = useRouter();
  const issue = issueOf(readModel, ref);
  const title = issue?.title ?? "";
  const view = issue?.resolver;
  const working = view?.state === "running";
  const cause = say(stallReason(issue?.stall));
  return (
    <li
      className="merge-block need-line kind-tint"
      data-kind="resolver"
      data-testid="stalled-taken-issue"
      data-working={working ? "true" : undefined}
    >
      <div className="need-line__head">
        <p className="merge-block__place need-line__place">
          {working && <WorkingMark testId="stalled-taken-working" />}
          {`${ref.repo} #${String(ref.number)}`}
          <WorkKindMark kind="resolver" decorative testId="stalled-taken-kind" />
        </p>
        {title !== "" && (
          <p className="need-line__title" title={title}>
            {title}
          </p>
        )}
      </div>
      <div className="need-line__body">
        <p className="need-line__why" data-testid="stalled-taken-reason">
          {view === undefined ? cause : say(resolverReason(view, cause))}
        </p>
        <div className="merge-block__actions">
          <Button
            variant="secondary"
            onClick={() => {
              router.openRepo(repoKey(ref.account, ref.repo), ref.number);
            }}
            data-testid="stalled-taken-open"
          >
            {t("needs.open")}
          </Button>
        </div>
      </div>
    </li>
  );
}
