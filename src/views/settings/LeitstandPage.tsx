// Overview settings (#196): label mapping per account and the default stale threshold; a repo's
// own threshold is in its repository settings (#926).
// Every change saves through `save_settings`; the core rebuilds the overview on the next poll.

import { useMemo, useState } from "react";
import type { AccountConfig, IssueState, Settings, StaleConfig } from "../../core/types";
import { t, tp, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { useKnownLabels } from "../../state/candidates";
import { Picker } from "../../ui/Picker";
import { AdvancedSection } from "./AdvancedSection";
import { Page, useSave, type PageProps } from "./GeneralPages";
import { SaveStatus, useTextCommit } from "./SaveStatus";
import {
  MAX_STALE_DAYS,
  STANDARD_LABELS,
  WORKFLOW_LABELS,
  STATUSES,
  labelsFor,
  overrideCount,
  parseDays,
  setStatusLabels,
  staleOf,
  withMapping,
} from "./leitstand";
import { scopeId } from "./model";
import { Input } from "../../ui/Input";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";
import { SectionHeader } from "../../ui/SectionHeader";

const STATUS_NAMES: Readonly<Record<IssueState, MessageKey>> = {
  open: "dashboard.statusOpen",
  in_progress: "dashboard.statusInProgress",
  in_review: "dashboard.statusInReview",
  blocked: "dashboard.statusBlocked",
  needs_user: "dashboard.statusNeedsUser",
};

/** Value of the settings row: the global threshold and the number of repo overrides. */
export function leitstandLabel(settings: Settings): string {
  const stale = staleOf(settings);
  const days = tp("settings.leitstandValue", stale.days);
  const overrides = overrideCount(stale);
  return overrides === 0 ? days : `${days} · ${tp("settings.leitstandOverrides", overrides)}`;
}

/** Own labels of one status for one account, chosen from its repos (#728); saved at once. */
function StatusLabelsField({
  testId,
  status,
  labels,
  account,
  disabled,
  onCommit,
}: {
  readonly testId: string;
  readonly status: IssueState;
  readonly labels: readonly string[];
  readonly account: string;
  readonly disabled: boolean;
  readonly onCommit: (labels: string[]) => void;
}) {
  const extra = useMemo(
    () =>
      [...new Set([STANDARD_LABELS[status], WORKFLOW_LABELS[status]])].map((value) => ({
        value,
        group: "standard" as const,
      })),
    [status],
  );
  const accounts = useMemo(() => [account], [account]);
  const known = useKnownLabels(accounts, extra);
  return (
    <div className="settings-labels wizard-field" data-testid={testId}>
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {t(STATUS_NAMES[status])}
      </label>
      <Picker
        id={`${testId}-input`}
        testId={`${testId}-picker`}
        look="label"
        multiple
        values={labels}
        options={known.options}
        loading={known.loading}
        failed={known.failed}
        placeholder={t("picker.placeholderLabels")}
        disabled={disabled}
        describedBy={`${testId}-hint`}
        onChange={onCommit}
      />
      <span className="wizard-hint" id={`${testId}-hint`} data-testid={`${testId}-recommended`}>
        {t("settings.leitstandRecommended")} <code>{STANDARD_LABELS[status]}</code>,{" "}
        {t("settings.leitstandWorkflow")} <code>{WORKFLOW_LABELS[status]}</code>
      </span>
    </div>
  );
}

/**
 * Days field (#935): saves a whole number in range after a pause in typing, on blur or Enter.
 * Blank saves `null` where that is allowed (a repo then follows the default), otherwise it
 * restores the stored value. An invalid number stays in the field with the reason below it.
 */
export function DaysField({
  testId,
  label,
  hint,
  days,
  placeholder,
  onCommit,
}: {
  readonly testId: string;
  readonly label: string;
  readonly hint?: string;
  readonly days: number | null;
  /** Shown when blank; a blank field is only allowed when given. */
  readonly placeholder?: number;
  readonly onCommit: (days: number | null) => void;
}) {
  const [invalid, setInvalid] = useState(false);
  const field = useTextCommit({
    stored: days === null ? "" : String(days),
    onCommit: (text) => {
      const parsed = parseDays(text);
      if (parsed === "invalid") {
        setInvalid(true);
        return "refused";
      }
      setInvalid(false);
      if ((parsed === null && placeholder === undefined) || parsed === days) return "unchanged";
      onCommit(parsed);
      return "saved";
    },
  });
  const described = [
    hint === undefined ? null : `${testId}-hint`,
    invalid ? `${testId}-error` : null,
  ]
    .filter((id) => id !== null)
    .join(" ");
  return (
    <div className="leitstand-days">
      <label className="leitstand-days__text" htmlFor={`${testId}-input`}>
        <span className="list-row__label">{label}</span>
        {hint !== undefined && (
          <span className="settings-switch__hint" id={`${testId}-hint`}>
            {hint}
          </span>
        )}
      </label>
      <span className="leitstand-days__field">
        <Input
          id={`${testId}-input`}
          className="leitstand-days__input"
          type="text"
          inputMode="numeric"
          autoComplete="off"
          maxLength={String(MAX_STALE_DAYS).length}
          placeholder={placeholder === undefined ? undefined : String(placeholder)}
          value={field.value}
          aria-invalid={invalid}
          aria-describedby={described === "" ? undefined : described}
          onChange={(e) => {
            setInvalid(false);
            field.onChange(e.target.value);
          }}
          onBlur={field.onBlur}
          onKeyDown={field.onKeyDown}
          data-testid={`${testId}-input`}
        />
        <span className="leitstand-days__unit" aria-hidden="true">
          {t("settings.leitstandDays")}
        </span>
      </span>
      {invalid && (
        <span className="leitstand-days__error" id={`${testId}-error`} role="alert">
          {t("settings.leitstandDaysInvalid", { max: MAX_STALE_DAYS })}
        </span>
      )}
    </div>
  );
}

/** Mapping editor: one field per status with the account's own labels. */
function AccountMapping({
  account,
  settings,
  busy,
  onSave,
}: {
  readonly account: AccountConfig;
  readonly settings: Settings;
  readonly busy: boolean;
  readonly onSave: (settings: Settings) => void;
}) {
  const testId = `settings-leitstand-mapping-${scopeId(account.id)}`;
  const mapping = settings.status_mapping?.[account.id];
  return (
    <section className="settings-section" aria-labelledby={`${testId}-title`} data-testid={testId}>
      <SectionHeader
        title={t("settings.leitstandMapping", { account: account.label })}
        id={`${testId}-title`}
      />
      <Card as="ul">
        {STATUSES.map((status) => {
          const labels = labelsFor(mapping, status);
          return (
            <li key={status}>
              <StatusLabelsField
                testId={`${testId}-${scopeId(status)}`}
                status={status}
                labels={labels}
                account={account.id}
                disabled={busy}
                onCommit={(next) => {
                  onSave(withMapping(settings, account.id, setStatusLabels(mapping, status, next)));
                }}
              />
            </li>
          );
        })}
      </Card>
    </section>
  );
}

export function LeitstandPage({ settings, onSaved, onBack }: PageProps) {
  const { accounts } = useSync();
  const { busy, state, save, retry } = useSave(onSaved);
  const stale = staleOf(settings);
  const saveStale = (next: StaleConfig) => {
    save({ ...settings, stale: next });
  };
  return (
    <Page
      page="leitstand"
      title={t("settings.leitstand")}
      hint={t("settings.leitstandHint")}
      onBack={onBack}
    >
      <section
        className="settings-section"
        aria-labelledby="settings-leitstand-stale-title"
        data-testid="settings-leitstand-stale"
      >
        <SectionHeader title={t("settings.leitstandStale")} id="settings-leitstand-stale-title" />
        <Card as="ul">
          <li className="leitstand-repo">
            <DaysField
              testId="settings-leitstand-stale-days"
              label={t("repoSettings.staleDefault")}
              hint={t("settings.leitstandStaleHint")}
              days={stale.days}
              onCommit={(days) => {
                if (days !== null) saveStale({ ...stale, days });
              }}
            />
          </li>
        </Card>
        {/* Own values per repository live in its settings (#926); here only how many there are. */}
        {overrideCount(stale) > 0 && (
          <p className="settings-switch__hint" data-testid="settings-leitstand-overrides">
            {tp("repoSettings.staleOverrides", overrideCount(stale))}
          </p>
        )}
      </section>
      {accounts.length === 0 && (
        <EmptyState data-testid="settings-leitstand-none">{t("settings.accountsNone")}</EmptyState>
      )}
      {accounts.length > 0 && (
        <AdvancedSection testId="settings-leitstand-advanced">
          <p className="settings-page__hint" data-testid="settings-leitstand-mapping-hint">
            {t("settings.leitstandMappingHint")}
          </p>
          {accounts.map((account) => (
            <AccountMapping
              key={account.id}
              account={account}
              settings={settings}
              busy={busy}
              onSave={save}
            />
          ))}
        </AdvancedSection>
      )}
      <SaveStatus state={state} onRetry={retry} testId="settings-leitstand" />
    </Page>
  );
}
