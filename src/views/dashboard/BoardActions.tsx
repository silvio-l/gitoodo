// The two "work on it" actions of a board item or repo (#518). "Discuss in chat" (#339) narrows the
// orchestrator chat to it and switches there. "Agent session" opens the coding-agent session of
// #433 focused on the item; when the configured agent cannot start, the button stays focusable but
// inert and names the reason, so the user learns why instead of meeting a dead control.

import type { ChatScope } from "../../core/types";
import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { useRouter } from "../../state/router";
import { openAgentSession } from "../agentSession/sessionStore";
import { discussInChat } from "./chatStore";
import { sessionBlockText } from "./boardLabels";
import type { SessionAvailability } from "./boardModel";
import "../agentSession/AgentSession.css";

export interface SessionAgent {
  readonly availability: SessionAvailability;
  /** Display name of the agent the chat step uses. */
  readonly name: string;
}

export function BoardSessionButton({
  account,
  repo,
  issue,
  agent,
  testId,
  compact = false,
  describedBy,
}: {
  readonly account: string;
  readonly repo: string;
  /** Absent for the repo-wide session. */
  readonly issue?: number;
  readonly agent: SessionAgent;
  readonly testId: string;
  readonly compact?: boolean;
  /** The element that shows the block reason as text (the sheet). */
  readonly describedBy?: string | undefined;
}) {
  const item = issue === undefined ? repo : `${repo} #${String(issue)}`;
  const label = t("board.sessionFor", { item });
  const blocked = sessionBlockText(agent.availability, agent.name);
  const name = blocked === null ? label : `${label}. ${blocked}`;
  return (
    <button
      type="button"
      className={
        compact
          ? "agent-session-button agent-session-button--compact board-session"
          : "button button--secondary agent-session-button board-session"
      }
      aria-label={compact ? name : undefined}
      aria-disabled={blocked !== null}
      aria-describedby={blocked === null ? undefined : describedBy}
      title={name}
      data-testid={testId}
      onClick={(event) => {
        event.stopPropagation();
        if (blocked !== null) return;
        openAgentSession(issue === undefined ? { account, repo } : { account, repo, issue });
      }}
    >
      <Icon name="terminal" />
      {!compact && <span>{t("board.session")}</span>}
    </button>
  );
}

export function DiscussButton({
  scope,
  label,
  testId,
  primary = false,
}: {
  readonly scope: ChatScope;
  /** Accessible name; names the repo or item. */
  readonly label: string;
  readonly testId: string;
  /** The sheet's main action with visible text; rows show only the icon. */
  readonly primary?: boolean;
}) {
  const { showTab } = useRouter();
  return (
    <button
      type="button"
      className={
        primary ? "button button--primary board-discuss" : "board-icon-button board-discuss"
      }
      title={label}
      aria-label={primary ? undefined : label}
      data-testid={testId}
      onClick={(event) => {
        event.stopPropagation();
        discussInChat(scope);
        showTab("chat");
      }}
    >
      <Icon name="chat" />
      {primary && <span>{t("board.discuss")}</span>}
    </button>
  );
}
