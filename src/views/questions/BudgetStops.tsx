// Agents stopped at their monthly budget (#2373): one card per agent in "Fragen an mich" while the
// dispatcher starts nothing new for it. It names the spend and the date the stop ends by itself,
// and offers "Raise the budget" (Settings → AI with the agent's budget field in view) and
// "Continue this month" (the agent runs on until the month ends). The rule is `budgetStops` in
// core/apiBudget.ts, the same as the dispatcher's.

import { useEffect, useState } from "react";
import { agentSpend } from "../../core/agent";
import { AGENT_NAME } from "../../core/aiModels";
import { getSettings, saveSettings } from "../../core/api";
import {
  agentBillingOf,
  budgetStops,
  monthOf,
  withAgentBilling,
  type AgentSpendReply,
} from "../../core/apiBudget";
import type { AgentKind, Settings } from "../../core/types";
import { formatDate, formatUsd, t } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";

/** How often the cards read the spend and the settings again. */
const REFRESH_MS = 60_000;

export function BudgetStops() {
  const { openSettingsAt } = useRouter();
  const [settings, setSettings] = useState<Settings | null>(null);
  const [reply, setReply] = useState<AgentSpendReply | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [busy, setBusy] = useState<AgentKind | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const load = () => {
      const at = Date.now();
      Promise.all([getSettings(), agentSpend(monthOf(at).start)]).then(
        ([nextSettings, nextReply]) => {
          if (!live) return;
          setSettings(nextSettings);
          setReply(nextReply);
          setNow(at);
        },
        () => undefined,
      );
    };
    load();
    const timer = window.setInterval(load, REFRESH_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, []);

  const stops = budgetStops(reply, settings, now);
  if (settings === null || stops.length === 0) return null;

  const resume = (agent: AgentKind) => {
    setBusy(agent);
    setError(null);
    // Read the settings fresh: the card's copy may be up to a minute old, and saving it whole
    // would undo changes made meanwhile in Settings.
    getSettings()
      .then((fresh) => {
        const own = agentBillingOf(fresh, agent);
        return saveSettings(withAgentBilling(fresh, agent, { ...own, resumed_at: Date.now() }));
      })
      .then(
        (saved) => {
          setSettings(saved);
          setBusy(null);
        },
        (e: unknown) => {
          setError(t("assist.budgetStopFailed", { error: String(e) }));
          setBusy(null);
        },
      );
  };

  return (
    <section className="intake-bundle merge-blocks" data-testid="budget-stops">
      <ul className="intake-bundle__rows">
        {stops.map((stop) => {
          const agent = AGENT_NAME[stop.agent];
          return (
            <li
              className="merge-block"
              key={stop.agent}
              data-testid="budget-stop"
              data-agent={stop.agent}
            >
              <p className="merge-block__place" data-testid="budget-stop-title">
                {t("assist.budgetStopTitle", { agent })}
              </p>
              <p className="merge-block__cause" data-testid="budget-stop-body">
                {t("assist.budgetStopBody", {
                  agent,
                  spent: formatUsd(stop.spentUsd),
                  budget: formatUsd(stop.budgetUsd),
                  date: formatDate(new Date(stop.until)),
                })}
              </p>
              <div className="merge-block__actions">
                <Button
                  variant="primary"
                  onClick={() => {
                    openSettingsAt(`budget:${stop.agent}`);
                  }}
                  data-testid="budget-stop-raise"
                >
                  {t("assist.budgetStopRaise")}
                </Button>
                <Button
                  variant="secondary"
                  busy={busy === stop.agent}
                  onClick={() => {
                    resume(stop.agent);
                  }}
                  data-testid="budget-stop-resume"
                >
                  {t("assist.budgetStopResume")}
                </Button>
              </div>
            </li>
          );
        })}
      </ul>
      {error !== null && <ErrorBar message={error} testId="budget-stop-error" />}
    </section>
  );
}
