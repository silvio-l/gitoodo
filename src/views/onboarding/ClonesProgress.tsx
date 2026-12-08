// Background clones (#755): the overall share weighted by repo size and one row per repo, each
// cancellable. The clones keep running when the step is left; this only shows them.

import { useEffect, useState } from "react";
import { clonesCancel, clonesStatus, type CloneJob, type ClonesStatus } from "../../core/api";
import { formatPercent, t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import "./Copies.css";

/** How often the status is read while a clone runs. */
const POLL_MS = 700;

const STATE_TEXT: Record<Exclude<CloneJob["state"], "running">, MessageKey> = {
  queued: "copies.clonesQueued",
  done: "copies.clonesDone",
  failed: "copies.clonesFailed",
  cancelled: "copies.clonesCancelled",
};

const ROW_STATE: Record<CloneJob["state"], string> = {
  queued: "waiting",
  running: "working",
  done: "done",
  failed: "failed",
  cancelled: "skipped",
};

/** `revision` changes whenever clones were queued, so a finished list starts polling again. */
export function ClonesProgress({ revision }: { readonly revision: number }) {
  const [status, setStatus] = useState<ClonesStatus | null>(null);

  useEffect(() => {
    let live = true;
    let timer = 0;
    const read = () => {
      clonesStatus().then(
        (next) => {
          if (!live) return;
          setStatus(next);
          if (next.active) timer = window.setTimeout(read, POLL_MS);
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
  }, [revision]);

  if (status === null || status.jobs.length === 0) return null;
  const cancel = (job?: CloneJob) => {
    clonesCancel(job?.account, job?.repo).then(setStatus, () => undefined);
  };
  const total = t("copies.clonesTotal", { percent: formatPercent(status.percent) });
  return (
    <div className="clones" data-testid="onboarding-clones">
      <div className="onboarding__setup-meter">
        <div className="onboarding__setup-meter-head">
          <span className="wizard-label">{t("copies.clonesTitle")}</span>
          <span
            className="onboarding__setup-percent"
            role="status"
            data-testid="onboarding-clones-total"
          >
            {total}
          </span>
        </div>
        <div
          className="onboarding__progress"
          role="progressbar"
          aria-label={t("copies.clonesTitle")}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={status.percent}
          aria-valuetext={total}
        >
          <span
            className="onboarding__progress-bar"
            style={{ inlineSize: `${String(status.percent)}%` }}
          />
        </div>
      </div>
      <ul
        className="onboarding__setup-list onboarding__setup-repos"
        data-testid="onboarding-clones-list"
      >
        {status.jobs.map((job) => {
          const open = job.state === "queued" || job.state === "running";
          const state = ROW_STATE[job.state];
          return (
            <li
              key={`${job.account}/${job.repo}`}
              className={`onboarding__setup-row onboarding__setup-row--${state} clones__row`}
              data-state={job.state}
              data-testid="onboarding-clones-row"
            >
              <span className="onboarding__setup-mark" aria-hidden="true">
                {job.state === "done" ? <Icon name="check" /> : job.state === "failed" ? "!" : null}
              </span>
              <span className="onboarding__setup-name" title={job.error ?? job.repo}>
                {job.repo}
              </span>
              <span className="settings-switch__hint clones__state">
                {job.state === "running" ? formatPercent(job.percent) : t(STATE_TEXT[job.state])}
              </span>
              {open && (
                <button
                  type="button"
                  className="icon-button"
                  aria-label={t("copies.clonesCancelLabel", { repo: job.repo })}
                  title={t("copies.clonesCancelLabel", { repo: job.repo })}
                  onClick={() => {
                    cancel(job);
                  }}
                  data-testid="onboarding-clones-cancel"
                >
                  <Icon name="close" />
                </button>
              )}
              {job.state === "running" && (
                <span className="onboarding__progress" aria-hidden="true">
                  <span
                    className="onboarding__progress-bar"
                    style={{ inlineSize: `${String(job.percent)}%` }}
                  />
                </span>
              )}
            </li>
          );
        })}
      </ul>
      {status.active && (
        <div className="clones__actions">
          <p className="settings-switch__hint">{t("copies.clonesHint")}</p>
          <Button
            variant="secondary"
            onClick={() => {
              cancel();
            }}
            data-testid="onboarding-clones-cancel-all"
          >
            {t("copies.clonesCancelAll")}
          </Button>
        </div>
      )}
    </div>
  );
}
