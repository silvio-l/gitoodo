// The agents billed by API key with their month's cost and budget (#1713), for the usage and
// forecast tiles: the runs the dispatcher recorded since the start of last month (the pace of the
// last month blends into the projection) and the billing settings, read when the overview opens
// and again every five minutes. A failed read leaves the tiles as they were without it.

import { useEffect, useState } from "react";
import { agentSpend } from "../../core/agent";
import { getSettings } from "../../core/api";
import { apiBudgets, monthOf, type AgentBudget } from "../../core/apiBudget";

const REFRESH_MS = 5 * 60_000;

/** Empty until the first answer and in direct mode (`enabled` off: no dispatcher records runs). */
export function useApiBudgets(now: number, enabled: boolean): readonly AgentBudget[] {
  const round = Math.floor(now / REFRESH_MS);
  const [budgets, setBudgets] = useState<readonly AgentBudget[]>([]);
  useEffect(() => {
    if (!enabled) return;
    let current = true;
    const at = Date.now();
    const since = monthOf(monthOf(at).start - 1).start;
    Promise.all([agentSpend(since), getSettings()]).then(
      ([reply, settings]) => {
        if (current) setBudgets(apiBudgets(reply, settings, at));
      },
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [enabled, round]);
  return enabled ? budgets : [];
}
