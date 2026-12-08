// Where an agent's model list comes from (#341): Codex's is read from the installed CLI and kept
// for a day per CLI version (`agent/catalog.rs` in the core), Claude Code's and Gemini CLI's
// aliases always run the newest model of their family. One line under each model picker says
// which, with the CLI version and the time of the read, and names a chosen model that is gone.

import { useEffect, useState, useSyncExternalStore } from "react";
import { agentModels } from "../../core/agent";
import {
  AGENT_NAME,
  goneModel,
  modelCatalogs,
  modelLabel,
  setModelCatalogs,
  subscribeModelCatalogs,
} from "../../core/aiModels";
import type { AgentKind, AgentModels } from "../../core/types";
import { formatClock, formatDateTime, t } from "../../i18n";

let loading: Promise<void> | null = null;

/** Asks the core for the lists once at a time; a failure keeps the lists in use. */
function loadModelCatalogs(): Promise<void> {
  loading ??= agentModels()
    .then(setModelCatalogs, () => undefined)
    .finally(() => {
      loading = null;
    });
  return loading;
}

/** The lists in use; reads them from the core when a settings page with a picker opens. */
export function useModelCatalogs(): Partial<Record<AgentKind, AgentModels>> {
  useEffect(() => {
    void loadModelCatalogs();
  }, []);
  return useSyncExternalStore(subscribeModelCatalogs, modelCatalogs, modelCatalogs);
}

/** "today 14:50" for a read today, else the date and time. */
function readWhen(epochSecs: number, now: number): string {
  const ms = epochSecs * 1000;
  return new Date(ms).toDateString() === new Date(now).toDateString()
    ? t("assist.modelReadToday", { time: formatClock(ms) })
    : formatDateTime(ms);
}

/** The line under a model picker of `kind`, or nothing before the list arrived. */
export function modelSourceText(listed: AgentModels | undefined, now: number): string | null {
  if (listed === undefined) return null;
  const agent = AGENT_NAME[listed.kind];
  const source = listed.cli_version === null ? agent : `${agent} ${listed.cli_version}`;
  const when = listed.read_at === null ? "" : readWhen(listed.read_at, now);
  switch (listed.source) {
    case "aliases":
      return t("assist.modelAliases", { agent });
    case "cli":
      return t("assist.modelListCli", { source, when });
    case "stale":
      return t("assist.modelListStale", { agent, source, when });
    case "built_in":
      return t("assist.modelListBuiltIn", { agent });
    case "own":
      return t("assist.modelOwn", { agent });
  }
}

export function ModelSource({
  kind,
  stored,
  recommended,
  testId,
  className = "settings-step__note",
}: {
  readonly kind: AgentKind;
  /** The stored choice as it is (empty: the recommendation runs). */
  readonly stored: string;
  readonly recommended: string;
  readonly testId: string;
  /** The note's class; a grid row passes its own so the note spans the row. */
  readonly className?: string;
}) {
  const catalogs = useModelCatalogs();
  const [now] = useState(() => Date.now());
  const text = modelSourceText(catalogs[kind], now);
  const gone = goneModel(stored, kind);
  if (text === null && gone === null) return null;
  return (
    <p className={className} data-testid={testId}>
      {gone !== null && (
        <span data-testid={`${testId}-gone`}>
          {t("assist.modelGone", {
            agent: AGENT_NAME[kind],
            model: gone,
            recommended: modelLabel(recommended),
          })}{" "}
        </span>
      )}
      {text}
    </p>
  );
}
