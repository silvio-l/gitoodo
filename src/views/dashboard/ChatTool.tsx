// A tool call in the orchestrator chat (#309): one compact row that says in the UI language what
// the agent does, and on demand the raw call (#1302): tool name, arguments and result.

import { t, type MessageKey } from "../../i18n";
import type { ChatEntry } from "./chat";

/** What each of Gitoodo's chat tools does, as the row says it (`CHAT_TOOLS` in the core). */
const TOOL_LABELS: Readonly<Record<string, MessageKey>> = {
  ledger_list_items: "dashboard.chatToolListItems",
  ledger_release_status: "dashboard.chatToolReleaseStatus",
  ledger_version_suggestion: "dashboard.chatToolVersionSuggestion",
  ledger_release_suggestions: "dashboard.chatToolReleaseSuggestions",
  ledger_release_runs: "dashboard.chatToolReleaseRuns",
  ledger_list_questions: "dashboard.chatToolListQuestions",
  dispatcher_status: "dashboard.chatToolDispatcherStatus",
  dispatcher_workers: "dashboard.chatToolWorkers",
  dispatcher_instruct_worker: "dashboard.chatToolInstructWorker",
  dispatcher_queue: "dashboard.chatToolQueue",
  context_overview: "dashboard.chatToolOverview",
  context_items: "dashboard.chatToolItems",
  context_labels: "dashboard.chatToolLabels",
  context_activity: "dashboard.chatToolActivity",
  context_item: "dashboard.chatToolItem",
  context_knowledge: "knowledge.chatTool",
  forge_propose_change: "dashboard.chatToolPropose",
};

/** The tools the row knows by name; any other one is "uses a tool". */
export const KNOWN_TOOLS: readonly string[] = Object.keys(TOOL_LABELS);

/** What a tool call does, in the UI language; never the tool's own identifier. */
export function toolLabel(name: string): string {
  return t(TOOL_LABELS[name] ?? "dashboard.chatToolOther");
}

type ToolEntry = Extract<ChatEntry, { kind: "tool" }>;

export function ToolRow({ entry }: { readonly entry: ToolEntry }) {
  const { outcome } = entry;
  const state = outcome === null ? "running" : outcome.isError ? "error" : "done";
  const stateText = t(
    state === "running"
      ? "dashboard.chatToolRunning"
      : state === "error"
        ? "dashboard.chatToolError"
        : "dashboard.chatToolDone",
  );
  const result = outcome?.text.trim() ?? "";
  return (
    <li className="chat-tool" data-testid={`chat-tool-${String(entry.key)}`}>
      <details className="chat-tool__details">
        <summary
          className="chat-tool__head"
          title={t("dashboard.chatToolShow")}
          data-testid={`chat-tool-toggle-${String(entry.key)}`}
        >
          <span className={`chat-tool__dot chat-tool__dot--${state}`} aria-hidden="true" />
          <span className="chat-tool__label">{toolLabel(entry.name)}</span>
          {entry.target !== null && (
            // Its own direction: the ellipsis cuts the end of a Latin name in RTL too (#1218).
            <span className="chat-tool__target" dir="auto">
              {entry.target}
            </span>
          )}
          <span className="chat-tool__state">{stateText}</span>
        </summary>
        <dl className="chat-tool__raw" data-testid={`chat-tool-raw-${String(entry.key)}`}>
          <dt>{t("dashboard.chatToolName")}</dt>
          <dd>
            <code>{entry.name}</code>
          </dd>
          {entry.args !== "" && (
            <>
              <dt>{t("dashboard.chatToolArgs")}</dt>
              <dd>
                {/* Its own direction, isolated: the block still follows the layout (#1218). */}
                <code dir="auto">{entry.args}</code>
              </dd>
            </>
          )}
          {result !== "" && (
            <>
              <dt>{t("dashboard.chatToolResult")}</dt>
              <dd>
                <pre className="chat-tool__result">{outcome?.text}</pre>
              </dd>
            </>
          )}
        </dl>
      </details>
    </li>
  );
}
