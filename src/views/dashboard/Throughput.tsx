import { useEffect, useMemo, useRef, useState } from "react";
import { overviewMetrics, type Throughput as ThroughputData } from "../../core/api";
import { formatDayMonth, formatSpan, t, tp } from "../../i18n";
import { METRIC_WEEKS, barHeights, scopeOf, weekStarts, type ScopeRepo } from "./throughputModel";
import { useWeekStartDay } from "../../ui/useWeekStart";

type Load =
  | { readonly state: "loading" }
  | { readonly state: "ready"; readonly data: ThroughputData }
  | { readonly state: "error" };

const SEP = "\u0000";
const JOIN = "\u0001";

function parseScope(key: string): ScopeRepo[] {
  if (key === "") return [];
  return key.split(JOIN).map((entry) => {
    const [account = "", repo = ""] = entry.split(SEP);
    return { account, repo };
  });
}

/**
 * Issues closed per week and median lead time for the repositories the overview shows (#482).
 * One quiet line: a title, eight thin bars (the running week lighter), the total and the median.
 */
export function Throughput({
  rows,
  now,
}: {
  readonly rows: readonly ScopeRepo[];
  readonly now: number;
}) {
  const scopeKey = scopeOf(rows)
    .map((r) => `${r.account}${SEP}${r.repo}`)
    .join(JOIN);
  // Rebuilt only when the key changes, so a new rows array with the same repositories does not
  // refetch.
  const scope = useMemo(() => parseScope(scopeKey), [scopeKey]);
  // The setting, else the system region (en-US: Sunday), not the app language (#1679).
  const firstDay = useWeekStartDay();
  const weekKey = weekStarts(new Date(now), firstDay, 1)[0]?.getTime() ?? 0;
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [attempt, setAttempt] = useState(0);
  // The retry button leaves with the error; focus waits on the section and returns to the button
  // only if loading fails again (#337).
  const section = useRef<HTMLElement>(null);
  const retried = useRef(false);

  useEffect(() => {
    if (!retried.current || load.state === "loading") return;
    retried.current = false;
    if (load.state === "error") {
      section.current
        ?.querySelector<HTMLElement>('[data-testid="dashboard-metrics-retry"]')
        ?.focus();
    }
  }, [load.state]);

  useEffect(() => {
    if (scope.length === 0) return;
    let current = true;
    // The last numbers stay while a new scope loads, so the line does not flicker per filter.
    const at = new Date();
    overviewMetrics(
      scope,
      weekStarts(at, firstDay).map((d) => d.toISOString()),
      at.toISOString(),
    ).then(
      (data) => {
        if (current) setLoad({ state: "ready", data });
      },
      () => {
        if (current) setLoad({ state: "error" });
      },
    );
    return () => {
      current = false;
    };
  }, [scope, weekKey, firstDay, attempt]);

  let content;
  if (scope.length === 0) {
    content = (
      <span className="dash-metrics__note" data-testid="dashboard-metrics-noscope">
        {t("dashboard.metricsNoScope")}
      </span>
    );
  } else if (load.state === "loading") {
    content = (
      <span className="dash-metrics__note" role="status" data-testid="dashboard-metrics-loading">
        {t("dashboard.metricsLoading")}
      </span>
    );
  } else if (load.state === "error") {
    content = (
      <>
        <span className="dash-metrics__note" role="alert" data-testid="dashboard-metrics-error">
          {t("dashboard.metricsError")}
        </span>
        <button
          type="button"
          className="dash-signals__clear"
          onClick={() => {
            retried.current = true;
            section.current?.focus();
            setLoad({ state: "loading" });
            setAttempt((n) => n + 1);
          }}
          data-testid="dashboard-metrics-retry"
        >
          {t("dashboard.metricsRetry")}
        </button>
      </>
    );
  } else if (load.data.closed === 0) {
    content = (
      <span className="dash-metrics__note" data-testid="dashboard-metrics-empty">
        {t("dashboard.metricsEmpty", { weeks: METRIC_WEEKS })}
      </span>
    );
  } else {
    const { weeks, closed, medianLeadSecs } = load.data;
    const heights = barHeights(weeks.map((w) => w.closed));
    const last = weeks.length - 1;
    content = (
      <>
        <ul className="dash-metrics__bars" data-testid="dashboard-metrics-bars">
          {weeks.map((week, i) => {
            const label =
              i === last
                ? tp("dashboard.metricsThisWeek", week.closed)
                : tp("dashboard.metricsWeek", week.closed, {
                    date: formatDayMonth(new Date(week.start)),
                  });
            return (
              <li
                key={week.start}
                className={`dash-metrics__week${i === last ? " dash-metrics__week--running" : ""}`}
                title={label}
                data-testid={`dashboard-metrics-week-${String(i)}`}
              >
                <span
                  className="dash-metrics__bar"
                  style={{ blockSize: `${String(heights[i] ?? 0)}%` }}
                  aria-hidden="true"
                />
                <span className="visually-hidden">{label}</span>
              </li>
            );
          })}
        </ul>
        <span className="dash-metrics__value" data-testid="dashboard-metrics-total">
          {tp("dashboard.metricsTotal", closed, { weeks: METRIC_WEEKS })}
        </span>
        {medianLeadSecs !== null && (
          <span className="dash-metrics__value" data-testid="dashboard-metrics-median">
            {t("dashboard.metricsMedian", { span: formatSpan(medianLeadSecs) })}
          </span>
        )}
      </>
    );
  }

  return (
    <section
      ref={section}
      tabIndex={-1}
      className="dash-metrics"
      aria-label={t("dashboard.metricsLabel")}
      aria-busy={scope.length > 0 && load.state === "loading"}
      data-testid="dashboard-metrics"
    >
      <span className="dash-metrics__title">{t("dashboard.metricsTitle")}</span>
      {content}
    </section>
  );
}
