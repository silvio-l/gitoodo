// Throughput and habit in one compact block (#736, #485): weekly bars of the last twelve weeks
// (issues closed, PRs merged, questions answered) and below them the daily heat map of the last
// year, both where they fit and switchable where not; the answer time and the answer streak as
// small facts. Arrow keys walk the weeks or days, a live line reads the picked one, every day of
// the map carries its date and numbers, and a hidden table carries every week for screen readers.

import {
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
} from "react";
import { HelpTip } from "../../ui/HelpTip";
import type { DayActivity } from "../../core/api";
import {
  formatCount,
  formatDayMonth,
  formatMonth,
  formatSpan,
  formatWeekdayDate,
  t,
  tp,
} from "../../i18n";
import {
  ACTIVITY_WEEKS,
  activityStatus,
  shownStreak,
  barPercent,
  dayTotal,
  heatLevel,
  heatMax,
  monthMarks,
  weekTotals,
  type ActivityLoad,
  type WeekTotals,
} from "./dashboardModel";
import { takeWeekFocus, useWeekFocus } from "./weekFocus";

type View = "weeks" | "days";

interface Selection {
  readonly view: View;
  readonly index: number;
}

type Counts = Pick<DayActivity, "closedIssues" | "mergedPulls" | "answered">;

const NONE: Counts = { closedIssues: 0, mergedPulls: 0, answered: 0 };

/** Moves `index` by an arrow key within `count` items; the visual order flips in RTL. */
function step(event: KeyboardEvent, index: number, count: number, rows = 1): number | null {
  const rtl = document.documentElement.dir === "rtl";
  const forward = rtl ? "ArrowLeft" : "ArrowRight";
  const back = rtl ? "ArrowRight" : "ArrowLeft";
  let next: number;
  switch (event.key) {
    case forward:
      next = index + rows;
      break;
    case back:
      next = index - rows;
      break;
    case "ArrowDown":
      next = index + 1;
      break;
    case "ArrowUp":
      next = index - 1;
      break;
    case "Home":
      next = 0;
      break;
    case "End":
      next = count - 1;
      break;
    default:
      return null;
  }
  event.preventDefault();
  return Math.min(count - 1, Math.max(0, next));
}

function readout(when: string, day: Counts) {
  return t("kpi.readout", {
    when,
    closed: day.closedIssues,
    merged: day.mergedPulls,
    answered: day.answered,
  });
}

function weekName(weeks: readonly WeekTotals[], index: number): string {
  const week = weeks[index];
  if (week === undefined) return "";
  return index === weeks.length - 1
    ? t("kpi.thisWeek")
    : t("kpi.weekOf", { date: formatDayMonth(week.start) });
}

/** A day of the heat map: with the year, as the map reaches back into the last one. */
function dayName(days: readonly Date[], index: number): string {
  const day = days[index];
  if (day === undefined) return "";
  return index === days.length - 1 ? t("kpi.today") : formatWeekdayDate(day);
}

export function ActivityPanel({
  days,
  load,
  yearDays,
  year,
  onRetry,
  liveLeftWaiting,
}: {
  /** The bars' twelve weeks of days; `load` holds their numbers. */
  readonly days: readonly Date[];
  readonly load: ActivityLoad;
  /** The heat map's year of days; `year` holds their numbers once `load` is ready. */
  readonly yearDays: readonly Date[];
  readonly year: readonly DayActivity[] | null;
  readonly onRetry: () => void;
  /** Questions waiting longer than a day right now, from the live list; settles today. */
  readonly liveLeftWaiting: number;
}) {
  const uid = useId();
  const [view, setView] = useState<View>("weeks");
  const [pick, setPick] = useState<Selection | null>(null);

  const data = load.state === "ready" ? load.data : null;
  const status = load.state === "ready" ? activityStatus(load.progress) : null;
  const weeks = useMemo(() => (data === null ? [] : weekTotals(days, data.days)), [days, data]);
  const streak = useMemo(
    () => (data === null ? null : shownStreak(data, liveLeftWaiting)),
    [data, liveLeftWaiting],
  );

  // The weekly review card asked for its week (#1388): pick it once the weeks are there, so the
  // card's figures read in the legend, then take the request and bring the panel into view.
  const focus = useWeekFocus();
  const section = useRef<HTMLElement>(null);
  const [applied, setApplied] = useState<number | null>(null);
  if (focus === null && applied !== null) setApplied(null);
  if (focus !== null && focus !== applied && weeks.length > 0) {
    setApplied(focus);
    const index = weeks.findIndex((w) => w.start.getTime() === focus);
    if (index >= 0) {
      setView("weeks");
      setPick({ view: "weeks", index });
    }
  }
  useEffect(() => {
    if (applied === null) return;
    takeWeekFocus();
    section.current?.scrollIntoView({ block: "nearest" });
  }, [applied]);

  // Nothing done in the whole year: one calm line, no charts and no view switch.
  const empty = (year ?? []).every((d) => dayTotal(d) === 0);
  const titleId = `${uid}-title`;
  const readoutId = `${uid}-readout`;
  const switchView = (next: View) => {
    setView(next);
    setPick(null);
  };

  let body;
  if (load.state === "loading") {
    const progress = load.progress;
    body = (
      <p className="activity__note" role="status" data-testid="overview-activity-loading">
        {progress === undefined || progress.repos < 2
          ? t("kpi.activityLoading")
          : t("kpi.activityProgress", {
              done: formatCount(progress.repos - progress.pending),
              total: formatCount(progress.repos),
            })}
      </p>
    );
  } else if (load.state === "error") {
    body = (
      <p className="activity__note" role="alert" data-testid="overview-activity-error">
        {t("kpi.activityError")}{" "}
        <button
          type="button"
          className="activity__retry"
          onClick={onRetry}
          data-testid="overview-activity-retry"
        >
          {t("kpi.activityRetry")}
        </button>
      </p>
    );
  } else if (load.state === "none") {
    body = (
      <p className="activity__note" data-testid="overview-activity-none">
        {t("kpi.activityNone")}
      </p>
    );
  } else if (empty) {
    body = (
      <p className="activity__note" data-testid="overview-activity-empty">
        {t("kpi.activityEmpty")}
      </p>
    );
  } else {
    const dayList = year ?? [];
    const current: Selection = pick ?? {
      view,
      index: (view === "weeks" ? weeks.length : yearDays.length) - 1,
    };
    const when =
      current.view === "weeks" ? weekName(weeks, current.index) : dayName(yearDays, current.index);
    const shown: Counts =
      (current.view === "weeks" ? weeks[current.index] : dayList[current.index]) ?? NONE;
    // A week's own answer time (#1388): what the weekly review showed for it, read again here.
    const weekTime =
      current.view === "weeks" ? (weeks[current.index]?.medianAnswerSecs ?? null) : null;
    body = (
      <>
        <div className="activity__charts" data-view={view}>
          <WeekBars
            weeks={weeks}
            selected={pick?.view === "weeks" ? pick.index : null}
            onPick={(index) => {
              setPick({ view: "weeks", index });
            }}
            describedBy={readoutId}
          />
          {/* The readout doubles as the bars' legend: each series with its colour and the picked
              count, right under the bars so it does not read as the heat map's (#2338). */}
          <p
            className="activity__readout"
            id={readoutId}
            aria-live="polite"
            data-testid="overview-activity-readout"
          >
            <span className="visually-hidden">{readout(when, shown)}</span>
            {weekTime !== null && (
              <span className="visually-hidden">
                {" "}
                {t("kpi.readoutAnswerTime", { span: formatSpan(weekTime) })}
              </span>
            )}
            <span className="activity__legend" aria-hidden="true">
              <span className="activity__when">{when}</span>
              <span data-series="closed">
                {t("kpi.legendClosed")} <b>{formatCount(shown.closedIssues)}</b>
              </span>
              <span data-series="merged">
                {t("kpi.legendMerged")} <b>{formatCount(shown.mergedPulls)}</b>
              </span>
              <span data-series="answered">
                {t("kpi.legendAnswered")} <b>{formatCount(shown.answered)}</b>
              </span>
              {weekTime !== null && (
                <span className="activity__time" data-testid="overview-activity-week-time">
                  {t("kpi.answerTime")} <b>{formatSpan(weekTime)}</b>
                </span>
              )}
            </span>
          </p>
          <HeatMap
            days={yearDays}
            activity={dayList}
            view={view}
            selected={pick?.view === "days" ? pick.index : null}
            onPick={(index) => {
              setPick({ view: "days", index });
            }}
            describedBy={readoutId}
          />
        </div>
        <ActivityTable weeks={weeks} />
      </>
    );
  }

  return (
    <section
      ref={section}
      className="activity"
      aria-labelledby={titleId}
      data-testid="overview-activity"
    >
      <div className="activity__head">
        <h2 className="overview__section-title" id={titleId}>
          {t("kpi.activity")}
          <span className="overview__count">{tp("kpi.weeks", ACTIVITY_WEEKS)}</span>
        </h2>
        <dl className="activity__facts">
          <div>
            <dt>
              {t("kpi.answerTime")}
              <HelpTip
                text={t("kpi.answerTimeHint", { weeks: ACTIVITY_WEEKS })}
                label={t("kpi.answerTime")}
                testId="overview-help-answer-time"
              />
            </dt>
            <dd data-testid="overview-answer-time">
              {data === null
                ? "–"
                : data.medianAnswerSecs === null || data.answered === 0
                  ? t("kpi.answerTimeNone")
                  : formatSpan(data.medianAnswerSecs)}
            </dd>
          </div>
          {/* Only while there is one: a pause is not a failure. */}
          {streak !== null && streak.days > 0 && (
            <div>
              <dt>
                {t("kpi.streak")}
                <HelpTip
                  text={t("kpi.streakHint")}
                  label={t("kpi.streak")}
                  testId="overview-help-streak"
                />
              </dt>
              <dd data-testid="overview-streak">
                {streak.capped
                  ? tp("kpi.streakAtLeast", streak.days)
                  : tp("kpi.streakDays", streak.days)}
              </dd>
            </div>
          )}
        </dl>
        {status !== null && (
          <p className="activity__status" role="status" data-testid="overview-activity-status">
            {status.updating !== null && (
              <span>
                {t("kpi.activityUpdating", {
                  done: formatCount(status.updating.done),
                  total: formatCount(status.updating.total),
                })}
              </span>
            )}
            {status.failed.length > 0 && (
              <span title={status.failed.join(", ")} data-testid="overview-activity-failed">
                {tp("kpi.activityFailed", status.failed.length)}
              </span>
            )}
          </p>
        )}
        {data !== null && !empty && (
          <div className="activity__switch" role="group" aria-label={t("kpi.view")}>
            {(["weeks", "days"] as const).map((v) => (
              <button
                key={v}
                type="button"
                aria-pressed={view === v}
                onClick={() => {
                  switchView(v);
                }}
                data-testid={`overview-activity-${v}`}
              >
                {t(v === "weeks" ? "kpi.viewWeeks" : "kpi.viewDays")}
              </button>
            ))}
          </div>
        )}
      </div>
      {body}
    </section>
  );
}

function WeekBars({
  weeks,
  selected,
  onPick,
  describedBy,
}: {
  readonly weeks: readonly WeekTotals[];
  readonly selected: number | null;
  readonly onPick: (index: number) => void;
  readonly describedBy: string;
}) {
  const max = Math.max(0, ...weeks.map((w) => w.total));
  const shown = selected ?? weeks.length - 1;
  return (
    <div
      className="activity__weeks"
      role="group"
      tabIndex={0}
      aria-label={t("kpi.weeksChart")}
      aria-describedby={describedBy}
      onKeyDown={(event) => {
        const next = step(event, shown, weeks.length);
        if (next !== null) onPick(next);
      }}
      onFocus={() => {
        onPick(shown);
      }}
      data-testid="overview-activity-weeks-chart"
    >
      {weeks.map((week, i) => (
        <div
          key={week.start.getTime()}
          className="activity__week"
          data-selected={selected === i ? "" : undefined}
          data-running={i === weeks.length - 1 ? "" : undefined}
          onPointerEnter={() => {
            onPick(i);
          }}
          aria-hidden="true"
        >
          <span
            className="activity__stack"
            style={{ blockSize: `${String(barPercent(week.total, max))}%` }}
          >
            {week.answered > 0 && (
              <span data-series="answered" style={{ flexGrow: week.answered }} />
            )}
            {week.mergedPulls > 0 && (
              <span data-series="merged" style={{ flexGrow: week.mergedPulls }} />
            )}
            {week.closedIssues > 0 && (
              <span data-series="closed" style={{ flexGrow: week.closedIssues }} />
            )}
          </span>
        </div>
      ))}
    </div>
  );
}

function HeatMap({
  days,
  activity,
  view,
  selected,
  onPick,
  describedBy,
}: {
  readonly days: readonly Date[];
  readonly activity: readonly DayActivity[];
  /** The narrow layout's picked chart: the map scrolls to today again once it is shown. */
  readonly view: View;
  readonly selected: number | null;
  readonly onPick: (index: number) => void;
  readonly describedBy: string;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const totals = activity.map(dayTotal);
  const max = heatMax(totals);
  const shown = selected ?? days.length - 1;
  // The running week's days after today stay empty cells, so the weeks line up.
  const columns = Math.ceil(days.length / 7);
  const cells = columns * 7;
  const months = useMemo(() => monthMarks(days), [days]);

  // A narrow window scrolls the year: it opens on the latest weeks (the inline end, in RTL too).
  useEffect(() => {
    const el = scroller.current;
    if (el === null) return;
    const rtl = getComputedStyle(el).direction === "rtl";
    el.scrollLeft = rtl ? -el.scrollWidth : el.scrollWidth;
  }, [columns, view]);

  /** Keeps the day picked by keyboard in view of the scrolled year. */
  const reveal = (index: number) => {
    const cell = scroller.current?.querySelector<HTMLElement>(`[data-day="${String(index)}"]`);
    cell?.scrollIntoView({ block: "nearest", inline: "nearest" });
  };

  return (
    <div className="activity__heat-wrap" style={{ "--weeks": String(columns) } as CSSProperties}>
      <span className="activity__heat-title">{t("kpi.heatTitle")}</span>
      <div className="activity__heat-scroll" ref={scroller}>
        <div className="activity__heat-year">
          <div className="activity__months" aria-hidden="true">
            {months.map((mark) => (
              <span key={mark.column} style={{ gridColumnStart: mark.column + 1 }}>
                {formatMonth(mark.month)}
              </span>
            ))}
          </div>
          <div
            className="activity__heat"
            role="group"
            tabIndex={0}
            aria-label={t("kpi.daysChart")}
            aria-describedby={describedBy}
            onKeyDown={(event) => {
              const next = step(event, shown, days.length, 7);
              if (next === null) return;
              onPick(next);
              reveal(next);
            }}
            onFocus={() => {
              onPick(shown);
            }}
            data-testid="overview-heatmap"
          >
            {Array.from({ length: cells }, (_, i) => {
              const day = days[i];
              if (day === undefined)
                return <span key={`f${String(i)}`} className="activity__cell" data-future="" />;
              const total = totals[i] ?? 0;
              return (
                <span
                  key={day.getTime()}
                  className="activity__cell"
                  data-day={i}
                  data-level={heatLevel(total, max)}
                  data-selected={selected === i ? "" : undefined}
                  role="img"
                  aria-label={readout(dayName(days, i), activity[i] ?? NONE)}
                  onPointerEnter={() => {
                    onPick(i);
                  }}
                />
              );
            })}
          </div>
        </div>
      </div>
      {/* The scale under the map it explains, apart from the bars' legend above (#2338). */}
      <span className="activity__scale" aria-hidden="true">
        <span>{t("kpi.less")}</span>
        {[0, 1, 2, 3, 4].map((level) => (
          <span key={level} className="activity__cell" data-level={level} />
        ))}
        <span>{t("kpi.more")}</span>
      </span>
    </div>
  );
}

/** Every week's numbers for screen readers; the charts themselves are pictures of this table. */
function ActivityTable({ weeks }: { readonly weeks: readonly WeekTotals[] }) {
  return (
    // A table ignores the 1px box of .visually-hidden; its wrapper clips it.
    <div className="visually-hidden">
      <table data-testid="overview-activity-table">
        <caption>{t("kpi.weeksChart")}</caption>
        <thead>
          <tr>
            <th scope="col">{t("kpi.viewWeeks")}</th>
            <th scope="col">{t("kpi.legendClosed")}</th>
            <th scope="col">{t("kpi.legendMerged")}</th>
            <th scope="col">{t("kpi.legendAnswered")}</th>
            <th scope="col">{t("kpi.answerTime")}</th>
          </tr>
        </thead>
        <tbody>
          {weeks.map((week, i) => (
            <tr key={week.start.getTime()}>
              <th scope="row">{weekName(weeks, i)}</th>
              <td>{formatCount(week.closedIssues)}</td>
              <td>{formatCount(week.mergedPulls)}</td>
              <td>{formatCount(week.answered)}</td>
              <td>{week.medianAnswerSecs === null ? "–" : formatSpan(week.medianAnswerSecs)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
