// Rules of the voluntary support ask and the channel matrix; see docs/support.md.
// Pure: time comes in as `now` (unix ms), the build as `BuildInfo`, the links as data.

import type { BuildInfo } from "../../core/api";

/** Stored in `support.json` by the Rust core; numbers stay numbers. */
export interface SupportState {
  readonly schema_version: number;
  readonly successes: number;
  readonly days: number;
  /** Local day number of the last success, 0 = none. */
  readonly last_day: number;
  readonly asks: number;
  /** No ask before this time (unix ms). */
  readonly paused_until: number;
  readonly declined: boolean;
}

export const INITIAL_SUPPORT: SupportState = {
  schema_version: 1,
  successes: 0,
  days: 0,
  last_day: 0,
  asks: 0,
  paused_until: 0,
  declined: false,
};

/** Successful answers needed before the first ask. */
const MIN_SUCCESSES = 3;
/** Distinct local calendar days these successes must spread over. */
const MIN_DAYS = 2;
/** Asks per installation, ever. */
const MAX_ASKS = 3;
/** Pause after "Später" (or after an ask that was simply ignored). */
export const LATER_PAUSE_DAYS = 90;
/** Pause after a payment link was opened. Opening is not paying; nothing is marked as paid. */
export const LINK_PAUSE_DAYS = 270;

const DAY_MS = 24 * 60 * 60 * 1000;

/** Days since 1970-01-01 in local time (the user's calendar day, not UTC). */
export function localDay(now: number): number {
  const offsetMs = new Date(now).getTimezoneOffset() * 60_000;
  return Math.floor((now - offsetMs) / DAY_MS);
}

function count(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? Math.floor(value) : 0;
}

/** Robust read of what the core returned (missing or odd fields become their defaults). */
export function readSupportState(raw: unknown): SupportState {
  const r = (typeof raw === "object" && raw !== null ? raw : {}) as Record<string, unknown>;
  return {
    schema_version: 1,
    successes: count(r["successes"]),
    days: count(r["days"]),
    last_day: count(r["last_day"]),
    asks: count(r["asks"]),
    paused_until: count(r["paused_until"]),
    declined: r["declined"] === true,
  };
}

function pauseUntil(state: SupportState, now: number, days: number): SupportState {
  return { ...state, paused_until: Math.max(state.paused_until, now + days * DAY_MS) };
}

/** Whether an ask may be shown now, judged on the counters before the current success. */
export function askAllowed(state: SupportState, now: number): boolean {
  return (
    !state.declined &&
    state.asks < MAX_ASKS &&
    now >= state.paused_until &&
    state.successes >= MIN_SUCCESSES &&
    state.days >= MIN_DAYS
  );
}

/** Showing an ask, wherever it appears: it counts as one ask and starts the "Später" pause. */
export function recordAsk(state: SupportState, now: number): SupportState {
  return pauseUntil({ ...state, asks: state.asks + 1 }, now, LATER_PAUSE_DAYS);
}

/**
 * Records one successful answer. The ask shows on the next success after the threshold, never
 * on the success that reaches it. Showing counts as an ask and starts the "Später" pause, so an
 * ignored card behaves like "Später". `capClosed`: the shared prompt cap (#712, #707; one
 * prompt per session, 14 days between asks, kept in Rust) is closed, e.g. because the weekly
 * review or the rating request came first; then the success counts but no ask shows.
 */
export function recordSuccess(
  state: SupportState,
  now: number,
  capClosed = false,
): { readonly state: SupportState; readonly ask: boolean } {
  const ask = !capClosed && askAllowed(state, now);
  const day = localDay(now);
  let next: SupportState = {
    ...state,
    successes: state.successes + 1,
    days: day === state.last_day ? state.days : state.days + 1,
    last_day: day,
  };
  if (ask) next = recordAsk(next, now);
  return { state: next, ask };
}

/**
 * Whether the weekly review (#707) carries the ask, instead of the inline card after an answer.
 * Same limits as there: thresholds, at most three asks, the 90- and 270-day pauses and "Nicht
 * mehr fragen" (`askAllowed`); showing it is recorded with `recordAsk`. The review is itself the
 * session's one prompt, so a session that already prompted shows neither.
 */
export function reviewAsk(state: SupportState, now: number, promptedThisSession: boolean): boolean {
  return !promptedThisSession && askAllowed(state, now);
}

/**
 * Offers the weekly review (#707) through the shared prompt cap (#712). `claim` is the Rust
 * cap (`claim_review`): it gets whether the support rules allow an ask and answers `null` when
 * this session already prompted, else whether the review carries the ask. A carried ask is
 * recorded right away, like the inline card.
 */
export async function offerReview(
  state: SupportState,
  now: number,
  claim: (carryAsk: boolean) => Promise<boolean | null>,
): Promise<{ readonly state: SupportState; readonly offer: { readonly ask: boolean } | null }> {
  const carry = reviewAsk(state, now, false);
  const carried = await claim(carry);
  if (carried === null) return { state, offer: null };
  const ask = carry && carried;
  return { state: ask ? recordAsk(state, now) : state, offer: { ask } };
}

/** "Später": no ask for 90 days. */
export function askLater(state: SupportState, now: number): SupportState {
  return pauseUntil(state, now, LATER_PAUSE_DAYS);
}

/** "Nicht mehr fragen": no ask ever again; the settings page stays reachable. */
export function declineAsks(state: SupportState): SupportState {
  return { ...state, declined: true };
}

/** A payment link was opened (card or page): no ask for 270 days. Not a payment. */
export function paymentLinkOpened(state: SupportState, now: number): SupportState {
  return pauseUntil(state, now, LINK_PAUSE_DAYS);
}

/**
 * Where this build is distributed, as far as the payment rules are concerned. Fail-closed:
 * anything not clearly a direct download or MSIX counts as unknown.
 */
export type SupportChannel = "direct" | "windows" | "apple-store" | "unknown";

export function supportChannel(build: BuildInfo | null): SupportChannel {
  if (build === null) return "unknown";
  if (build.os === "macos") return build.store ? "apple-store" : "direct";
  // Windows: the installer and the Microsoft Store MSIX (policy 10.8.2) both allow external
  // payment links.
  if (build.os === "windows") return "windows";
  return "unknown";
}

/** Whether external payment links (and any mention of them) may appear in this channel. */
export function paymentLinksAllowed(channel: SupportChannel): boolean {
  return channel === "direct" || channel === "windows";
}

export type PaymentWay = "paypal" | "kofi" | "github" | "bmac";

export interface SupportLinks {
  readonly paypal: string;
  readonly kofi: string;
  readonly github: string;
  readonly bmac: string;
  /** Repository: star and share. */
  readonly project: string;
}

export interface SupportWays {
  /** Shown directly, in this order. */
  readonly primary: readonly PaymentWay[];
  /** Behind "Weitere Wege". */
  readonly more: readonly PaymentWay[];
  /** Star and share (both need the project link). */
  readonly project: boolean;
  /** Ways hidden because their link is missing or not https; the page names them. */
  readonly missing: readonly (PaymentWay | "project")[];
}

const PRIMARY: readonly PaymentWay[] = ["paypal", "kofi", "github"];
const MORE: readonly PaymentWay[] = ["bmac"];

/** Only absolute https links count; everything else is treated as missing. */
function usableLink(url: string): boolean {
  try {
    return new URL(url.trim()).protocol === "https:";
  } catch {
    return false;
  }
}

/** Which ways the support page and the ask may offer in this channel. */
export function supportWays(channel: SupportChannel, links: SupportLinks): SupportWays {
  const money = paymentLinksAllowed(channel);
  const present = (way: PaymentWay) => money && usableLink(links[way]);
  const project = usableLink(links.project);
  const missing: (PaymentWay | "project")[] = money
    ? [...PRIMARY, ...MORE].filter((way) => !usableLink(links[way]))
    : [];
  if (!project) missing.push("project");
  return {
    primary: PRIMARY.filter(present),
    more: MORE.filter(present),
    project,
    missing,
  };
}
