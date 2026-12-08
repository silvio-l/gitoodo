// The local-copy step for every repo adopted in this run (#590): one shared clone folder, one row
// per repo with its state (copy found, will be cloned, skipped, cloning, failed), its own folder
// as an override, select all/none, and one confirm that queues the background clones (#755).
// Nothing is cloned before that confirm; the clone itself and its token stay in Rust.

import { useEffect, useId, useRef, useState } from "react";
import {
  chooseFolder,
  clonesStart,
  clonesStatus,
  setupSetLocalPath,
  type ActiveRepo,
  type CloneJob,
  type CopyRepo,
} from "../../core/api";
import { formatPercent, t, tp, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { useFocusRescue } from "../../ui/focusRescue";
import {
  cloneProgress,
  copyKey,
  copyRows,
  selectAll,
  selectNone,
  selectable,
  toClone,
  toggleSkip,
  type CloneProgress,
  type CopyRow,
} from "./copyPlan";
import { CloneRoot, cloneText, refusedPath } from "./RepoDetail";

/** How often the clone status is read while a clone of this step runs. */
const POLL_MS = 700;

export function LocalCopies({
  repos,
  required,
  copies,
  skipped,
  confirmed,
  testId,
  onSkipped,
  onConfirmed,
  onChanged,
}: {
  /** Every repo adopted in this run, the assistant's target first. */
  readonly repos: readonly CopyRepo[];
  /** Key (`account\nrepo`) of the target, whose copy the first worker needs. */
  readonly required: string | null;
  /** The active repos of the last check with their local copies. */
  readonly copies: readonly ActiveRepo[];
  readonly skipped: ReadonlySet<string>;
  readonly confirmed: boolean;
  readonly testId: string;
  readonly onSkipped: (next: ReadonlySet<string>) => void;
  readonly onConfirmed: () => void;
  /** Runs the checks again, e.g. after a clone finished or a folder changed. */
  readonly onChanged: () => void;
}) {
  const [jobs, setJobs] = useState<readonly CloneJob[]>([]);
  const [started, setStarted] = useState<ReadonlySet<string>>(() => new Set());
  const [round, setRound] = useState(0);
  const [startFailed, setStartFailed] = useState(false);
  const [problems, setProblems] = useState<ReadonlyMap<string, MessageKey>>(() => new Map());
  const [choosing, setChoosing] = useState<string | null>(null);

  const rows = copyRows(repos, copies, skipped, jobs, required);
  const progress = cloneProgress(rows, started);
  const running = progress?.active ?? false;

  // The clone status once, then again while a clone of this step is queued or running; each clone
  // of this step that ends runs the checks again (once), so its row shows the copy.
  const changed = useRef(onChanged);
  useEffect(() => {
    changed.current = onChanged;
  });
  const reported = useRef<ReadonlySet<number>>(new Set());
  useEffect(() => {
    let live = true;
    let timer = 0;
    const read = () => {
      clonesStatus().then(
        (next) => {
          if (!live) return;
          setJobs(next.jobs);
          const mine = next.jobs.flatMap((j, index) =>
            started.has(copyKey(j)) ? [{ state: j.state, index }] : [],
          );
          const ended = mine.filter(
            (j) => (j.state === "done" || j.state === "failed") && !reported.current.has(j.index),
          );
          if (ended.length > 0) {
            reported.current = new Set([...reported.current, ...ended.map((j) => j.index)]);
            changed.current();
          }
          if (mine.some((j) => j.state === "queued" || j.state === "running")) {
            timer = window.setTimeout(read, POLL_MS);
          }
        },
        () => {
          if (live) timer = window.setTimeout(read, POLL_MS * 4);
        },
      );
    };
    read();
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [round, started]);

  // Starting removes the confirm button's work; focus then goes to the list heading.
  const listId = useId();
  const arm = useFocusRescue(`${String(round)}\n${String(progress?.done ?? 0)}`, () =>
    document.getElementById(`${listId}-title`),
  );

  const start = (list: readonly CopyRow[]) => {
    if (list.length === 0) return;
    arm();
    setStartFailed(false);
    clonesStart(list.map((r) => ({ account: r.account, repo: r.repo, size_kb: null }))).then(
      (status) => {
        setJobs(status.jobs);
        setStarted((s) => new Set([...s, ...list.map((r) => r.key)]));
        setRound((n) => n + 1);
      },
      () => {
        setStartFailed(true);
      },
    );
  };

  const problem = (key: string, value: MessageKey | null) => {
    setProblems((p) => {
      const next = new Map(p);
      if (value === null) next.delete(key);
      else next.set(key, value);
      return next;
    });
  };

  const setPath = (row: CopyRow, path: string | null) => {
    problem(row.key, null);
    setupSetLocalPath(row.account, row.repo, path).then(
      () => {
        onChanged();
      },
      (err: unknown) => {
        problem(row.key, refusedPath(err) ?? "repoDetail.pathFailed");
      },
    );
  };

  const choose = (row: CopyRow) => {
    setChoosing(row.key);
    chooseFolder(
      t("repoDetail.chooseTitle"),
      t("repoDetail.chooseMessage", { repo: row.repo }),
      t("repoDetail.choosePrompt"),
      row.copy?.local_path ?? row.copy?.clone_path ?? null,
    ).then(
      (chosen) => {
        setChoosing(null);
        if (chosen !== null) setPath(row, chosen);
      },
      () => {
        setChoosing(null);
        problem(row.key, "repoDetail.chooseFailed");
      },
    );
  };

  return (
    <LocalCopiesView
      rows={rows}
      progress={progress}
      confirmed={confirmed}
      busy={running || choosing !== null}
      startFailed={startFailed}
      problems={problems}
      listId={listId}
      testId={testId}
      root={
        <Card as="ul">
          <CloneRoot testId={testId} disabled={running} onChanged={onChanged} />
        </Card>
      }
      onToggle={(row) => {
        onSkipped(toggleSkip(skipped, row.key));
      }}
      onAll={() => {
        onSkipped(selectAll(skipped, rows));
      }}
      onNone={() => {
        onSkipped(selectNone(skipped, rows));
      }}
      onConfirm={() => {
        onConfirmed();
        start(toClone(rows));
      }}
      onRetry={(row) => {
        start([row]);
      }}
      onChoose={choose}
      onReset={(row) => {
        setPath(row, null);
      }}
    />
  );
}

/** What a row's state says, as one line. */
function stateText(row: CopyRow): string {
  switch (row.state.kind) {
    case "checking":
      return t("setup.copiesChecking");
    case "ready":
      return t(row.copy?.copy_source === "clone_root" ? "setup.cloneReady" : "setup.copiesFound");
    case "blocked":
      return row.copy === null ? "" : cloneText(row.copy.clone);
    case "planned":
      return t("setup.copiesPlanned");
    case "skipped":
      return t("setup.copiesSkipped");
    case "queued":
      return t("setup.copiesQueued");
    case "running":
      return t("setup.copiesRunning", { percent: formatPercent(row.state.percent) });
    case "failed":
      return t("setup.copiesFailedShort");
    case "cloned":
      return t("setup.copiesCloned");
  }
}

/** The step without its effects, so it renders the same in tests. */
export function LocalCopiesView({
  rows,
  progress,
  confirmed,
  busy,
  startFailed,
  problems,
  listId,
  testId,
  root,
  onToggle,
  onAll,
  onNone,
  onConfirm,
  onRetry,
  onChoose,
  onReset,
}: {
  readonly rows: readonly CopyRow[];
  readonly progress: CloneProgress | null;
  readonly confirmed: boolean;
  /** A clone of this step runs or the folder picker is open. */
  readonly busy: boolean;
  readonly startFailed: boolean;
  /** Per repo key: why its own folder was not taken. */
  readonly problems: ReadonlyMap<string, MessageKey>;
  readonly listId: string;
  readonly testId: string;
  /** The shared clone folder above the list. */
  readonly root: React.ReactNode;
  readonly onToggle: (row: CopyRow) => void;
  readonly onAll: () => void;
  readonly onNone: () => void;
  readonly onConfirm: () => void;
  readonly onRetry: (row: CopyRow) => void;
  readonly onChoose: (row: CopyRow) => void;
  readonly onReset: (row: CopyRow) => void;
}) {
  const choosable = rows.filter(selectable);
  const planned = toClone(rows).length;
  const skippedCount = rows.filter((r) => r.state.kind === "skipped").length;
  const summary =
    progress === null
      ? null
      : [
          t("setup.copiesProgress", { done: progress.done, total: progress.total }),
          progress.failed > 0 ? tp("setup.copiesProgressFailed", progress.failed) : null,
        ]
          .filter((s) => s !== null)
          .join(" · ");
  return (
    <section className="setup-copies" aria-labelledby={`${listId}-title`} data-testid={testId}>
      {root}
      <div className="setup-copies__head">
        <h4 className="wizard-label" id={`${listId}-title`} tabIndex={-1}>
          {tp("setup.copiesTitle", rows.length)}
        </h4>
        {choosable.length > 1 && (
          <div className="setup-copies__select">
            <Button variant="secondary" onClick={onAll} busy={busy} data-testid={`${testId}-all`}>
              {t("setup.copiesAll")}
            </Button>
            <Button variant="secondary" onClick={onNone} busy={busy} data-testid={`${testId}-none`}>
              {t("setup.copiesNone")}
            </Button>
          </div>
        )}
      </div>
      <p className="settings-switch__hint">{t("setup.copiesHint")}</p>
      <ul className="setup-copies__rows" aria-labelledby={`${listId}-title`}>
        {rows.map((row) => {
          const id = `${listId}-${row.key.replace(/\W/g, "-")}`;
          const kind = row.state.kind;
          const cloning = kind === "queued" || kind === "running";
          const problem = problems.get(row.key);
          return (
            <li
              key={row.key}
              className={`setup-copies__row setup-copies__row--${kind}`}
              data-state={kind}
              data-testid={`${testId}-row-${row.repo}`}
            >
              <div className="setup-copies__line">
                {selectable(row) ? (
                  <input
                    id={`${id}-pick`}
                    type="checkbox"
                    checked={kind !== "skipped"}
                    disabled={busy}
                    aria-describedby={`${id}-state${row.copy === null ? "" : ` ${id}-path`}`}
                    onChange={() => {
                      onToggle(row);
                    }}
                    data-testid={`${testId}-pick-${row.repo}`}
                  />
                ) : (
                  <span className="setup-copies__mark" aria-hidden="true">
                    {kind === "ready" || kind === "cloned" ? (
                      <Icon name="check" />
                    ) : kind === "blocked" ? (
                      "!"
                    ) : null}
                  </span>
                )}
                {selectable(row) ? (
                  <label className="setup-copies__name" htmlFor={`${id}-pick`}>
                    <code dir="ltr">{row.repo}</code>
                  </label>
                ) : (
                  <code className="setup-copies__name" dir="ltr">
                    {row.repo}
                  </code>
                )}
                <span
                  className="settings-switch__hint setup-copies__state"
                  id={`${id}-state`}
                  data-testid={`${testId}-state-${row.repo}`}
                >
                  {stateText(row)}
                  {row.required && kind !== "ready" ? ` · ${t("setup.copiesRequired")}` : ""}
                </span>
              </div>
              {row.copy !== null && (
                <span className="repo-detail__path setup-copies__path" dir="ltr" id={`${id}-path`}>
                  {row.copy.clone_path}
                </span>
              )}
              {kind === "running" && (
                <span className="setup-copies__bar" aria-hidden="true">
                  <span
                    className="setup-copies__fill"
                    style={{ inlineSize: `${String(row.state.percent)}%` }}
                  />
                </span>
              )}
              {row.copy !== null && !cloning && kind !== "ready" && kind !== "cloned" && (
                <div className="setup-copies__actions">
                  <Button
                    variant="secondary"
                    onClick={() => {
                      onChoose(row);
                    }}
                    disabled={busy}
                    aria-label={t("setup.copiesChooseLabel", { repo: row.repo })}
                    data-testid={`${testId}-choose-${row.repo}`}
                  >
                    {t("setup.copiesChoose")}
                  </Button>
                  {row.copy.local_path !== null && (
                    <Button
                      variant="secondary"
                      onClick={() => {
                        onReset(row);
                      }}
                      disabled={busy}
                      aria-label={t("setup.copiesResetLabel", { repo: row.repo })}
                      data-testid={`${testId}-reset-${row.repo}`}
                    >
                      {t("setup.copiesReset")}
                    </Button>
                  )}
                </div>
              )}
              {row.state.kind === "failed" && (
                <ErrorBar
                  message={t("setup.copiesFailed", {
                    repo: row.repo,
                    error: row.state.error,
                  })}
                  actionLabel={t("setup.retry")}
                  onAction={() => {
                    onRetry(row);
                  }}
                  testId={`${testId}-error-${row.repo}`}
                />
              )}
              {problem !== undefined && (
                <ErrorBar
                  message={t(problem, { repo: row.repo })}
                  testId={`${testId}-problem-${row.repo}`}
                />
              )}
            </li>
          );
        })}
      </ul>
      {progress !== null && summary !== null && (
        <div className="setup-copies__progress">
          <span className="setup-copies__summary" role="status" data-testid={`${testId}-progress`}>
            {summary}
          </span>
          <div
            className="setup-copies__bar"
            role="progressbar"
            aria-labelledby={`${listId}-title`}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={progress.percent}
            aria-valuetext={summary}
          >
            <span
              className="setup-copies__fill"
              style={{ inlineSize: `${String(progress.percent)}%` }}
            />
          </div>
        </div>
      )}
      {startFailed && (
        <ErrorBar message={t("setup.copiesStartFailed")} log testId={`${testId}-start-error`} />
      )}
      {(planned > 0 || (!confirmed && skippedCount > 0)) && (
        <div className="setup-actions">
          <Button
            variant="primary"
            onClick={onConfirm}
            busy={busy}
            aria-busy={busy}
            data-testid={`${testId}-run`}
          >
            {planned > 0 ? tp("setup.copiesRun", planned) : t("setup.copiesContinue")}
          </Button>
        </div>
      )}
    </section>
  );
}
