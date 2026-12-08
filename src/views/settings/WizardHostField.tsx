import { t } from "../../i18n";
import { fieldDescribedBy } from "../../ui/field";
import { hostRefused, type WizardState } from "./wizard";
import { Input } from "../../ui/Input";

/** Id of the step-1 error message; the address field points at it while the address is refused. */
export const HOST_ERROR_MESSAGE_ID = "wizard-host-error-message";

/**
 * Address field of the wizard's first step. The error bar stays above "Next" so nothing jumps;
 * while the address itself is refused, the field is marked and described by that error.
 */
export function WizardHostField({
  state,
  onChange,
}: {
  readonly state: WizardState;
  readonly onChange: (baseUrl: string) => void;
}) {
  const refused = hostRefused(state);
  return (
    <label className="wizard-field">
      <span className="wizard-label" id="wizard-host-label">
        {t("settings.hostLabel")}
      </span>
      <Input
        type="url"
        inputMode="url"
        autoComplete="off"
        spellCheck={false}
        placeholder={t("settings.hostPlaceholder")}
        value={state.baseUrl}
        onChange={(e) => {
          onChange(e.target.value);
        }}
        // The hint sits inside the label but is the description, not part of the name (#1163):
        // VoiceOver read it twice.
        aria-labelledby="wizard-host-label"
        aria-invalid={refused}
        aria-describedby={fieldDescribedBy(
          "wizard-host-hint",
          refused ? HOST_ERROR_MESSAGE_ID : undefined,
        )}
        data-testid="wizard-host"
      />
      <span className="wizard-hint" id="wizard-host-hint">
        {t("settings.hostHint")}
      </span>
    </label>
  );
}
