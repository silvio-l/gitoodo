import { useEffect, useState } from "react";
import { setUsageConsent, usageConsent } from "../../core/usage";
import { t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Switch } from "./GeneralPages";

const MEASURED: readonly MessageKey[] = [
  "usage.measuredSteps",
  "usage.measuredFeatures",
  "usage.measuredMilestones",
  "usage.measuredContext",
];

const NEVER: readonly MessageKey[] = [
  "usage.neverContent",
  "usage.neverNames",
  "usage.neverTokens",
  "usage.neverHosts",
];

/** What the usage statistics measure and what they never do (docs/privacy.md). */
export function UsageDetails({ testId }: { readonly testId: string }) {
  return (
    <details className="usage-details" data-testid={testId}>
      <summary data-testid={`${testId}-toggle`}>{t("usage.detailsSummary")}</summary>
      <p className="settings-page__hint">{t("usage.measuredTitle")}</p>
      <ul className="usage-details__list">
        {MEASURED.map((key) => (
          <li key={key}>{t(key)}</li>
        ))}
      </ul>
      <p className="settings-page__hint">{t("usage.neverTitle")}</p>
      <ul className="usage-details__list">
        {NEVER.map((key) => (
          <li key={key}>{t(key)}</li>
        ))}
      </ul>
      <p className="settings-page__hint">{t("usage.detailsHow")}</p>
    </details>
  );
}

/**
 * Usage statistics switch. It carries the entry's label ("Usage statistics"), so a search hit lands
 * on a control of the same name (#1328); the invitation to help leads its hint. The choice lives
 * with the install, not in the settings file, so it is never exported, imported or backed up. Switching off stops sending at once and deletes the
 * install ID and everything still queued. The default (on) applies when onboarding finishes; an
 * install without a stored choice sends nothing, so the switch shows it as off.
 */
export function UsageRow() {
  const [on, setOn] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let live = true;
    usageConsent().then(
      (stored) => {
        if (live) setOn(stored === true);
      },
      () => {
        if (live) setOn(false);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  const change = (next: boolean) => {
    const before = on;
    setOn(next);
    setBusy(true);
    setFailed(false);
    setUsageConsent(next).then(
      () => {
        setBusy(false);
      },
      () => {
        setOn(before);
        setBusy(false);
        setFailed(true);
      },
    );
  };
  return (
    <li className="settings-toggle" data-testid="settings-usage">
      <Switch
        testId="settings-usage-switch"
        label={t("usage.row")}
        hint={
          <>
            <span className="usage-row__lead">{t("usage.switchLabel")}</span>
            {t("usage.switchHint")}
          </>
        }
        checked={on === true}
        disabled={busy || on === null}
        onChange={change}
      />
      <UsageDetails testId="settings-usage-details" />
      {failed && <ErrorBar message={t("usage.saveFailed")} testId="settings-usage-error" />}
    </li>
  );
}
