// The coding agent of a worker or run as a small picture (#966): one look shows the mix of agents.
// The icon replaces the agent's name in the row; the name stays as the accessible name and in the
// tooltip, with the model the workers run on. The picture is the agent's own mark (`AgentLogo`),
// a program Gitoodo does not know gets a terminal glyph.

import { useSyncExternalStore } from "react";
import { pickedModel } from "../core/aiModels";
import { getSettings } from "../core/api";
import type { AgentKind, AiConfig } from "../core/types";
import { AgentLogo } from "./AgentLogo";
import { agentIconName, agentIconTitle } from "./agentMark";
import { Icon } from "./Icon";
import "./AgentIcon.css";

/** How long the workers' AI settings are reused before the next icon reads them again. */
const FRESH_MS = 30_000;

let cached: { readonly ai: AiConfig | undefined; readonly at: number } | null = null;
let loading: Promise<void> | null = null;
const listeners = new Set<() => void>();

function refresh(): void {
  if (loading !== null || (cached !== null && Date.now() - cached.at < FRESH_MS)) return;
  loading = getSettings()
    .then(
      (settings) => {
        cached = { ai: settings.ai, at: Date.now() };
      },
      () => {
        cached = { ai: cached?.ai, at: Date.now() };
      },
    )
    .finally(() => {
      loading = null;
      for (const listener of listeners) listener();
    });
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  refresh();
  return () => {
    listeners.delete(listener);
  };
}

const noSubscription = () => () => undefined;

/** The model the workers of `agent` run on (the orchestrator step), `null` until it is known. */
function useWorkerModel(agent: AgentKind | null, enabled: boolean): string | null {
  const settings = useSyncExternalStore(
    enabled ? subscribe : noSubscription,
    () => cached,
    () => null,
  );
  if (!enabled || agent === null || settings === null) return null;
  return pickedModel(settings.ai, "orchestrator", agent);
}

export function AgentIcon({
  agent,
  size = 16,
  model,
  decorative = false,
}: {
  /** `null`: the worker runs a program Gitoodo does not know (terminal glyph). */
  readonly agent: AgentKind | null;
  readonly size?: 16 | 20;
  /**
   * The model for the tooltip. Omitted: the model the workers run on; `null`: none (where the
   * icon stands for the agent itself, such as its usage limits).
   */
  readonly model?: string | null;
  /** Hidden from assistive technology where the text beside it already names the agent. */
  readonly decorative?: boolean;
}) {
  const workerModel = useWorkerModel(agent, model === undefined);
  const title = agentIconTitle(agent, model === undefined ? workerModel : model);
  const a11y = decorative
    ? ({ "aria-hidden": true } as const)
    : ({ role: "img", "aria-label": agentIconName(agent) } as const);
  return (
    <span
      className={`agent-icon agent-icon--${String(size)}`}
      data-agent={agent ?? "other"}
      title={title}
      {...a11y}
    >
      {agent === null ? <Icon name="terminal" /> : <AgentLogo agent={agent} size={size} />}
    </span>
  );
}
