import { useEffect, useState } from "react";
import { AGENT_NAME, modelLabel, stepModels } from "../../core/aiModels";
import { getWorkerModelRules } from "../../core/api";
import type { AiConfig, WorkerModelRules, WorkerModelTable } from "../../core/types";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { SectionHeader } from "../../ui/SectionHeader";
import { useModelCatalogs } from "./ModelSource";
import "./WorkerModelRulesSection.css";

const ID = "settings-worker-model-rules";
const agents = ["claude_code", "codex", "gemini", "antigravity"] as const;
const labels = {
  size_s: "size:s",
  size_m: "size:m",
  size_l: "size:l",
  ui: "area:ui",
  docs: "type:docs",
} satisfies Record<keyof WorkerModelRules, string>;

export function WorkerModelRulesSection({
  ai,
  busy,
  onChange,
}: {
  readonly ai: AiConfig;
  readonly busy: boolean;
  readonly onChange: (rules: WorkerModelTable) => void;
}) {
  useModelCatalogs();
  const [inherited, setInherited] = useState<WorkerModelTable | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (ai.worker_model_rules !== undefined) return;
    let live = true;
    getWorkerModelRules().then(
      (table) => {
        if (live) {
          setInherited(table);
          setFailed(false);
        }
      },
      () => {
        if (live) {
          setInherited(null);
          setFailed(true);
        }
      },
    );
    return () => {
      live = false;
    };
  }, [ai.worker_model_rules, ai.models, ai.triage?.small_task_model, attempt]);
  const table = ai.worker_model_rules ?? inherited;
  return (
    <section className="settings-section" aria-labelledby={`${ID}-title`} data-testid={ID}>
      <SectionHeader title={t("agentsPage.rulesTitle")} id={`${ID}-title`} />
      <p className="settings-page__hint">{t("agentsPage.rulesHint")}</p>
      {failed && table === null && (
        <ErrorBar
          testId={`${ID}-error`}
          message={t("settings.loadFailed")}
          actionLabel={t("settings.retry")}
          onAction={() => {
            setAttempt(attempt + 1);
          }}
        />
      )}
      {table !== null &&
        agents.map((agent) => {
          const models = stepModels("orchestrator", agent);
          return (
            <fieldset className="worker-rule-row" key={agent} data-testid={`${ID}-${agent}`}>
              <legend>{AGENT_NAME[agent]}</legend>
              {(Object.keys(labels) as (keyof WorkerModelRules)[]).map((key) => {
                const value = table[agent][key];
                return (
                  <label key={key}>
                    <span dir="ltr">{labels[key]}</span>
                    <select
                      className="input"
                      value={value}
                      disabled={busy}
                      data-testid={`${ID}-${agent}-${key}`}
                      onChange={(e) => {
                        onChange({ ...table, [agent]: { ...table[agent], [key]: e.target.value } });
                      }}
                    >
                      <option value="">{t("agentsPage.rulesDefault")}</option>
                      {value && !models.includes(value) && (
                        <option disabled value={value}>
                          {value}
                        </option>
                      )}
                      {models.map((id) => (
                        <option key={id} value={id}>
                          {modelLabel(id)}
                        </option>
                      ))}
                    </select>
                  </label>
                );
              })}
            </fieldset>
          );
        })}
    </section>
  );
}
