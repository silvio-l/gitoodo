// The one calm line a list shows in place while it still loads (#1421, docs/startup.md): what
// loads, how far, and a slim bar under it. No spinner: the bar fills as repositories come in and
// runs as a quiet band while the total is not known. It goes once the list has its data.
// Screen readers hear it through one live region at most every few seconds, however many lines
// show at once.

import { useEffect, useState, useSyncExternalStore } from "react";
import { formatPercent, t, type MessageKey } from "../../i18n";
import { loadLine, type LoadLineModel } from "../../state/loadLine";
import { BAR_AFTER_MS } from "../../state/startDialog";
import { useLoadProgress } from "../../state/sync";
import "./LoadLine.css";

/** Screen readers hear the progress at most this often. */
const ANNOUNCE_EVERY_MS = 5_000;

const WHAT = {
  queue: "startDialog.lineQueue",
  workers: "startDialog.lineWorkers",
  repos: "startDialog.lineRepos",
  release: "startDialog.lineRelease",
  questions: "startDialog.lineQuestions",
  status: "startDialog.lineStatus",
  board: "startDialog.lineBoard",
  sync: "startDialog.lineSync",
} as const satisfies Record<string, MessageKey>;

export type LoadWhat = keyof typeof WHAT;

/** The line of the list, `null` once it has its data; see {@link loadLine}. */
export function useLoadLine(pending = false): LoadLineModel | null {
  const progress = useLoadProgress();
  // Outside the app's sync (tests, onboarding) nothing is counted: only a waiting list says so.
  if (progress === null) return pending ? { done: 0, total: null, percent: null } : null;
  return loadLine(progress, pending);
}

// Only the first line on screen speaks: three lists loading at once say it once, not three times.
const speakers: symbol[] = [];
const listeners = new Set<() => void>();
const notify = () => {
  for (const listener of listeners) listener();
};

function useSpeaker(): boolean {
  const [me] = useState(() => Symbol("load-line"));
  useEffect(() => {
    speakers.push(me);
    notify();
    return () => {
      speakers.splice(speakers.indexOf(me), 1);
      notify();
    };
  }, [me]);
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    () => speakers[0] === me,
    // Server rendering (tests) has no screen reader to speak to.
    () => false,
  );
}

/** "12/33 Repos (36 %)", or nothing while the total is not known. */
export function countText(model: LoadLineModel): string | null {
  if (model.total === null || model.percent === null) return null;
  return t("startDialog.lineCount", {
    done: model.done,
    total: model.total,
    percent: formatPercent(model.percent),
  });
}

/**
 * The list's line while it loads: `pending` keeps it after the repositories are in, while the
 * list waits for its own source. Renders nothing once the list has its data.
 */
export function LoadLine({
  what,
  pending = false,
  testId,
}: {
  readonly what: LoadWhat;
  readonly pending?: boolean;
  readonly testId?: string;
}) {
  const model = useLoadLine(pending);
  if (model === null) return null;
  return <LoadLineView what={what} model={model} testId={testId} />;
}

export function LoadLineView({
  what,
  model,
  testId,
  inline = false,
  title,
}: {
  readonly what: LoadWhat;
  readonly model: LoadLineModel;
  readonly testId?: string | undefined;
  /** Text and a short bar side by side, for the status bar. */
  readonly inline?: boolean;
  readonly title?: string | undefined;
}) {
  const label = t(WHAT[what]);
  const count = countText(model);
  const known = model.total !== null && model.percent !== null;
  const speaks = useSpeaker();
  // In the status bar the bar joins after a moment: a short sync stays a quiet line of text.
  const [shownAt] = useState(() => Date.now());
  const [barDue, setBarDue] = useState(!inline);
  useEffect(() => {
    if (barDue) return undefined;
    const id = window.setTimeout(
      () => {
        setBarDue(true);
      },
      Math.max(0, shownAt + BAR_AFTER_MS - Date.now()),
    );
    return () => {
      window.clearTimeout(id);
    };
  }, [barDue, shownAt]);

  // Throttled: the first at once, then at most every few seconds.
  const text = count === null ? label : `${label} ${count}`;
  const [spoken, setSpoken] = useState({ text: "", at: 0 });
  useEffect(() => {
    if (!speaks || text === spoken.text) return;
    const wait = Math.max(0, spoken.at + ANNOUNCE_EVERY_MS - Date.now());
    const id = window.setTimeout(() => {
      setSpoken({ text, at: Date.now() });
    }, wait);
    return () => {
      window.clearTimeout(id);
    };
  }, [speaks, text, spoken]);

  return (
    <div
      className={inline ? "load-line load-line--inline" : "load-line"}
      aria-busy="true"
      data-testid={testId ?? `load-line-${what}`}
      data-loading="true"
      title={title}
    >
      <p className="load-line__text">
        <span className="load-line__what">{label}</span>
        {count !== null && <span className="load-line__count">{count}</span>}
      </p>
      {barDue && (
        <div
          className="load-line__track"
          role="progressbar"
          aria-label={label}
          aria-valuemin={0}
          {...(known
            ? {
                "aria-valuemax": 100,
                "aria-valuenow": model.percent,
                "aria-valuetext": count ?? undefined,
              }
            : {})}
        >
          <span
            className="load-line__fill"
            data-indeterminate={!known}
            style={known ? { inlineSize: `${String(model.percent)}%` } : undefined}
          />
        </div>
      )}
      {speaks && (
        <p className="visually-hidden" role="status" aria-live="polite">
          {spoken.text}
        </p>
      )}
    </div>
  );
}
