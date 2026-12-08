// Triage on the AI page (docs/orchestrator/triage.md): the model each agent triages new issues
// with, the built-in rules and the user's own rules for all repositories, the calls per
// repository and day (#1471), and whether a task triaged small runs on a smaller worker model.
// Self-contained, so the page around it can change without touching it.

import { AGENT_NAME, modelLabel } from "../../core/aiModels";
import {
  dailyLimit,
  UNLIMITED_TRIAGE,
  limitChoices,
  recommendedTriageModel,
  smallTaskModel,
  TRIAGE_AGENTS,
  triageModel,
  triageModels,
  triageRules,
  withDailyLimit,
  withSmallTaskModel,
  withTriageModel,
  withTriageRules,
} from "../../core/triage";
import type { AiConfig } from "../../core/types";
import { formatCount, t } from "../../i18n";
import { Choices, ModelPick, Switch } from "./GeneralPages";
import { useModelCatalogs } from "./ModelSource";
import { BuiltInTriageRules, TriageRulesField } from "./TriageRules";

export function TriageItem({
  ai,
  disabled,
  onChange,
}: {
  readonly ai: AiConfig;
  readonly disabled: boolean;
  readonly onChange: (ai: AiConfig) => void;
}) {
  const id = "settings-aiAssist-triage";
  // The lists of the installed CLIs; the choices show them once they arrive.
  useModelCatalogs();
  return (
    <div className="settings-step" data-testid={id}>
      <p className="settings-status">{t("triage.title")}</p>
      <p className="settings-step__note">{t("triage.hint")}</p>
      {TRIAGE_AGENTS.map((kind) => {
        const name = AGENT_NAME[kind];
        const recommended = recommendedTriageModel(kind);
        return (
          <div className="settings-step__agent" key={kind} data-testid={`${id}-${kind}`}>
            <p className="settings-step__note">{t("triage.modelOn", { agent: name })}</p>
            <ModelPick
              page={`aiAssist-triage-${kind}`}
              name={t("triage.modelOn", { agent: name })}
              options={triageModels(kind).map((model) => ({
                value: model,
                label:
                  model === recommended
                    ? t("assist.modelRecommended", { model: modelLabel(model) })
                    : modelLabel(model),
              }))}
              current={triageModel(ai, kind)}
              disabled={disabled}
              onPick={(model) => {
                onChange(withTriageModel(ai, kind, model));
              }}
            />
          </div>
        );
      })}
      <BuiltInTriageRules testId={`${id}-builtin`} />
      <TriageRulesField
        testId={`${id}-rules`}
        label={t("triage.ownLabel")}
        hint={t("triage.ownHint")}
        stored={triageRules(ai)}
        disabled={disabled}
        onCommit={(rules) => {
          onChange(withTriageRules(ai, rules));
        }}
      >
        <span className="wizard-hint" data-testid={`${id}-rules-model`}>
          {t("triage.ownModelHint")}
        </span>
      </TriageRulesField>
      <div className="settings-step__agent" data-testid={`${id}-limit`}>
        <p className="settings-step__note">{t("triage.limitLabel")}</p>
        <Choices
          page="aiAssist-triage-limit"
          name={t("triage.limitLabel")}
          options={limitChoices(dailyLimit(ai)).map((limit) => ({
            value: limit,
            label: limit === UNLIMITED_TRIAGE ? t("triage.limitUnlimited") : formatCount(limit),
          }))}
          current={dailyLimit(ai)}
          disabled={disabled}
          onPick={(limit) => {
            onChange(withDailyLimit(ai, limit));
          }}
        />
        <p className="settings-step__note">{t("triage.limitHint")}</p>
      </div>
      {ai.worker_model_rules === undefined && (
        <Switch
          testId={`${id}-small`}
          label={t("triage.smallLabel")}
          hint={t("triage.smallHint")}
          checked={smallTaskModel(ai)}
          disabled={disabled}
          onChange={(on) => {
            onChange(withSmallTaskModel(ai, on));
          }}
        />
      )}
    </div>
  );
}
