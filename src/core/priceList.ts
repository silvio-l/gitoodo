// What the coding agents' models cost per token when billed by API key (#1713), for the estimate
// of the API-key budget. A fixed, versioned table: nothing is fetched, so a price changes only
// with a new version of the app. A model not in the table has no price ("price unknown"), never
// a guessed one. Prices in US dollars per million tokens, standard tier (no batch, no priority).
//
// The table itself is `crates/core/src/agent_spend/prices.json`, which the dispatcher reads too
// for the hard stop at the budget (#2373), so both compute the same month.
//
// Sources, all read on 2026-11-23 (the pages name no date of their own):
// * Anthropic: https://platform.claude.com/docs/en/about-claude/pricing (the page names the
//   models, not their API ids; the ids are Claude Code's, as its session logs show them).
// * OpenAI: https://developers.openai.com/api/docs/pricing (Standard, context up to 272K tokens;
//   longer prompts are priced otherwise and left unknown here).
// * Google: https://aistudio.google.com/docs/pricing (paid tier, Standard). gemini-2.5-pro is
//   deprecated; from 2026-12-01 its requests run on gemini-3.8-flash and cost that. gpt-5.6-sol
//   has a promotional price until 2026-11-30; the price after it was not published.

import prices from "../../crates/core/src/agent_spend/prices.json";

/** The version of the table; raise it with every change of a price. */
export const PRICE_LIST_VERSION: string = prices.version;

/** US dollars per million tokens of each kind. */
export interface Rates {
  readonly input: number;
  readonly output: number;
  /** Prompt tokens read from the cache. */
  readonly cacheRead: number;
  /** Prompt tokens written to the cache (Anthropic: 5 minutes; OpenAI: 30 minutes). */
  readonly cacheWrite: number;
  /** Prompt tokens written to Anthropic's one-hour cache. */
  readonly cacheWriteLong: number;
}

/** One kind's rates as the JSON file has them. */
interface FileRates {
  readonly input: number;
  readonly output: number;
  readonly cache_read: number;
  readonly cache_write: number;
  readonly cache_write_long: number;
}

/** From a prompt size on (`above` tokens), other rates; `null`: no known price there. */
interface Tier {
  readonly above: number;
  readonly rates: FileRates | null;
}

interface Entry {
  readonly models: readonly string[];
  /** First day the price holds (local date, `YYYY-MM-DD`); absent: always before `until`. */
  readonly from?: string;
  /** First day it no longer holds. */
  readonly until?: string;
  readonly tiers: readonly Tier[];
}

const TABLE: readonly Entry[] = prices.entries;
/**
 * The model's id as the table has it: lower case, without a dated snapshot (`-20251001`), a
 * context mark (`[1m]`) or a `models/` prefix.
 */
export function priceModel(model: string): string {
  return model
    .trim()
    .toLowerCase()
    .replace(/^models\//, "")
    .replace(/\[[^\]]*\]$/, "")
    .replace(/-\d{8}$/, "");
}

/** Local date `YYYY-MM-DD` of `at`. */
function dayOf(at: number): string {
  const d = new Date(at);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${String(d.getFullYear())}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/**
 * The rates of `model` for prompts above `over` tokens on the day of `at` (epoch ms); `null` when
 * the table has no price for it.
 */
export function priceOf(model: string, over: number, at: number): Rates | null {
  const name = priceModel(model);
  const day = dayOf(at);
  const entry = TABLE.find(
    (e) =>
      e.models.includes(name) &&
      (e.from === undefined || day >= e.from) &&
      (e.until === undefined || day < e.until),
  );
  if (entry === undefined) return null;
  let rates: FileRates | null = null;
  for (const tier of entry.tiers) if (over >= tier.above) rates = tier.rates;
  return rates === null
    ? null
    : {
        input: rates.input,
        output: rates.output,
        cacheRead: rates.cache_read,
        cacheWrite: rates.cache_write,
        cacheWriteLong: rates.cache_write_long,
      };
}

/** One model's tokens of a run (`Tokens` in crates/core/src/agent_spend/mod.rs). */
export interface SpendTokens {
  readonly model: string;
  /** The prompts were larger than this many tokens (0, 100000, 200000 or 272000). */
  readonly over?: number;
  /** Prompt tokens neither read from nor written to a cache. */
  readonly input: number;
  /** Output, reasoning included. */
  readonly output: number;
  readonly cache_read?: number;
  readonly cache_write?: number;
  readonly cache_write_long?: number;
}

/** What `tokens` cost in US dollars on the day of `at`; `null` for a model without a price. */
export function tokensCost(tokens: SpendTokens, at: number): number | null {
  const rates = priceOf(tokens.model, tokens.over ?? 0, at);
  if (rates === null) return null;
  const sum =
    tokens.input * rates.input +
    tokens.output * rates.output +
    (tokens.cache_read ?? 0) * rates.cacheRead +
    (tokens.cache_write ?? 0) * rates.cacheWrite +
    (tokens.cache_write_long ?? 0) * rates.cacheWriteLong;
  return sum / 1_000_000;
}
