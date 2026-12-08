// Every agent's usage per week in one compact table (#484, #1679, #1713, #2411): one row per
// participating agent, one column per calendar week (from the chosen first weekday), oldest
// to running left to right like the activity charts above. Each cell shows the highest weekly
// percent the dispatcher recorded for the subscription window assigned to that calendar week
// (`usageHistory.ts`), with a slim bar below it; a week without a record shows a quiet dash
// (accessible as "no data"), never zero. Each agent row names the running subscription window's
// reset time, and every cell's tooltip and screen-reader text carry its full calendar range and
// subscription window end.

import { useEffect, useId, useRef } from "react";
import { AGENT_NAME } from "../../core/aiModels";
import { formatDayMonth, formatPercent, formatWeekdayDayTime, t, tp } from "../../i18n";
import { AgentIcon } from "../../ui/AgentIcon";
import { HelpTip } from "../../ui/HelpTip";
import type { AgentUsageWeeks, UsageWeek } from "./usageHistory";

function rangeOf(week: UsageWeek): string {
  // The calendar week's first and last day (the day before the next week's start).
  const last = new Date(week.end);
  last.setDate(last.getDate() - 1);
  return `${formatDayMonth(new Date(week.start))} – ${formatDayMonth(last)}`;
}

function windowOf(window: UsageWeek["window"]): string | null {
  if (window === null) return null;
  const end = formatWeekdayDayTime(window.reset);
  return t(window.running ? "kpi.usageWeeksWindowRunning" : "kpi.usageWeeksWindow", { end });
}

export function UsageWeeks({ agents }: { readonly agents: readonly AgentUsageWeeks[] }) {
  const id = useId();
  const scroller = useRef<HTMLDivElement>(null);
  const calendar = agents[0]?.weeks ?? [];
  const hasData = agents.some((a) =>
    a.weeks.some((w) => w.peak !== null || (w.runs ?? null) !== null),
  );

  // A narrow window scrolls the table horizontally: open on the latest weeks (inline end, in RTL
  // too), matching the activity heat map above.
  useEffect(() => {
    const el = scroller.current;
    if (el === null) return;
    const rtl = getComputedStyle(el).direction === "rtl";
    el.scrollLeft = rtl ? -el.scrollWidth : el.scrollWidth;
  }, [calendar.length, hasData]);

  if (agents.length === 0) return null;

  return (
    <section
      className="overview__section"
      aria-labelledby={`${id}-title`}
      data-testid="overview-usage-weeks"
    >
      <h2 className="overview__section-title" id={`${id}-title`}>
        {t("kpi.usageWeeks")}
        <span className="overview__count">{tp("kpi.weeks", calendar.length)}</span>
        <HelpTip
          text={t("kpi.usageWeeksHint")}
          label={t("kpi.usageWeeks")}
          testId="overview-help-usage-weeks"
        />
      </h2>
      {!hasData && (
        <p className="usage-weeks__note" data-testid="overview-usage-weeks-none">
          {t("kpi.usageWeeksNone")}
        </p>
      )}
      <div className="usage-weeks__scroll" ref={scroller}>
        <table
          className="usage-weeks"
          aria-labelledby={`${id}-title`}
          data-testid="overview-usage-weeks-table"
        >
          <thead>
            <tr>
              <th scope="col" className="usage-weeks__corner">
                <span className="visually-hidden">{t("kpi.usageWeeksAgent")}</span>
              </th>
              {calendar.map((week) => {
                const range = rangeOf(week);
                return (
                  <th
                    key={week.start}
                    scope="col"
                    className="usage-weeks__col"
                    data-current={week.current || undefined}
                    title={range}
                  >
                    <span className="usage-weeks__col-head">
                      <span className="usage-weeks__col-date">
                        {formatDayMonth(new Date(week.start))}
                      </span>
                      {week.current && (
                        <span className="usage-weeks__now">· {t("kpi.usageWeeksNow")}</span>
                      )}
                    </span>
                    <span className="visually-hidden"> ({range})</span>
                  </th>
                );
              })}
            </tr>
          </thead>
          <tbody>
            {agents.map(({ agent: kind, weeks, unit }) => {
              const name = AGENT_NAME[kind];
              const isRuns = unit === "runs";
              const hasRuns = isRuns && weeks.some((w) => (w.runs ?? 0) > 0);
              const maxRuns = isRuns ? Math.max(1, ...weeks.map((w) => w.runs ?? 0)) : 100;
              const running = weeks.find((w) => w.current)?.window ?? null;
              const runningLabel = windowOf(running);
              return (
                <tr
                  key={kind}
                  className="usage-weeks__row"
                  data-agent={kind}
                  data-testid="overview-usage-agent"
                >
                  <th scope="row" className="usage-weeks__agent">
                    <span className="usage-weeks__agent-name">
                      <AgentIcon agent={kind} model={null} decorative />
                      <span>{name}</span>
                    </span>
                    {running !== null ? (
                      <span
                        className="usage-weeks__window"
                        title={runningLabel ?? undefined}
                        data-testid="overview-usage-week-window"
                      >
                        {t("kpi.forecastReset", {
                          when: formatWeekdayDayTime(running.reset),
                        })}
                      </span>
                    ) : hasRuns ? (
                      <span className="usage-weeks__window" data-testid="overview-usage-week-local">
                        {t("kpi.usageWeeksLocal")}
                      </span>
                    ) : weeks.every((w) => w.peak === null) ? (
                      <span className="usage-weeks__window">{t("kpi.usageWeeksUnmetered")}</span>
                    ) : null}
                  </th>
                  {weeks.map((week) => {
                    const range = rangeOf(week);
                    const windowLabel = windowOf(week.window);
                    const empty = isRuns ? (week.runs ?? null) === null : week.peak === null;
                    const value = empty
                      ? t("kpi.usageWeeksNoData")
                      : isRuns
                        ? tp("kpi.usageWeeksRuns", week.runs ?? 0)
                        : formatPercent(week.peak ?? 0);
                    const fillPercent = empty
                      ? 0
                      : isRuns
                        ? Math.min(100, Math.max(4, Math.round(((week.runs ?? 0) / maxRuns) * 100)))
                        : Math.min(100, Math.max(0, week.peak ?? 0));
                    const tip = `${[name, range, windowLabel].filter((p) => p !== null).join(" · ")}: ${value}`;
                    return (
                      <td
                        key={week.start}
                        className="usage-weeks__cell"
                        data-current={week.current || undefined}
                        data-empty={empty || undefined}
                        data-testid="overview-usage-week"
                        title={tip}
                      >
                        {empty ? (
                          <>
                            <span className="usage-weeks__dash" aria-hidden="true">
                              –
                            </span>
                            <span className="visually-hidden">
                              {value}
                              {windowLabel !== null ? ` (${windowLabel})` : ""}
                            </span>
                          </>
                        ) : (
                          <div className="usage-weeks__meter">
                            <span className="usage-weeks__value">{value}</span>
                            <span className="usage-weeks__track" aria-hidden="true">
                              <span
                                className="usage-weeks__fill"
                                style={{
                                  inlineSize: `${String(fillPercent)}%`,
                                }}
                              />
                            </span>
                            {windowLabel !== null && (
                              <span className="visually-hidden"> ({windowLabel})</span>
                            )}
                          </div>
                        )}
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
