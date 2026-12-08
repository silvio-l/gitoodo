// The texts of the quota forecast (#1713, #1846, #1874) on the overview: the tile's label, the
// small words and the large figure read as one phrase ("Kontingent reicht · noch · 1 T 17 Std.",
// "Kontingent reicht · bis zum Reset · 5 T 19 Std."), the line below says when the quota runs
// out and resets; the other agents stand there on their own ("aufgebraucht in 2 T"), an agent at its limit with when it is free again, and the sentence
// on hover gives the checkable basis: percent used, time since the window started, the pace, and
// the time to the reset. Pure apart from the current language, so every text is tested.

import type { ForecastBasis } from "../../core/usageForecast";
import {
  formatDuration,
  formatPercent,
  formatPercentFine,
  formatSoon,
  t,
  type MessageKey,
} from "../../i18n";
import { budgetFigure, budgetSentence } from "./budgetText";
import type { ForecastAgent } from "./dashboardModel";

export const DASH = "–";

const HOUR_MS = 3_600_000;

/** Stands for the figure while a text is split around it; never shown. */
const MARK = "\u0000";

/** Bidi isolates `t` puts around a value in right-to-left text. */
const ISOLATES = /[⁦-⁩]/g;

/** A large figure with its small qualifiers before and after, in the language's order. */
export interface Figure {
  readonly before: string;
  readonly value: string;
  readonly after: string;
}

/** A figure without qualifiers. */
export function plainFigure(value: string): Figure {
  return { before: "", value, after: "" };
}

/** The whole figure as one text, for the accessible name and the tests. */
export function figureText(f: Figure): string {
  return [f.before, f.value, f.after].filter((p) => p !== "").join(" ");
}

/**
 * `key`'s text split around its `{span}`, so the time stands large and the words around it small,
 * in each language's own order ("aufgebraucht in 1 T 17 Std.", "1天17小时后用完").
 */
export function around(key: MessageKey, span: string): Figure {
  const [before = "", after = ""] = t(key, { span: MARK }).split(MARK);
  const clean = (part: string) => part.replace(ISOLATES, "").trim();
  return { before: clean(before), value: span, after: clean(after) };
}

const FORECAST_WINDOW = {
  five_hour: "kpi.forecastWindowFiveHour",
  seven_day: "kpi.forecastWindowWeek",
  day: "kpi.forecastWindowDay",
  other: "kpi.forecastWindowOther",
} as const;

/** The window's name in a sentence; a budget has its own sentences. */
function windowName(window: ForecastAgent["window"]): string {
  return t(
    window === null || window === "budget" ? FORECAST_WINDOW.other : FORECAST_WINDOW[window],
  );
}

/** "frei Di 14:39": when an agent at its limit is free again. */
export function freeText(freeAt: number, now: number): string {
  return t("kpi.forecastFree", { when: formatSoon(freeAt, now) });
}

/**
 * What a projection rests on: "41 % in 1 T 5 Std. verbraucht (1,41 % pro Std.)", the pace the
 * projection uses, blended with earlier weeks where they count.
 */
export function usedText(basis: ForecastBasis | undefined, now: number): string {
  if (basis === undefined) return t("kpi.unknown");
  const pace = formatPercentFine(basis.pace * HOUR_MS);
  return t("kpi.forecastUsed", {
    percent: formatPercent(basis.percent),
    elapsed: formatDuration(now - basis.startedAt),
    rate: t(basis.blended ? "kpi.forecastRateBlended" : "kpi.forecastRate", { pace }),
  });
}

/**
 * One agent's forecast as a checkable sentence (#1874): "Claude Code, Wochenlimit: 41 % in
 * 1 T 5 Std. verbraucht (1,41 % pro Std.); bei diesem Tempo aufgebraucht in 1 T 17 Std. (Di 03:12),
 * Reset in 5 T 19 Std. (So 10:00)". An agent at its limit says when it is free again.
 */
export function forecastSentence(a: ForecastAgent, now: number): string {
  if (a.budget !== undefined) return budgetSentence({ ...a.budget, name: a.name }, now);
  const window = windowName(a.window);
  if (a.freeAt !== undefined) {
    return t("kpi.forecastEmpty", {
      agent: a.name,
      window,
      left: formatDuration(a.freeAt - now),
      when: formatSoon(a.freeAt, now),
    });
  }
  const { forecast } = a;
  if (forecast.kind === "unknown") return t("kpi.forecastUnknown", { agent: a.name });
  const reset = {
    agent: a.name,
    window,
    used: usedText(a.basis, now),
    reset: formatDuration(forecast.resetsAt - now),
    resetWhen: formatSoon(forecast.resetsAt, now),
  };
  if (forecast.kind === "enough") return t("kpi.forecastEnough", reset);
  return t("kpi.forecastOut", {
    ...reset,
    left: formatDuration(forecast.at - now),
    when: formatSoon(forecast.at, now),
  });
}

/**
 * The large figure of the agent the tile leads with, read on from the tile's label ("Kontingent
 * reicht"): "noch 1 T 17 Std." when it runs out before the reset, "bis zum Reset 5 T 19 Std." when
 * it lasts; at the limit "aufgebraucht". A budget the same way up to the month's end ("bis
 * Monatsende …"); a model without a price says so; a dash without a projection.
 */
export function leadFigure(a: ForecastAgent, now: number): Figure {
  if (a.freeAt !== undefined) return plainFigure(t("kpi.forecastEmptyShort"));
  if ((a.budget?.spent.unpriced.length ?? 0) > 0) return plainFigure(t("kpi.priceUnknownShort"));
  const { forecast } = a;
  switch (forecast.kind) {
    case "out":
      return around("kpi.forecastLeadOut", formatDuration(forecast.at - now));
    case "enough":
      return around(
        a.budget === undefined ? "kpi.forecastLeadEnough" : "kpi.budgetLeadEnough",
        formatDuration(forecast.resetsAt - now),
      );
    case "unknown":
      return plainFigure(DASH);
  }
}

/**
 * One agent's figure on its own, without the tile's label to lean on (the other agents on the
 * line below): "aufgebraucht in 1 T 17 Std.", "bis zum Reset in 5 T 19 Std.", "aufgebraucht" at
 * the limit; a budget its own short figure; a dash without a projection.
 */
export function forecastFigure(a: ForecastAgent, now: number): Figure {
  if (a.budget !== undefined) return plainFigure(budgetFigure(a.budget, now) ?? DASH);
  if (a.freeAt !== undefined) return plainFigure(t("kpi.forecastEmptyShort"));
  const { forecast } = a;
  switch (forecast.kind) {
    case "out":
      return around("kpi.forecastFigureOut", formatDuration(forecast.at - now));
    case "enough":
      return around("kpi.forecastFigureEnough", formatDuration(forecast.resetsAt - now));
    case "unknown":
      return plainFigure(DASH);
  }
}

/** One agent on the line below the figure: the figure as one text, at the limit with "free …". */
export function forecastShort(a: ForecastAgent, now: number): string {
  const figure = figureText(forecastFigure(a, now));
  return a.freeAt === undefined ? figure : `${figure} · ${freeText(a.freeAt, now)}`;
}

/**
 * What the line below adds about the leading agent itself: when it is free again at its limit,
 * else when it runs out ("aufgebraucht Mi., 08:40") and when its window resets ("Reset So.,
 * 10:40"); a budget names only when it runs out, its figure already says "to the month's end".
 */
export function leadNote(a: ForecastAgent, now: number): string | null {
  if (a.freeAt !== undefined) return freeText(a.freeAt, now);
  const { forecast } = a;
  if (forecast.kind === "unknown") {
    return a.budget === undefined ? t("kpi.forecastUnknown", { agent: a.name }) : null;
  }
  const outAt =
    forecast.kind === "out" ? t("kpi.forecastOutAt", { when: formatSoon(forecast.at, now) }) : null;
  // A budget's reset is the month's end the figure already names.
  const reset =
    a.budget === undefined
      ? t("kpi.forecastReset", { when: formatSoon(forecast.resetsAt, now) })
      : null;
  const parts = [outAt, reset].filter((p) => p !== null);
  return parts.length === 0 ? null : parts.join(" · ");
}
