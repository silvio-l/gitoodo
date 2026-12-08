import { useCallback, useEffect, useState } from "react";
import { agentList, type AgentList } from "../../core/agent";
import { AGENT_NAME, stepAgent } from "../../core/aiModels";
import { dispatcherSettings, getSettings } from "../../core/api";
import type { AgentKind } from "../../core/types";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { agentCheck, checkedAgent, type AgentCheck } from "./agentCheck";
import { poolAgents, poolShares } from "./workerPool";

/**
 * The worker agent's state (#714), read once and again on `recheck`: the worker agents with a
 * share (#963) and their headless programs from the existing agent list.
 */
export function useAgentCheck(): { readonly check: AgentCheck; readonly recheck: () => void } {
  const [agents, setAgents] = useState<readonly AgentKind[]>(["claude_code"]);
  const [list, setList] = useState<AgentList | null | "failed">(null);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let live = true;
    Promise.all([
      getSettings().catch(() => null),
      dispatcherSettings().catch(() => null),
      agentList(),
    ]).then(
      ([settings, dispatcher, found]) => {
        if (!live) return;
        const lead = stepAgent(settings?.ai, "orchestrator");
        setAgents(dispatcher === null ? [lead] : poolAgents(poolShares(dispatcher.form, lead)));
        setList(found);
      },
      () => {
        if (live) setList("failed");
      },
    );
    return () => {
      live = false;
    };
  }, [round]);
  const recheck = useCallback(() => {
    setList(null);
    setRound((r) => r + 1);
  }, []);
  return { check: agentCheck(list, checkedAgent(list, agents)), recheck };
}

/**
 * The precheck line (#714): the agent is ready, or what is missing with the one command that
 * fixes it and a way to check again. The store build runs no agent and shows nothing.
 */
export function AgentCheckPanel({
  check,
  onRecheck,
  testId,
}: {
  readonly check: AgentCheck;
  readonly onRecheck: () => void;
  readonly testId: string;
}) {
  const agent = AGENT_NAME[check.kind];
  if (check.state === "store") return null;
  if (check.state === "checking") {
    return (
      <p className="settings-page__hint" role="status" data-testid={`${testId}-checking`}>
        {t("onboarding.setupAgentChecking", { agent })}
      </p>
    );
  }
  if (check.state === "ready") {
    return (
      <p className="agent-check__ok" role="status" data-testid={`${testId}-ready`}>
        <Icon name="check" />
        {t("onboarding.setupAgentReady", { agent })}
      </p>
    );
  }
  return (
    <div className="setup-notice" role="status" data-state={check.state} data-testid={testId}>
      <p className="wizard-label">{t("onboarding.setupAgentUnready", { agent })}</p>
      {check.state === "unknown" ? (
        <p className="wizard-hint">{t("onboarding.setupAgentUnknown", { agent })}</p>
      ) : (
        <p className="wizard-hint">
          {t(check.state === "not_installed" ? "assist.agentWhyMissing" : "assist.agentWhyLogin", {
            agent,
          })}{" "}
          {check.fix !== null && (
            <code className="setup-command" data-testid={`${testId}-fix`}>
              {check.fix}
            </code>
          )}
        </p>
      )}
      <Button variant="secondary" onClick={onRecheck} data-testid={`${testId}-recheck`}>
        {t("onboarding.setupAgentRecheck")}
      </Button>
    </div>
  );
}
