// The today strip of the overview (#1612): what was merged, closed and answered since local
// midnight, each against the daily average of the seven full days before today, and how long
// today's merges took from issue to merge (#1811). It sits above the week strip, in the same tile
// style, and reads the same daily activity (no further read).

import { formatCount, formatSpan, t } from "../../i18n";
import { HelpTip } from "../../ui/HelpTip";
import {
  AVERAGE_DAYS,
  dayKpi,
  leadKpi,
  type ActivityLoad,
  type CountField,
} from "./dashboardModel";

const DASH = "–";

const TILES = [
  { id: "merged", field: "mergedPulls", label: "kpi.dayMerged" },
  { id: "closed", field: "closedIssues", label: "kpi.dayClosed" },
  { id: "answered", field: "answered", label: "kpi.dayAnswered" },
] as const satisfies readonly {
  readonly id: string;
  readonly field: CountField;
  readonly label: string;
}[];

const ARROW = { up: "↑", down: "↓" } as const;
const TREND_TEXT = { up: "kpi.dayAbove", down: "kpi.dayBelow", same: "kpi.daySame" } as const;
/** The lead time is time: "up" reads as longer, not as more. */
const LEAD_TREND_TEXT = {
  up: "kpi.dayLeadLonger",
  down: "kpi.dayLeadShorter",
  same: "kpi.dayLeadSame",
} as const;

export function TodayStrip({ load }: { readonly load: ActivityLoad }) {
  const definition = t("kpi.dayHint", { days: AVERAGE_DAYS });
  return (
    <ul className="kpis kpis--day" aria-label={t("kpi.today")} data-testid="overview-today">
      {TILES.map((tile) => (
        <DayTile
          key={tile.id}
          id={tile.id}
          label={t(tile.label)}
          load={load}
          field={tile.field}
          definition={definition}
        />
      ))}
      <LeadTile load={load} />
    </ul>
  );
}

/** Lead time of today's merges (#1811) against the seven full days before. */
function LeadTile({ load }: { readonly load: ActivityLoad }) {
  const kpi = leadKpi(load);
  let value = DASH;
  let hint: string;
  let trend: "up" | "down" | "same" | null = null;
  if (kpi.state === "ready") {
    if (kpi.today !== null) value = formatSpan(kpi.today);
    const week = t("kpi.dayLeadWeek", {
      value: kpi.week === null ? DASH : formatSpan(kpi.week),
    });
    hint = kpi.today === null ? `${t("kpi.dayLeadNone")} · ${week}` : week;
    trend = kpi.trend;
  } else if (kpi.state === "loading") {
    hint = t("kpi.loading");
  } else if (kpi.state === "none") {
    hint = t("kpi.mergedNone");
  } else {
    hint = t("kpi.notLoaded");
  }
  return (
    <li className="kpi" data-tone="neutral">
      <div className="kpi__body" data-testid="overview-today-lead">
        {/* What the lead time counts is not obvious: behind a question mark (#1847). */}
        <span className="kpi__label">
          <span className="kpi__label-text">{t("kpi.dayLead")}</span>
          <HelpTip
            text={t("kpi.dayLeadHint", { days: AVERAGE_DAYS })}
            label={t("kpi.dayLead")}
            testId="overview-help-lead"
          />
        </span>
        <span className="kpi__value">
          <bdi>{value}</bdi>
          {trend !== null && trend !== "same" && (
            <span className="kpi__trend" data-trend={trend} aria-hidden="true">
              {ARROW[trend]}
            </span>
          )}
          {trend !== null && <span className="visually-hidden">{t(LEAD_TREND_TEXT[trend])}</span>}
        </span>
        <span className="kpi__hint">{hint}</span>
      </div>
    </li>
  );
}

function DayTile({
  id,
  label,
  load,
  field,
  definition,
}: {
  readonly id: string;
  readonly label: string;
  readonly load: ActivityLoad;
  readonly field: CountField;
  readonly definition: string;
}) {
  const kpi = dayKpi(load, field);
  let value = DASH;
  let hint: string;
  let trend: "up" | "down" | "same" | null = null;
  if (kpi.state === "ready") {
    value = formatCount(kpi.today);
    hint = t("kpi.dayAverage", {
      value: kpi.average === null ? DASH : formatCount(kpi.average),
    });
    trend = kpi.trend;
  } else if (kpi.state === "loading") {
    hint = t("kpi.loading");
  } else if (kpi.state === "none") {
    hint = t("kpi.mergedNone");
  } else {
    hint = t("kpi.notLoaded");
  }
  return (
    <li className="kpi" data-tone="neutral">
      {/* The definition (since midnight, which days the average spans) on hover only. */}
      <div className="kpi__body" title={definition} data-testid={`overview-today-${id}`}>
        <span className="kpi__label">
          <span className="kpi__label-text">{label}</span>
        </span>
        <span className="kpi__value">
          <bdi>{value}</bdi>
          {/* A quiet arrow against the average; equal shows none. Read as words. */}
          {trend !== null && trend !== "same" && (
            <span className="kpi__trend" data-trend={trend} aria-hidden="true">
              {ARROW[trend]}
            </span>
          )}
          {trend !== null && <span className="visually-hidden">{t(TREND_TEXT[trend])}</span>}
        </span>
        <span className="kpi__hint">{hint}</span>
      </div>
    </li>
  );
}
