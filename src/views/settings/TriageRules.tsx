// Triage's rules on the settings pages (docs/orchestrator/triage.md, "Own rules"): the built-in
// rules in readable form, translated (the model's own English text stays in
// crates/core/src/triage/prompt.rs), and the field for the user's own rules, once for all
// repositories on the AI page and once per repository in its Workers settings. The text saves by
// itself after a pause and on leaving the field (#935); a text over the limit stays as typed and
// is not saved.

import { useId, type ReactNode } from "react";
import { BUILT_IN_RULES, rulesLength, TRIAGE_RULES_MAX } from "../../core/triage";
import { formatCount, t } from "../../i18n";
import { fieldDescribedBy } from "../../ui/field";
import { AdvancedSection } from "./AdvancedSection";
import { useTextCommit } from "./SaveStatus";
import "./TriageRules.css";

/** The built-in rules, collapsed: each code the model answers with and what it means. */
export function BuiltInTriageRules({ testId }: { readonly testId: string }) {
  return (
    <AdvancedSection testId={testId} label={t("triage.rulesTitle")}>
      <p className="settings-step__note">{t("triage.rulesIntro")}</p>
      {BUILT_IN_RULES.map((group) => (
        <div className="triage-rules__group" key={group.group}>
          <p className="triage-rules__heading">{t(group.group)}</p>
          <dl className="triage-rules__list">
            {group.rules.map((rule) => (
              <div className="triage-rules__rule" key={rule.code}>
                <dt>
                  <code lang="en">{rule.code}</code>
                </dt>
                <dd>{t(rule.text)}</dd>
              </div>
            ))}
          </dl>
        </div>
      ))}
    </AdvancedSection>
  );
}

/** Whether `text` can be saved as own rules: not longer than the core takes. */
export function rulesFit(text: string): boolean {
  return rulesLength(text) <= TRIAGE_RULES_MAX;
}

/** The field for own triage rules; `onCommit` gets the text to store. */
export function TriageRulesField({
  testId,
  label,
  hint,
  stored,
  disabled,
  onCommit,
  children,
}: {
  readonly testId: string;
  readonly label: string;
  readonly hint: string;
  readonly stored: string;
  readonly disabled: boolean;
  readonly onCommit: (rules: string) => void;
  /** Below the hint, e.g. where the model is chosen. */
  readonly children?: ReactNode;
}) {
  const ids = useId();
  const edit = useTextCommit({
    stored,
    multiline: true,
    onCommit: (typed) => {
      if (!rulesFit(typed)) return "refused";
      if (typed.trim() === stored.trim()) return "unchanged";
      onCommit(typed);
      return "saved";
    },
  });
  const count = rulesLength(edit.value);
  const over = count > TRIAGE_RULES_MAX;
  const textId = `${ids}-text`;
  const errorId = over ? `${ids}-error` : undefined;
  return (
    <div className="wizard-field triage-rules" data-testid={testId}>
      <label className="wizard-label" htmlFor={textId}>
        {label}
      </label>
      <textarea
        id={textId}
        className="input triage-rules__text"
        rows={Math.min(Math.max(edit.value.split("\n").length, 3), 10)}
        value={edit.value}
        placeholder={t("triage.ownPlaceholder")}
        disabled={disabled}
        aria-invalid={over ? true : undefined}
        aria-describedby={fieldDescribedBy(`${ids}-hint ${ids}-count`, errorId)}
        onChange={(event) => {
          edit.onChange(event.target.value);
        }}
        onBlur={edit.onBlur}
        data-testid={`${testId}-text`}
      />
      <div className="triage-rules__meta">
        {over ? (
          <span
            className="wizard-hint wizard-hint--problem"
            id={errorId}
            role="alert"
            data-testid={`${testId}-error`}
          >
            {t("triage.ownTooLong", { max: formatCount(TRIAGE_RULES_MAX) })}
          </span>
        ) : (
          <span />
        )}
        <span
          id={`${ids}-count`}
          className={`triage-rules__count${over ? " triage-rules__count--over" : ""}`}
          data-testid={`${testId}-count`}
        >
          {t("triage.ownCount", {
            count: formatCount(count),
            max: formatCount(TRIAGE_RULES_MAX),
          })}
        </span>
      </div>
      <span className="wizard-hint" id={`${ids}-hint`}>
        {hint}
      </span>
      {children}
    </div>
  );
}
