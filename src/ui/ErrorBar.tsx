import { openLog } from "../core/api";
import { t } from "../i18n";
import "./ErrorBar.css";

/**
 * Ink error bar with "!" at the place the error happens; one action fixes it. Never red.
 * `testId` is the prefix: `<prefix>` on the bar, `<prefix>-action` on the button, `<prefix>-log`
 * on the link to the log (shown with `log`, for errors whose details only the log has).
 * `messageId` names the message so a refused field can point at it with `aria-describedby`.
 */
export function ErrorBar({
  message,
  actionLabel,
  onAction,
  log = false,
  testId,
  messageId,
}: {
  readonly message: string;
  readonly actionLabel?: string;
  readonly onAction?: () => void;
  readonly log?: boolean;
  readonly testId: string;
  readonly messageId?: string;
}) {
  return (
    <div className="error-bar" role="alert" data-testid={testId}>
      <span className="error-bar__mark" aria-hidden="true">
        !
      </span>
      <span className="error-bar__text" id={messageId} title={message}>
        {message}
      </span>
      {(log || (actionLabel !== undefined && onAction !== undefined)) && (
        // Together, so a narrow bar moves both under the message instead of splitting them.
        <span className="error-bar__actions">
          {log && (
            <button
              type="button"
              className="error-bar__log"
              onClick={() => {
                // A failure to open is reported to the log by the command wrapper; nothing else to do.
                openLog().catch(() => undefined);
              }}
              title={t("shell.errorLogHint")}
              aria-label={t("shell.errorLogHint")}
              data-testid={`${testId}-log`}
            >
              {t("shell.errorLog")}
            </button>
          )}
          {actionLabel !== undefined && onAction !== undefined && (
            <button
              type="button"
              className="error-bar__action"
              onClick={onAction}
              data-testid={`${testId}-action`}
            >
              {actionLabel}
            </button>
          )}
        </span>
      )}
    </div>
  );
}
