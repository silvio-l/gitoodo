// How long the coding agents' quota lasts at the current pace (#1713): for each usage window an
// agent reports (Claude Code and Codex: five hours and a week; Codex' other windows by their
// length; Gemini CLI: its daily quota per model), the use so far divided by the time the window
// has run gives a pace, which projects when the window reaches 100 % and whether that comes before
// its reset. A weekly window also draws on the agent's finished weeks (their recorded peaks), so a
// quiet or busy start of the week does not decide alone.
//
// How the two blend (#1846) is a credibility weight: the running week's own pace counts with
// elapsed / (elapsed + 1 day), the history with the rest. One day is one full rhythm of work and
// night, the shortest stretch whose pace says something about the week: after it the own pace
// weighs as much as all finished weeks together, after three days 75 %, after six 86 %. A
// share of the week passed (the earlier rule) left the history in charge for half the week, so a
// heavy start after a quiet week read "lasts" until it was nearly too late.
//
// A finished week counts as history only when it was watched to late in its window: the weekly
// percent counts from the window's start, so its peak holds everything up to the last report
// (`WeekUsage.last_seen`) and misses only what came after. Its last report must lie at least
// four of its seven days in (or it reached 100 %, which cannot grow). Weeks recorded before the
// last report was kept have unknown coverage and do not count. Too little time in a window
// without history gives no projection unless a quarter of the weekly quota is already used
// after at least 30 minutes (#2461). Pure, so every rule is tested without the UI.

import type { ProviderUsage, UsageWindow, WeekUsage } from "./types";

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
export const WEEK_MS = 7 * DAY;

/** The finished weeks whose peaks count towards a weekly pace. */
const HISTORY_WEEKS = 4;

/**
 * The credibility constant of the running week (#1846): after this long its own pace weighs as
 * much as the finished weeks together (`elapsed / (elapsed + CREDIBILITY)`).
 */
export const CREDIBILITY = DAY;

/** How far into its window a finished week must have been reported to count as history. */
const COVERED = 4 * DAY;

/** What one window's projection says. Times in epoch ms. */
export type WindowForecast =
  /** At this pace the window lasts until its reset. */
  | { readonly kind: "enough"; readonly resetsAt: number }
  /** At this pace the window is used up at `at`, before its reset. */
  | { readonly kind: "out"; readonly at: number; readonly resetsAt: number }
  /** The window has run too briefly (or has no reset time) for a projection. */
  | { readonly kind: "unknown" };

/** Which window of an agent a projection is for; `budget`: an API key's monthly budget (#1713). */
type ForecastWindow = "five_hour" | "seven_day" | "day" | "other" | "budget";

export interface AgentForecast {
  readonly agent: ProviderUsage["agent"];
  /** The projection that matters most: the first window to run out, else the weekly one. */
  readonly forecast: WindowForecast;
  readonly window: ForecastWindow | null;
  /** What the projection of `window` rests on (#1874); absent for a budget or without one. */
  readonly basis?: ForecastBasis;
  /**
   * Set while the agent is at its limit (#1874): when it is free again, epoch ms. The latest
   * reset of its used-up windows, or the dispatcher's pause (`locked_until`) when that is later.
   */
  readonly freeAt?: number;
}

/**
 * Least time a window must have run before its own pace alone projects: a tenth of its length,
 * at least 30 minutes (5 h: 30 min, a day: 2.4 h, a week: 16.8 h). With a history a weekly window
 * blends its own pace in from the start, by the credibility weight. Without history, a weekly
 * window with at least 25 % used may project after 30 minutes: a quarter spent is substantial
 * enough to warn early, while the time floor avoids projecting the first moments after reset.
 */
function minElapsed(length: number): number {
  return Math.max(30 * MINUTE, length / 10);
}

/**
 * Whether a finished week tells its whole use: reported at least [`COVERED`] into its window, or
 * used up. Unknown coverage (recorded before #1846) does not count.
 */
export function watched(week: WeekUsage): boolean {
  if (week.peak >= 100) return true;
  if (week.last_seen === undefined) return false;
  const start = week.resets_at * SECOND - WEEK_MS;
  return week.last_seen * SECOND - start >= COVERED;
}

/**
 * The average pace (percent per ms) of the last finished weekly windows that were watched to
 * late in their window (`watched`); `null` without any.
 */
export function historyPace(weeks: readonly WeekUsage[], now: number): number | null {
  const finished = weeks
    .filter((w) => w.resets_at * SECOND <= now && watched(w))
    .sort((a, b) => b.resets_at - a.resets_at)
    .slice(0, HISTORY_WEEKS);
  if (finished.length === 0) return null;
  const mean = finished.reduce((sum, w) => sum + w.peak, 0) / finished.length;
  return mean / WEEK_MS;
}

/** The weight of a window's own pace after `elapsed` ms against its history (#1846). */
export function ownWeight(elapsed: number): number {
  return elapsed <= 0 ? 0 : elapsed / (elapsed + CREDIBILITY);
}

/**
 * What a projection rests on (#1874), so the sentence on hover can be checked by hand: the percent
 * used, since when the window runs, and the pace the projection uses (percent per ms; the own
 * pace, or blended with the finished weeks, `blended`). At this pace the remaining
 * `100 - percent` last `(100 - percent) / pace`.
 */
export interface ForecastBasis {
  readonly percent: number;
  /** When the window started: its reset minus its length, epoch ms. */
  readonly startedAt: number;
  readonly pace: number;
  readonly blended: boolean;
}

/**
 * The basis of `window`'s projection at `now`, `null` where there is none (no reset, a reset
 * passed, too little time without history). Shared by [`forecastWindow`] and the sentences.
 */
export function windowBasis(
  window: UsageWindow | null,
  length: number,
  now: number,
  pastPace: number | null = null,
): ForecastBasis | null {
  const reset = window?.resets_at ?? null;
  if (window === null || reset === null) return null;
  const resetsAt = reset * SECOND;
  if (resetsAt <= now) return null;
  const startedAt = resetsAt - length;
  const elapsed = Math.max(0, Math.min(length, now - startedAt));
  const { percent } = window;
  if (pastPace === null) {
    const earlyWeekly = length === WEEK_MS && percent >= 25 && elapsed >= 30 * MINUTE;
    if (percent < 100 && elapsed < minElapsed(length) && !earlyWeekly) return null;
    return { percent, startedAt, pace: elapsed > 0 ? percent / elapsed : 0, blended: false };
  }
  const weight = ownWeight(elapsed);
  const pace = weight === 0 ? pastPace : weight * (percent / elapsed) + (1 - weight) * pastPace;
  return { percent, startedAt, pace, blended: true };
}

/**
 * The projection of `window` (`length` ms long) at `now`. `pastPace` (percent per ms, from
 * [`historyPace`]) blends in with the credibility weight (`ownWeight`).
 */
export function forecastWindow(
  window: UsageWindow | null,
  length: number,
  now: number,
  pastPace: number | null = null,
): WindowForecast {
  // A window whose reset passed starts over; its value is unknown until the next report.
  const basis = windowBasis(window, length, now, pastPace);
  if (basis === null) return { kind: "unknown" };
  const resetsAt = basis.startedAt + length;
  if (basis.percent >= 100) return { kind: "out", at: now, resetsAt };
  if (basis.pace <= 0) return { kind: "enough", resetsAt };
  const at = now + (100 - basis.percent) / basis.pace;
  return at >= resetsAt ? { kind: "enough", resetsAt } : { kind: "out", at, resetsAt };
}

/** Codex names its other windows by their length (`window_1440m`). */
function codexLength(key: string): number | null {
  const match = /^window_(\d+)m$/.exec(key);
  return match?.[1] === undefined ? null : Number(match[1]) * MINUTE;
}

/** Every window of `usage` with its length and kind. Gemini CLI's quota per model is daily. */
function windowsOf(
  provider: ProviderUsage,
): { window: UsageWindow; length: number; kind: ForecastWindow }[] {
  const { usage } = provider;
  const out: { window: UsageWindow; length: number; kind: ForecastWindow }[] = [];
  if (usage.five_hour !== null)
    out.push({ window: usage.five_hour, length: 5 * HOUR, kind: "five_hour" });
  if (usage.seven_day !== null)
    out.push({ window: usage.seven_day, length: WEEK_MS, kind: "seven_day" });
  for (const [key, window] of Object.entries(usage.models)) {
    if (provider.agent === "gemini") {
      out.push({ window, length: DAY, kind: "day" });
      continue;
    }
    const length = codexLength(key);
    if (length !== null) out.push({ window, length, kind: "other" });
    // Claude Code's per-model weekly windows (`seven_day_opus`) run with the weekly one.
    else out.push({ window, length: WEEK_MS, kind: "seven_day" });
  }
  return out;
}

/**
 * The projection of one agent: of all its windows, the one that runs out first; while none does,
 * the weekly one (else the longest) that lasts. `unknown` when no window can be projected. An
 * agent at its limit names the used-up window that frees last, and when it is free (`freeAt`).
 */
export function agentForecast(provider: ProviderUsage, now: number): AgentForecast {
  const pastPace = historyPace(provider.usage.weeks ?? [], now);
  const projected = windowsOf(provider).map((w) => {
    const past = w.length === WEEK_MS ? pastPace : null;
    return {
      kind: w.kind,
      length: w.length,
      forecast: forecastWindow(w.window, w.length, now, past),
      basis: windowBasis(w.window, w.length, now, past),
    };
  });
  const { agent } = provider;
  const pick = (p: (typeof projected)[number], freeAt?: number): AgentForecast => ({
    agent,
    forecast: p.forecast,
    window: p.kind,
    ...(p.basis === null ? {} : { basis: p.basis }),
    ...(freeAt === undefined ? {} : { freeAt }),
  });
  const paused = provider.locked_until === null ? 0 : provider.locked_until * SECOND;
  const used = projected
    .filter((p) => p.forecast.kind === "out" && p.forecast.at <= now)
    .sort((a, b) => resetOf(b.forecast) - resetOf(a.forecast));
  const last = used[0];
  if (last !== undefined) return pick(last, Math.max(resetOf(last.forecast), paused));
  const outs = projected
    .filter((p) => p.forecast.kind === "out")
    .sort((a, b) => atOf(a.forecast) - atOf(b.forecast));
  const lasting = projected
    .filter((p) => p.forecast.kind === "enough")
    .sort((a, b) => b.length - a.length)[0];
  const chosen = outs[0] ?? lasting;
  // Paused by the dispatcher without a used-up window (a limit the agent's error named).
  const free = paused > now ? paused : undefined;
  if (chosen !== undefined) return pick(chosen, free);
  return {
    agent,
    forecast: { kind: "unknown" },
    window: null,
    ...(free === undefined ? {} : { freeAt: free }),
  };
}

function resetOf(forecast: WindowForecast): number {
  return forecast.kind === "unknown" ? 0 : forecast.resetsAt;
}

function atOf(forecast: WindowForecast): number {
  return forecast.kind === "out" ? forecast.at : Number.POSITIVE_INFINITY;
}

/** The agents in order of urgency: those at their limit (the first free first), the first to run
 * out, then the lasting, then unknown. */
export function byUrgency<T extends AgentForecast>(forecasts: readonly T[]): readonly T[] {
  const rank = (f: AgentForecast) =>
    f.freeAt !== undefined
      ? 0
      : f.forecast.kind === "out"
        ? 1
        : f.forecast.kind === "enough"
          ? 2
          : 3;
  const at = (f: AgentForecast) => f.freeAt ?? atOf(f.forecast);
  return [...forecasts].sort((a, b) => rank(a) - rank(b) || at(a) - at(b));
}

/**
 * The agent both usage tiles lead with (#1713, #1874): the one work goes on with, whose quota
 * lasts longest. An agent lasting to its reset beats one that runs out, the later run-out beats
 * the earlier; an agent without a forecast still has quota, so it beats one at its limit; while
 * every agent is at its limit, the first to be free again. Ties keep the order given. Undefined
 * for an empty list.
 */
export function longestLasting<T extends AgentForecast>(forecasts: readonly T[]): T | undefined {
  const standing = (f: AgentForecast): readonly [number, number] => {
    if (f.freeAt !== undefined) return [0, -f.freeAt];
    switch (f.forecast.kind) {
      case "enough":
        return [3, 0];
      case "out":
        return [2, f.forecast.at];
      case "unknown":
        return [1, 0];
    }
  };
  let best: T | undefined;
  let top: readonly [number, number] = [-1, 0];
  for (const f of forecasts) {
    const s = standing(f);
    if (best === undefined || s[0] > top[0] || (s[0] === top[0] && s[1] > top[1])) {
      best = f;
      top = s;
    }
  }
  return best;
}
