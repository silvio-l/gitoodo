import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { openAgentSession, type SessionTarget } from "./sessionStore";
import "./AgentSession.css";

/**
 * "Open agent session" for one repo (#433). `compact` shows only the icon (list rows, chat bar);
 * the accessible name always names the repo.
 */
export function AgentSessionButton({
  target,
  testId,
  compact = false,
}: {
  readonly target: SessionTarget;
  readonly testId: string;
  readonly compact?: boolean;
}) {
  const label = t("agentSession.openFor", { repo: target.repo });
  return (
    <button
      type="button"
      className={
        compact
          ? "agent-session-button agent-session-button--compact"
          : "button button--secondary agent-session-button"
      }
      // Icon only: the label is the name. With its text the text is the name (label in name).
      aria-label={compact ? label : undefined}
      title={label}
      onClick={(event) => {
        event.stopPropagation();
        openAgentSession(target);
      }}
      data-testid={testId}
    >
      <Icon name="terminal" />
      {!compact && <span>{t("agentSession.open")}</span>}
    </button>
  );
}
