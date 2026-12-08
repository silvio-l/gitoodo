// Gitoodo's care of a person's pull request in the item view (#2374, #2378): whether Gitoodo
// looks after it and who merges, why it cannot take it, and for a person with write access the
// handover (the person merges unless they tick the merge choice), the change of the merge choice
// and the withdrawal. Each writes the same labels a person sets on the forge; the sheet shows
// the labels as written.

import { useCallback, useEffect, useId, useState } from "react";
import { pullCare, setPullCare, type CareState } from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { useFocusRescue } from "../../ui/focusRescue";
import { errorText } from "../detail/errors";
import { loadErrorText } from "./loadError";
import { ACTION_KEY, careView, doneKey, wantOf, type CareAction } from "./careModel";

type Load =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly error: unknown }
  | { readonly state: "ready"; readonly care: CareState };

export function PullCare({
  account,
  repo,
  number,
  reloadKey,
  onLabels,
  onNote,
}: {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  /** Changes when the sheet reads the thread again; the care is read again with it. */
  readonly reloadKey: number;
  /** The labels as the forge took them after a change. */
  readonly onLabels: (labels: readonly string[]) => void;
  /** Quiet confirmation for the sheet's live region. */
  readonly onNote: (text: string) => void;
}) {
  const uid = useId();
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    // A reload keeps the shown state until the new one arrives.
    let live = true;
    pullCare(account, repo, number).then(
      (care) => {
        if (live) setLoad({ state: "ready", care });
      },
      (error: unknown) => {
        if (live) setLoad({ state: "failed", error });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, number, reloadKey, attempt]);

  const [gitoodoMerges, setGitoodoMerges] = useState(false);
  const [running, setRunning] = useState<CareAction | null>(null);
  const [failed, setFailed] = useState<{ action: CareAction; error: unknown } | null>(null);
  // The pressed button can vanish with the new state; the first remaining one takes the focus.
  const rescue = useFocusRescue(running !== null, () =>
    document.querySelector<HTMLElement>(`[data-care-actions="${uid}"] button`),
  );

  const act = useCallback(
    (action: CareAction) => {
      if (running !== null) return;
      setRunning(action);
      setFailed(null);
      setPullCare(account, repo, number, wantOf(action, gitoodoMerges)).then(
        (care) => {
          rescue();
          setRunning(null);
          setLoad({ state: "ready", care });
          setGitoodoMerges(false);
          onLabels(care.labels);
          onNote(t(doneKey(action, gitoodoMerges)));
        },
        (error: unknown) => {
          rescue();
          setRunning(null);
          setFailed({ action, error });
        },
      );
    },
    [account, repo, number, gitoodoMerges, running, rescue, onLabels, onNote],
  );

  const view = load.state === "ready" ? careView(load.care) : null;
  if (load.state === "ready" && view === null) return null;
  const headingId = `${uid}-care`;
  const choiceId = `${uid}-merge`;

  return (
    <section className="item-sheet__care" aria-labelledby={headingId} data-testid="repo-item-care">
      <h3 className="item-sheet__heading" id={headingId}>
        {t("pullCare.title")}
      </h3>
      {load.state === "loading" && (
        <p className="board-sheet__none" data-testid="repo-item-care-loading">
          {t("pullCare.checking")}
        </p>
      )}
      {load.state === "failed" && (
        <ErrorBar
          message={t("pullCare.loadFailed", { reason: loadErrorText(load.error) })}
          actionLabel={t("pullCare.retry")}
          onAction={() => {
            setLoad({ state: "loading" });
            setAttempt((a) => a + 1);
          }}
          testId="repo-item-care-error"
        />
      )}
      {load.state === "ready" && view !== null && (
        <>
          <p
            className={`item-sheet__care-status item-sheet__care-status--${load.care.order ?? "none"}`}
            data-testid="repo-item-care-status"
            data-order={load.care.order ?? "none"}
          >
            {t(view.status)}
            {view.reason !== null && (
              <>
                {" "}
                <span data-testid="repo-item-care-reason" data-reason={load.care.refusal}>
                  {t(view.reason)}
                </span>
              </>
            )}
          </p>
          {view.orphan !== null && (
            <p
              className="item-sheet__hint"
              data-testid="repo-item-care-orphan"
              data-orphan={load.care.orphan}
            >
              <strong>{t(view.orphan.label)}</strong> {t(view.orphan.hint)}
            </p>
          )}
          {view.mergeChoice && (
            <div className="item-sheet__care-choice">
              <label className="item-sheet__care-check" htmlFor={choiceId}>
                <input
                  id={choiceId}
                  type="checkbox"
                  checked={gitoodoMerges}
                  aria-describedby={`${choiceId}-hint`}
                  onChange={(event) => {
                    setGitoodoMerges(event.target.checked);
                  }}
                  data-testid="repo-item-care-merge-choice"
                />
                <span>{t("pullCare.mergeChoice")}</span>
              </label>
              <p className="item-sheet__hint" id={`${choiceId}-hint`}>
                {t("pullCare.mergeChoiceHint")}
              </p>
            </div>
          )}
          {view.actions.length > 0 && (
            <div className="item-sheet__care-actions" data-care-actions={uid}>
              {view.actions.map((action) => (
                <Button
                  key={action}
                  variant={action === "handOver" ? "primary" : "secondary"}
                  busy={running !== null}
                  aria-busy={running === action}
                  onClick={() => {
                    act(action);
                  }}
                  data-testid={`repo-item-care-${action}`}
                >
                  {t(ACTION_KEY[action])}
                </Button>
              ))}
            </div>
          )}
          {failed !== null && (
            <ErrorBar
              message={t("pullCare.failed", { reason: errorText(failed.error) })}
              actionLabel={t("repoItems.retry")}
              onAction={() => {
                act(failed.action);
              }}
              testId="repo-item-care-act-error"
            />
          )}
          {view.rightsHint && (
            <p className="item-sheet__hint" data-testid="repo-item-care-rights">
              {t("pullCare.rightsHint")}
            </p>
          )}
          {view.actions.includes("handOver") && (
            <p className="item-sheet__hint" data-testid="repo-item-care-label-hint">
              {t("pullCare.labelHint", { label: load.care.care_label })}
            </p>
          )}
        </>
      )}
    </section>
  );
}
