import { useEffect, useRef, useState } from "react";
import { activityMetrics, getSettings, saveSettings, type ActivityReport } from "../../core/api";
import { track } from "../../core/usage";
import { formatDayMonth, formatSpan, t } from "../../i18n";
import { useRouter } from "../../state/router";
import { useSupport } from "../../state/support";
import { useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { weekStartDay } from "../../ui/weekStart";
import { focusWeek } from "../overview/weekFocus";
import { paymentLinksAllowed } from "../support/logic";
import { useSupportChannel } from "../support/useSupportChannel";
import {
  REVIEW_STORAGE_KEY,
  metricScope,
  readLastWeek,
  reviewDue,
  reviewPeriod,
  reviewSummary,
  reviewWeek,
  type ReviewSummary,
} from "./model";
import "../support/Support.css";
import "./WeeklyReview.css";

function loadWeek(): number | null {
  try {
    return readLastWeek(localStorage.getItem(REVIEW_STORAGE_KEY));
  } catch {
    return null;
  }
}

function storeWeek(week: number): void {
  try {
    localStorage.setItem(REVIEW_STORAGE_KEY, String(week));
  } catch {
    // Without storage the review may come again next session; nothing else depends on it.
  }
}

/** Pause between two asks while repositories are still being read, and the longest wait. */
const POLL_MS = 1_000;
const POLL_FOR_MS = 3 * 60_000;

/**
 * The activity of `days` once every repository is read: the overview's own source, so the card
 * counts what its weekly bars count (#1388). Asks again while reads are pending, as the overview
 * does; after the overview's wait it takes what is there.
 */
async function weekActivity(
  scope: Parameters<typeof activityMetrics>[0],
  days: readonly Date[],
  end: Date,
): Promise<ActivityReport> {
  const started = Date.now();
  for (;;) {
    const report = await activityMetrics(
      scope,
      days.map((d) => d.toISOString()),
      end.toISOString(),
      days[0]?.toISOString(),
    );
    if (report.progress.pending === 0 || Date.now() - started >= POLL_FOR_MS) return report;
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
}

interface Card {
  readonly summary: ReviewSummary;
  /** The week looked back on, its first and last day. */
  readonly start: Date;
  readonly last: Date;
  /** The review carries the support ask (already counted as one). */
  readonly ask: boolean;
}

/**
 * Weekly review (#707): once a week, a calm card above the list with the last full week
 * (answered questions, median answer time, merged pull requests, closed issues), computed on
 * the device from the overview's activity, so the overview's weekly bars show the same figures
 * for that week after the card is gone; the card links there (#1388). Dismissable, switchable off here or in the settings. It is the session's one
 * prompt: it waits when an ask already showed, and may carry the support ask itself under the
 * ask's unchanged limits (docs/support.md). Stays mounted for the whole session; `visible` only
 * hides it where it does not belong (settings), so an offered card is not lost on the way.
 */
export function WeeklyReview({ visible }: { readonly visible: boolean }) {
  const sync = useSync();
  const support = useSupport();
  const { openSupport, showTab } = useRouter();
  const channel = useSupportChannel();
  const [card, setCard] = useState<Card | null>(null);
  const [askShown, setAskShown] = useState(true);
  const [offFailed, setOffFailed] = useState(false);
  const started = useRef(false);
  const mounted = useRef(true);
  const scope = metricScope(sync.snapshots, sync.accounts.length);
  const offerReview = support.offerReview;

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  // Decided once per session, as soon as every account finished its first poll.
  useEffect(() => {
    if (started.current || !sync.loaded || scope === null) return;
    started.current = true;
    if (scope.length === 0) return;
    const now = new Date();
    void (async () => {
      try {
        const settings = await getSettings();
        // The setting, else the system region (en-US: Sunday), not the app language (#1679).
        const firstDay = weekStartDay(settings.first_weekday);
        const week = reviewWeek(now, firstDay);
        const due = reviewDue({
          enabled: settings.weekly_review ?? true,
          lastWeek: loadWeek(),
          week,
        });
        if (due === "start") storeWeek(week);
        if (due !== "due") return;
        const period = reviewPeriod(now, firstDay);
        const report = await weekActivity(scope, period.days, period.end);
        const summary = reviewSummary(report.days);
        if (summary === null) {
          // A quiet week has nothing to look back on; the next week tries again.
          storeWeek(week);
          return;
        }
        const offer = await offerReview();
        // Another prompt came first in this session: try again in a later session this week.
        if (offer === null) return;
        storeWeek(week);
        if (mounted.current) {
          setCard({
            summary,
            start: period.start,
            last: period.days.at(-1) ?? period.start,
            ask: offer.ask,
          });
          track({ type: "weekly_review", action: "shown" });
        }
      } catch {
        // Offline or no settings: the review simply waits for a later session.
      }
    })();
  }, [sync.loaded, scope, offerReview]);

  if (card === null || !visible) return null;
  const { summary } = card;
  const close = () => {
    setCard(null);
  };
  // The card unmounts with its focused button: hand focus to the board's page tabs first
  // (the current one, else the first), or the panel, instead of letting it fall to the body.
  const closeKeepingFocus = () => {
    const nav = document.querySelector('[data-testid="dashboard-pages"]');
    const target =
      nav?.querySelector<HTMLElement>('[aria-current="page"]') ??
      nav?.querySelector<HTMLElement>("button") ??
      document.querySelector<HTMLElement>('[data-testid="shell-panel"]');
    if (target !== null) {
      if (!target.hasAttribute("tabindex") && target.tagName !== "BUTTON") {
        target.setAttribute("tabindex", "-1");
      }
      target.focus();
    }
    close();
  };
  const dismiss = () => {
    track({ type: "weekly_review", action: "dismissed" });
    closeKeepingFocus();
  };
  // The figures stay in the overview's weekly bars (#1388): open that week there.
  const showInOverview = () => {
    track({ type: "weekly_review", action: "dismissed" });
    focusWeek(card.start);
    showTab("home");
    close();
  };
  const switchOff = () => {
    setOffFailed(false);
    getSettings()
      .then((settings) => saveSettings({ ...settings, weekly_review: false }))
      .then(
        () => {
          track({ type: "weekly_review", action: "switched_off" });
          closeKeepingFocus();
        },
        () => {
          setOffFailed(true);
        },
      );
  };
  const showAsk = card.ask && askShown && channel !== null;
  const money = channel !== null && paymentLinksAllowed(channel);

  return (
    <section className="review" aria-labelledby="review-title" data-testid="weekly-review">
      <div className="review__head">
        <h2 className="review__title" id="review-title">
          {t("review.title")}
        </h2>
        <p className="review__intro" data-testid="weekly-review-period">
          {t("review.intro", { from: formatDayMonth(card.start), to: formatDayMonth(card.last) })}
        </p>
      </div>
      <dl className="review__numbers">
        <div className="review__number">
          <dt>{t("review.answered")}</dt>
          <dd data-testid="weekly-review-answered">{summary.answered}</dd>
        </div>
        <div className="review__number">
          <dt>{t("review.answerTime")}</dt>
          <dd data-testid="weekly-review-answer-time">
            {summary.medianAnswerSecs === null
              ? t("review.none")
              : formatSpan(summary.medianAnswerSecs)}
          </dd>
        </div>
        <div className="review__number">
          <dt>{t("review.merged")}</dt>
          <dd data-testid="weekly-review-merged">{summary.mergedPulls}</dd>
        </div>
        <div className="review__number">
          <dt>{t("review.closed")}</dt>
          <dd data-testid="weekly-review-closed">{summary.closedIssues}</dd>
        </div>
      </dl>
      {showAsk && (
        <div className="review__ask" data-testid="weekly-review-ask">
          <span className="support-ask__heart" aria-hidden="true">
            <Icon name="heart" />
          </span>
          <div className="support-ask__body">
            <p className="support-ask__text">
              {t(money ? "review.askText" : "review.askTextFree")}
            </p>
            <div className="support-ask__actions">
              <Button
                variant="secondary"
                onClick={() => {
                  close();
                  openSupport();
                }}
                data-testid="weekly-review-ask-open"
              >
                {t("support.askOpen")}
              </Button>
              <Button
                variant="secondary"
                onClick={() => {
                  setAskShown(false);
                  support.later();
                }}
                data-testid="weekly-review-ask-later"
              >
                {t("support.askLater")}
              </Button>
              <button
                type="button"
                className="support-ask__never"
                onClick={() => {
                  setAskShown(false);
                  support.never();
                }}
                data-testid="weekly-review-ask-never"
              >
                {t("support.askNever")}
              </button>
            </div>
          </div>
        </div>
      )}
      {offFailed && (
        <p className="review__note" role="alert" data-testid="weekly-review-off-failed">
          {t("review.switchOffFailed")}
        </p>
      )}
      <div className="review__actions">
        <Button variant="primary" onClick={dismiss} data-testid="weekly-review-close">
          {t("review.close")}
        </Button>
        <Button variant="secondary" onClick={showInOverview} data-testid="weekly-review-overview">
          {t("review.inOverview")}
        </Button>
        <button
          type="button"
          className="support-ask__never"
          onClick={switchOff}
          data-testid="weekly-review-off"
        >
          {t("review.switchOff")}
        </button>
      </div>
    </section>
  );
}
