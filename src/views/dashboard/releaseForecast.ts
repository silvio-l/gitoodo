// What the release tree says about when a release is likely done (#2671): a short part beside
// the release ("likely 9 Dec", "no forecast yet", "growing faster than it shrinks") and a tooltip
// with the range and its basis. The core computes the forecast (release_forecast.rs); this only
// words it.

import type { ReleaseForecast } from "../../core/types";
import { t } from "../../i18n";
import { shortDate } from "./releaseChip";

/** The core's limits (release_forecast.rs), named in the explanations. */
const MIN_HISTORY_DAYS = 14;
const MIN_CLOSED = 20;
const GROWTH_DAYS = 14;

export interface ForecastPart {
  /** The short part beside the release. */
  readonly text: string;
  /** The range, its basis or why there is no date. */
  readonly title: string;
  /** The likely date is after the release's due date. */
  readonly late: boolean;
}

function localDay(day: string): Date {
  return new Date(`${day}T00:00:00`);
}

/** The forecast part of a release due on `due` (`YYYY-MM-DD`), `null` without a forecast. */
export function forecastPart(
  forecast: ReleaseForecast | undefined,
  due: string | null | undefined,
  now: Date,
): ForecastPart | null {
  if (forecast === undefined) return null;
  const method = t("releaseMenu.forecastMethod");
  switch (forecast.kind) {
    case "range": {
      const day = (d: string) => shortDate(localDay(d), now);
      const late = due !== undefined && due !== null && forecast.likely > due;
      const range = t("releaseMenu.forecastRange", {
        earliest: day(forecast.earliest),
        likely: day(forecast.likely),
        latest: day(forecast.latest),
      });
      const basis = t("releaseMenu.forecastBasis", {
        closed: forecast.closed,
        days: forecast.days,
        remaining: forecast.remaining,
      });
      return {
        text: t("releaseMenu.forecastLikely", { date: day(forecast.likely) }),
        title: [range, ...(late ? [t("releaseMenu.forecastLate")] : []), basis, method].join("\n"),
        late,
      };
    }
    case "growing":
      return {
        text: t("releaseMenu.forecastGrowing"),
        title: t("releaseMenu.forecastGrowingWhy", {
          days: GROWTH_DAYS,
          added: forecast.added,
          closed: forecast.closed,
        }),
        late: false,
      };
    case "not_in_sight":
      return {
        text: t("releaseMenu.forecastNotInSight"),
        title: t("releaseMenu.forecastNotInSightWhy", {
          closed: forecast.closed,
          days: forecast.days,
          remaining: forecast.remaining,
        }),
        late: false,
      };
    case "no_throughput":
      return {
        text: t("releaseMenu.forecastNone"),
        title: t("releaseMenu.forecastNoThroughput", { days: forecast.days }),
        late: false,
      };
    case "too_little_history":
      return {
        text: t("releaseMenu.forecastNone"),
        title:
          forecast.days < MIN_HISTORY_DAYS
            ? t("releaseMenu.forecastTooShort", { minDays: MIN_HISTORY_DAYS, days: forecast.days })
            : t("releaseMenu.forecastTooFew", {
                minClosed: MIN_CLOSED,
                days: forecast.days,
                closed: forecast.closed,
              }),
        late: false,
      };
  }
}
