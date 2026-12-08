// The texts of an API key's month and budget (#1713) on the usage and forecast tiles and in the
// settings. Every amount from the price list is marked as an estimate; a model without a price
// says so instead of an amount.

import type { AgentBudget } from "../../core/apiBudget";
import { formatDayMonth, formatUsd, t } from "../../i18n";

const MINUTE_MS = 60_000;

/** The cost: "≈ 12,40 $ geschätzt" for an estimate, the exact amount otherwise. */
export function spendText(usd: number, estimated: boolean): string {
  return estimated ? t("kpi.spendEstimated", { amount: formatUsd(usd) }) : formatUsd(usd);
}

/** The short cost: "≈ 12,40 $" for an estimate. */
function spendShort(usd: number, estimated: boolean): string {
  return estimated ? t("kpi.spendShort", { amount: formatUsd(usd) }) : formatUsd(usd);
}

/** "≈ 12,40 $ geschätzt von 50,00 $", or the cost alone without a budget. */
function spentOf(b: AgentBudget): string {
  const spent = spendText(b.spent.usd, b.spent.estimated);
  return b.budgetUsd === null
    ? spent
    : t("kpi.spendOfBudget", { spent, budget: formatUsd(b.budgetUsd) });
}

/** The usage tile's sentence: "Gemini CLI: ≈ 3,10 $ geschätzt von 50,00 $ diesen Monat". */
export function usageSpendSentence(b: AgentBudget & { readonly name: string }): string {
  if (b.spent.unpriced.length > 0) {
    return t("kpi.priceUnknown", { agent: b.name, models: b.spent.unpriced.join(", ") });
  }
  return t("kpi.usageSpend", { agent: b.name, spent: spentOf(b) });
}

/** The usage tile's figure of one agent: "≈ 3,10 $", or "price unknown". */
export function usageSpendFigure(b: AgentBudget): string {
  if (b.spent.unpriced.length > 0) return t("kpi.priceUnknownShort");
  return spendShort(b.spent.usd, b.spent.estimated);
}

/** The forecast tile's sentence: "Codex: budget lasts until 28 Nov (≈ 40 $ of 50 $)". */
export function budgetSentence(b: AgentBudget & { readonly name: string }, now: number): string {
  if (b.spent.unpriced.length > 0) {
    return t("kpi.priceUnknown", { agent: b.name, models: b.spent.unpriced.join(", ") });
  }
  const spent = spentOf(b);
  const f = b.forecast;
  if (f === null || f.kind === "unknown") {
    return t("kpi.budgetUnknown", { agent: b.name, spent });
  }
  if (f.kind === "enough") return t("kpi.budgetEnough", { agent: b.name, spent });
  if (f.at - now < MINUTE_MS) return t("kpi.budgetEmpty", { agent: b.name, spent });
  return t("kpi.budgetOut", { agent: b.name, day: formatDayMonth(new Date(f.at)), spent });
}

/** The forecast tile's short figure: "lasts", "until 28 Nov", "used up", or `null` for none. */
export function budgetFigure(b: AgentBudget, now: number): string | null {
  if (b.spent.unpriced.length > 0) return t("kpi.priceUnknownShort");
  const f = b.forecast;
  if (f === null || f.kind === "unknown") return null;
  if (f.kind === "enough") return t("kpi.budgetEnoughShort");
  if (f.at - now < MINUTE_MS) return t("kpi.forecastEmptyShort");
  return t("kpi.budgetUntilShort", { day: formatDayMonth(new Date(f.at)) });
}

/**
 * A short figure of a budget that counts only worker machines' runs (#1859), with their names in
 * front ("ubu: 12,10 $"), since the agent's icon alone stands for its limits here as well.
 */
export function onMachines(b: AgentBudget | undefined, figure: string): string {
  return b === undefined || b.here || b.machines.length === 0
    ? figure
    : t("kpi.onMachines", { machines: b.machines.join(", "), figure });
}
