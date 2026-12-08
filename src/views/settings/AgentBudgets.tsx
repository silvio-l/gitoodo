// Billing and monthly budget of the coding agents on the AI page (#1713): per agent whether its
// login here is billed by subscription or by API key (read from its login files, the person may
// set it), and for an API key a budget in US dollars per calendar month. The overview projects
// the month's cost against it; with "stop at the budget" on, the agent starts nothing new once
// the month costs the budget (#2373). A worker
// machine whose login is billed otherwise is named under the agent (#1859), and one that reports
// no spend (an older build) is named once below.

import { useEffect, useId, useState } from "react";
import { agentSpend } from "../../core/agent";
import { AGENT_NAME, AGENTS } from "../../core/aiModels";
import {
  agentBillingOf,
  billingElsewhere,
  billingOf,
  monthOf,
  parseBudget,
  periodSpend,
  runBilling,
  unreportedMachines,
  withAgentBilling,
  type AgentSpendReply,
  type BillingMode,
  type DetectedBilling,
} from "../../core/apiBudget";
import { PRICE_LIST_VERSION } from "../../core/priceList";
import type { AgentKind, Settings } from "../../core/types";
import { formatDate, t, type MessageKey } from "../../i18n";
import { spendText } from "../overview/budgetText";
import { Card } from "../../ui/Card";
import { Input } from "../../ui/Input";
import { Choices, SubSection, Switch } from "./GeneralPages";

const MODES: readonly BillingMode[] = ["auto", "subscription", "api_key"];

const DETECTED: Readonly<Record<DetectedBilling, MessageKey>> = {
  subscription: "assist.billingSubscription",
  api_key: "assist.billingApiKey",
  unknown: "assist.billingUnknown",
};

/** The price list's date in the current language. */
function priceDate(): string {
  const [y, m, d] = PRICE_LIST_VERSION.split("-").map(Number);
  return formatDate(new Date(y ?? 2026, (m ?? 1) - 1, d ?? 1));
}

/** The budget field: saved on Enter or when it loses focus; an empty field removes the budget. */
function BudgetField({
  agent,
  cents,
  disabled,
  onSave,
}: {
  readonly agent: AgentKind;
  readonly cents: number | undefined;
  readonly disabled: boolean;
  readonly onSave: (cents: number | null) => void;
}) {
  const id = useId();
  const stored = cents === undefined ? "" : String(cents / 100);
  const [draft, setDraft] = useState(stored);
  const [invalid, setInvalid] = useState(false);
  const [shown, setShown] = useState(stored);
  if (shown !== stored) {
    setShown(stored);
    setDraft(stored);
  }
  const commit = () => {
    const parsed = parseBudget(draft);
    if (parsed === undefined) {
      setInvalid(true);
      return;
    }
    setInvalid(false);
    if ((parsed ?? undefined) !== cents) onSave(parsed);
  };
  const testId = `settings-aiAssist-budget-${agent}`;
  return (
    <div className="wizard-field">
      <label className="wizard-label" htmlFor={id}>
        {t("assist.budgetLabel")}
      </label>
      <Input
        id={id}
        type="text"
        inputMode="decimal"
        autoComplete="off"
        value={draft}
        placeholder={t("assist.budgetPlaceholder")}
        readOnly={disabled}
        aria-invalid={invalid}
        aria-describedby={`${id}-hint`}
        onChange={(e) => {
          setDraft(e.target.value);
          setInvalid(false);
        }}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
        }}
        data-testid={`${testId}-input`}
      />
      <span
        className={invalid ? "wizard-hint wizard-hint--problem" : "wizard-hint"}
        id={`${id}-hint`}
        data-testid={`${testId}-hint`}
      >
        {invalid ? t("assist.budgetInvalid") : t("assist.budgetHint")}
      </span>
    </div>
  );
}

export function AgentBudgets({
  settings,
  disabled,
  save,
}: {
  readonly settings: Settings;
  readonly disabled: boolean;
  readonly save: (next: Settings) => void;
}) {
  const [reply, setReply] = useState<AgentSpendReply | null>(null);
  // The month the page opened in; the page shows its cost so far.
  const [month] = useState(() => monthOf(Date.now()));
  useEffect(() => {
    let live = true;
    agentSpend(month.start).then(
      (next) => {
        if (live) setReply(next);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [month]);
  const unreported = unreportedMachines(reply);
  return (
    <SubSection
      id="aiAssist-billing"
      title={t("assist.billingTitle")}
      hint={t("assist.billingHint", { date: priceDate() })}
    >
      <Card>
        {AGENTS.map((agent) => {
          const name = AGENT_NAME[agent];
          const own = agentBillingOf(settings, agent);
          const detected = reply?.billing.find((b) => b.agent === agent)?.detected ?? "unknown";
          const billing = billingOf(own.mode, detected);
          // Runs on worker machines count by the login there (#1859).
          const elsewhere = billingElsewhere(reply, agent, billing);
          const counted =
            reply?.runs.filter((r) => r.agent === agent && runBilling(r, billing) === "api_key") ??
            [];
          const keyed =
            billing === "api_key" ||
            elsewhere.some((m) => m.billing === "api_key") ||
            counted.some((r) => r.machine !== undefined);
          const spent = reply === null ? null : periodSpend(counted, agent, month.start, month.end);
          const testId = `settings-aiAssist-billing-${agent}`;
          return (
            <div className="settings-step" key={agent} data-testid={testId}>
              <p className="settings-status">{name}</p>
              <Choices
                page={`aiAssist-billing-${agent}`}
                name={t("assist.billingPick", { agent: name })}
                options={MODES.map((mode) => ({
                  value: mode,
                  label:
                    mode === "auto"
                      ? t("assist.billingAuto", { kind: t(DETECTED[detected]) })
                      : t(DETECTED[mode]),
                }))}
                current={own.mode ?? "auto"}
                disabled={disabled}
                onPick={(mode) => {
                  save(withAgentBilling(settings, agent, { ...own, mode }));
                }}
              />
              {elsewhere.length > 0 && (
                <p className="settings-step__note" data-testid={`${testId}-elsewhere`}>
                  {elsewhere
                    .map((m) =>
                      t("assist.billingElsewhere", {
                        machine: m.machine,
                        kind: t(DETECTED[m.billing]),
                      }),
                    )
                    .join(" · ")}
                </p>
              )}
              {keyed && (
                <>
                  <BudgetField
                    agent={agent}
                    cents={own.budget_cents}
                    disabled={disabled}
                    onSave={(cents) => {
                      // No budget is 0, which `withAgentBilling` leaves out.
                      save(withAgentBilling(settings, agent, { ...own, budget_cents: cents ?? 0 }));
                    }}
                  />
                  <Switch
                    testId={`settings-aiAssist-budget-stop-${agent}`}
                    label={t("assist.budgetStop")}
                    hint={t("assist.budgetStopHint", { agent: name })}
                    checked={own.stop_at_budget === true}
                    disabled={disabled}
                    onChange={(stop) => {
                      save(withAgentBilling(settings, agent, { ...own, stop_at_budget: stop }));
                    }}
                  />
                  {spent !== null && (
                    <p className="settings-step__note" data-testid={`${testId}-spent`}>
                      {spent.unpriced.length > 0
                        ? t("assist.billingUnpriced", { models: spent.unpriced.join(", ") })
                        : t("assist.billingSpent", {
                            spent: spendText(spent.usd, spent.estimated),
                          })}
                    </p>
                  )}
                </>
              )}
            </div>
          );
        })}
        {(reply?.machines?.length ?? 0) > 0 && (
          <div className="settings-step" data-testid="settings-aiAssist-billing-machines">
            <p className="settings-step__note">{t("assist.billingMachinesHint")}</p>
            {unreported.length > 0 && (
              <p className="settings-step__note" data-testid="settings-aiAssist-billing-unreported">
                {t("assist.billingUnreported", { machines: unreported.join(", ") })}
              </p>
            )}
          </div>
        )}
      </Card>
    </SubSection>
  );
}
