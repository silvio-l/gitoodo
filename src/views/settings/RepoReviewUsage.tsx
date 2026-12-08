// What the repository's pull request review used (#2386): the last 30 days summed, the recent
// runs one by one, and the open pull requests it knows with "Review again" for the current state
// (once per state; the dispatcher starts it at its next look). Costs show only where the agent
// reported them; without one it says "cost unknown", never an estimate.

import { useEffect, useState } from "react";
import {
  repoPrReviewRerun,
  repoPrReviewUsage,
  type PrReviewOpen,
  type PrReviewOverview,
  type PrReviewSpent,
  type PrReviewUsage,
} from "../../core/api";
import { formatCount, formatEarlier, formatSeconds, formatUsd, t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";

/** The comment that starts the review again, as `pr_review::rerun::COMMAND` in the core. */
const COMMAND = "/gitoodo review";

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly overview: PrReviewOverview; readonly now: number };

/** The cost of one run: only when every call reported one. */
function runCost(spent: PrReviewSpent): string {
  const cost = spent.cost_usd;
  if ((spent.uncosted ?? 0) > 0 || cost === undefined || cost === null || spent.calls === 0)
    return t("prReview.costUnknown");
  return t("prReview.cost", { cost: formatUsd(cost) });
}

/** The cost of several runs: whole, partial (said so) or unknown. */
function totalCost(spent: PrReviewSpent, uncostedReviews: number): string {
  const cost = spent.cost_usd;
  if (cost === undefined || cost === null) return t("prReview.costUnknown");
  if (uncostedReviews > 0)
    return t("prReview.costPartial", { cost: formatUsd(cost), count: uncostedReviews });
  return t("prReview.cost", { cost: formatUsd(cost) });
}

function tokens(spent: PrReviewSpent): string {
  return formatCount(spent.input + spent.output);
}

function runLine(usage: PrReviewUsage, pull: number, now: number): string {
  const line = t("prReview.recentRow", {
    pull,
    when: formatEarlier(usage.at * 1000, now),
    duration: formatSeconds(usage.secs * 1000),
    tokens: tokens(usage.spent),
    cost: runCost(usage.spent),
  });
  const marks = [
    ...(usage.forced === true ? [t("prReview.recentForced")] : []),
    ...(usage.failed === true ? [t("prReview.recentFailed")] : []),
  ];
  return marks.length === 0 ? line : `${line} · ${marks.join(" · ")}`;
}

export function RepoReviewUsage({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [round, setRound] = useState(0);
  const [asking, setAsking] = useState<number | null>(null);
  const [askFailed, setAskFailed] = useState(false);
  useEffect(() => {
    let live = true;
    repoPrReviewUsage(account, repo).then(
      (overview) => {
        if (live) setLoaded({ state: "ready", overview, now: Date.now() });
      },
      () => {
        if (live) setLoaded({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  if (loaded.state === "loading") return null;
  if (loaded.state === "failed")
    return (
      <ErrorBar
        message={t("prReview.usageFailedLoad")}
        actionLabel={t("settings.retry")}
        onAction={() => {
          setLoaded({ state: "loading" });
          setRound((n) => n + 1);
        }}
        testId={`${testId}-load-error`}
      />
    );

  const { totals, open } = loaded.overview;
  const now = loaded.now;
  const ask = (pull: number) => {
    setAsking(pull);
    setAskFailed(false);
    repoPrReviewRerun(account, repo, pull).then(
      (overview) => {
        setAsking(null);
        setLoaded({ state: "ready", overview, now: Date.now() });
      },
      () => {
        setAsking(null);
        setAskFailed(true);
        setRound((n) => n + 1);
      },
    );
  };
  return (
    <>
      <div className="settings-step__agent" data-testid={testId}>
        <p className="settings-status">{t("prReview.usageHeading")}</p>
        {totals.reviews === 0 ? (
          <p className="settings-step__note" data-testid={`${testId}-none`}>
            {t("prReview.usageNone")}
          </p>
        ) : (
          <>
            <p className="settings-step__note" data-testid={`${testId}-totals`}>
              {t("prReview.usageTotals", {
                reviews: formatCount(totals.reviews),
                tokens: tokens(totals.spent),
                input: formatCount(totals.spent.input),
                output: formatCount(totals.spent.output),
                cost: totalCost(totals.spent, totals.uncosted_reviews),
              })}
            </p>
            {totals.failed > 0 && (
              <p className="settings-step__note">
                {t("prReview.usageFailed", { count: formatCount(totals.failed) })}
              </p>
            )}
            <p className="settings-status">{t("prReview.recentHeading")}</p>
            <ul className="repo-review-usage__list" data-testid={`${testId}-recent`}>
              {totals.recent.map((run) => (
                <li key={`${run.key}-${String(run.at)}`} className="settings-step__note">
                  {runLine(run, run.pull, now)}
                </li>
              ))}
            </ul>
          </>
        )}
        <p className="settings-switch__hint">{t("prReview.costNote")}</p>
      </div>
      {open.length > 0 && (
        <div className="settings-step__agent" data-testid={`${testId}-open`}>
          <p className="settings-status">{t("prReview.openHeading")}</p>
          <p className="settings-step__note">{t("prReview.openHint", { command: COMMAND })}</p>
          <ul className="repo-review-usage__list">
            {open.map((pr) => (
              <OpenRow
                key={pr.pull}
                pr={pr}
                busy={asking === pr.pull}
                onAsk={() => {
                  ask(pr.pull);
                }}
                testId={`${testId}-open-${String(pr.pull)}`}
              />
            ))}
          </ul>
          {askFailed && (
            <p className="settings-step__note" role="alert" data-testid={`${testId}-rerun-failed`}>
              {t("prReview.rerunFailed")}
            </p>
          )}
        </div>
      )}
    </>
  );
}

function OpenRow({
  pr,
  busy,
  onAsk,
  testId,
}: {
  readonly pr: PrReviewOpen;
  readonly busy: boolean;
  readonly onAsk: () => void;
  readonly testId: string;
}) {
  const state =
    pr.rerun === "wanted" || pr.rerun === "pending"
      ? t("prReview.rerunWanted")
      : pr.rerun === "used"
        ? t("prReview.rerunUsed")
        : null;
  return (
    <li className="repo-review-usage__open" data-testid={testId}>
      <div className="repo-review-usage__text">
        <span className="settings-step__note">
          {t("prReview.openRow", { pull: pr.pull, head: pr.head.slice(0, 10) })}
        </span>
        {pr.last !== null && (
          <span className="settings-switch__hint">
            {t("prReview.openLast", {
              duration: formatSeconds(pr.last.secs * 1000),
              tokens: tokens(pr.last.spent),
              cost: runCost(pr.last.spent),
            })}
          </span>
        )}
        {state !== null && (
          <span className="settings-switch__hint" data-testid={`${testId}-state`}>
            {state}
          </span>
        )}
      </div>
      {pr.rerun === "none" && (
        <Button variant="secondary" busy={busy} onClick={onAsk} data-testid={`${testId}-rerun`}>
          {t("prReview.rerun")}
        </Button>
      )}
    </li>
  );
}
