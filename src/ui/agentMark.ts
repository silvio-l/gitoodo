// The coding agent of a worker as a picture (#966): what `AgentIcon` says. Each agent shows its own
// mark (`AgentLogo.tsx`, docs/agents.md, "Agent icons"); a worker whose agent is unknown (an older
// dispatcher, an own worker program) shows a terminal glyph.

import { AGENT_NAME, modelLabel } from "../core/aiModels";
import type { AgentKind } from "../core/types";
import { t } from "../i18n";

/** The accessible name: the agent's product name, or "Other worker program". */
export function agentIconName(agent: AgentKind | null): string {
  return agent === null ? t("workers.agentUnknown") : AGENT_NAME[agent];
}

/** The tooltip: the agent and, where known, the model it runs ("Claude Code · Opus"). */
export function agentIconTitle(agent: AgentKind | null, model: string | null): string {
  const name = agentIconName(agent);
  return agent === null || model === null || model === "" ? name : `${name} · ${modelLabel(model)}`;
}
