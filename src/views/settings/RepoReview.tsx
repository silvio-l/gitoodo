// Gitoodo's own review of the repository's worker pull requests before the merge (#2134,
// docs/orchestrator/pr-review.md), in the repository settings' section "Review": off, report only
// (default) or must pass; the level with what it takes in time and usage; the agent and its
// model. Every change saves at once (#935); the reply is what the core stored. Below them what
// the review used and its open pull requests with "Review again" (#2386, RepoReviewUsage).

import { useEffect, useState } from "react";
import { AGENT_NAME, modelLabel, stepModels } from "../../core/aiModels";
import {
  repoPrReview,
  setRepoPrReview,
  type PrReviewLevel,
  type PrReviewMode,
  type RepoPrReview,
} from "../../core/api";
import type { AgentKind } from "../../core/types";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Choices, ModelPick } from "./GeneralPages";
import { useModelCatalogs } from "./ModelSource";
import { RepoReviewUsage } from "./RepoReviewUsage";
import { SaveStatus, useInstantSave } from "./SaveStatus";

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly saved: RepoPrReview };

/** The agents a review can run on, as `pr_review::can_review` in the core. */
const REVIEW_AGENTS: readonly AgentKind[] = ["claude_code", "codex", "gemini", "pi"];

const MODES: readonly PrReviewMode[] = ["off", "report", "require"];
const LEVELS: readonly PrReviewLevel[] = ["quick", "standard", "thorough"];

const MODE_LABELS = {
  off: "prReview.modeOff",
  report: "prReview.modeReport",
  require: "prReview.modeRequire",
} as const;
const MODE_HINTS = {
  off: "prReview.modeHintOff",
  report: "prReview.modeHintReport",
  require: "prReview.modeHintRequire",
} as const;
const LEVEL_LABELS = {
  quick: "prReview.levelQuick",
  standard: "prReview.levelStandard",
  thorough: "prReview.levelThorough",
} as const;
const LEVEL_HINTS = {
  quick: "prReview.levelHintQuick",
  standard: "prReview.levelHintStandard",
  thorough: "prReview.levelHintThorough",
} as const;

/** The value of the agent choice: "" follows the worker's agent. */
type AgentChoice = AgentKind | "";

export function RepoReviewPanel({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [round, setRound] = useState(0);
  const save = useInstantSave();
  // The model lists of the installed CLIs; the choice shows them once they arrive.
  useModelCatalogs();
  useEffect(() => {
    let live = true;
    repoPrReview(account, repo).then(
      (saved) => {
        if (live) setLoaded({ state: "ready", saved });
      },
      () => {
        if (live) setLoaded({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  if (loaded.state === "loading")
    return (
      <p className="settings-switch__hint" role="status" data-testid={`${testId}-loading`}>
        {t("repoDetail.optionsLoading")}
      </p>
    );
  if (loaded.state === "failed")
    return (
      <ErrorBar
        message={t("settings.loadFailed")}
        actionLabel={t("settings.retry")}
        onAction={() => {
          setLoaded({ state: "loading" });
          setRound((n) => n + 1);
        }}
        testId={`${testId}-load-error`}
      />
    );

  const saved = loaded.saved;
  const store = (next: RepoPrReview) => {
    const before = saved;
    // Shown at once; the stored reply replaces it.
    setLoaded({ state: "ready", saved: next });
    save.run("review", () =>
      setRepoPrReview(account, repo, next).then(
        (stored) => {
          setLoaded({ state: "ready", saved: stored });
        },
        (err: unknown) => {
          setLoaded({ state: "ready", saved: before });
          throw err;
        },
      ),
    );
  };
  const agent: AgentChoice = saved.agent ?? "";
  const models = saved.agent === null ? [] : stepModels("orchestrator", saved.agent);
  return (
    <div className="repo-options" data-testid={testId}>
      <div className="settings-step__agent" data-testid={`${testId}-mode`}>
        <p className="settings-status">{t("prReview.modeLabel")}</p>
        <Choices
          page="repo-review-mode"
          name={t("prReview.modeLabel")}
          options={MODES.map((mode) => ({ value: mode, label: t(MODE_LABELS[mode]) }))}
          current={saved.mode}
          disabled={false}
          onPick={(mode) => {
            if (mode !== saved.mode) store({ ...saved, mode });
          }}
        />
        <p className="settings-step__note" data-testid={`${testId}-mode-hint`}>
          {t(MODE_HINTS[saved.mode])}
        </p>
      </div>
      {saved.mode !== "off" && (
        <>
          <div className="settings-step__agent" data-testid={`${testId}-level`}>
            <p className="settings-status">{t("prReview.levelLabel")}</p>
            <Choices
              page="repo-review-level"
              name={t("prReview.levelLabel")}
              options={LEVELS.map((level) => ({ value: level, label: t(LEVEL_LABELS[level]) }))}
              current={saved.level}
              disabled={false}
              onPick={(level) => {
                if (level !== saved.level) store({ ...saved, level });
              }}
            />
            <p className="settings-step__note" data-testid={`${testId}-level-hint`}>
              {t(LEVEL_HINTS[saved.level])}
            </p>
            <p className="settings-step__note" data-testid={`${testId}-usage`}>
              {t("prReview.usageNote")}
            </p>
          </div>
          <div className="settings-step__agent" data-testid={`${testId}-agent`}>
            <p className="settings-status">{t("prReview.agentLabel")}</p>
            <Choices<AgentChoice>
              page="repo-review-agent"
              name={t("prReview.agentLabel")}
              pairs
              options={[
                { value: "", label: t("prReview.agentFollows") },
                ...REVIEW_AGENTS.map((kind) => ({ value: kind, label: AGENT_NAME[kind] })),
              ]}
              current={agent}
              disabled={false}
              onPick={(value) => {
                const next = value === "" ? null : value;
                // A model belongs to its agent: another agent starts on its worker model.
                if (next !== saved.agent) store({ ...saved, agent: next, model: null });
              }}
            />
            <p className="settings-step__note">{t("prReview.agentHint")}</p>
          </div>
          {saved.agent !== null && models.length > 0 && (
            <div className="settings-step__agent" data-testid={`${testId}-model`}>
              <p className="settings-status">{t("prReview.modelLabel")}</p>
              <ModelPick
                page="repo-review-model"
                name={t("prReview.modelLabel")}
                options={[
                  {
                    value: "",
                    label: t("prReview.modelFollows", { agent: AGENT_NAME[saved.agent] }),
                  },
                  ...models.map((model) => ({ value: model, label: modelLabel(model) })),
                ]}
                current={saved.model ?? ""}
                disabled={false}
                onPick={(model) => {
                  const next = model === "" ? null : model;
                  if (next !== saved.model) store({ ...saved, model: next });
                }}
              />
            </div>
          )}
          <p className="settings-switch__hint" data-testid={`${testId}-instructions`}>
            {t("prReview.instructions")}
          </p>
          <RepoReviewUsage account={account} repo={repo} testId={`${testId}-spent`} />
        </>
      )}
      <SaveStatus
        state={save.state}
        onRetry={save.retry}
        testId={testId}
        message={t("prReview.failed")}
      />
    </div>
  );
}
