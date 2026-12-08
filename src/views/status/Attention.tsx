// What needs the user, at the place it concerns (#885): the rare case Gitoodo cannot solve by
// itself (an expired sign-in, a keychain approval, an agent to log in) shows at the affected
// repository and in "All repos", with the one action that fixes it; the status page offers the
// same action on the part's line (#924).

import { t } from "../../i18n";
import { useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { DesktopRecovery } from "./DesktopRecovery";
import { useFixActions } from "./fixAction";
import { ACTION_TEXT } from "./pageTexts";
import { COMPONENT_NAMES, lastErrorText, subjectText } from "./partTexts";
import { countedParts } from "../shell/overall";
import { attentionParts } from "./model";
import { useStatusAccess } from "./statusAccess";
import "./Attention.css";

/**
 * The parts that need the user, for one account's repository (`account`) or for all repos
 * (`null`), each with its message and fixing action. Renders nothing while all runs. `counted`
 * lists exactly the parts the "needs you" number counts (#919), for "Asked of me".
 */
export function Attention({
  account,
  testId,
  counted = false,
}: {
  readonly account: string | null;
  readonly testId: string;
  readonly counted?: boolean;
}) {
  const access = useStatusAccess();
  const { accounts } = useSync();
  const fix = useFixActions(() => access?.refresh(), testId);
  if (access === null) return null;
  const parts = counted ? countedParts(access.health) : attentionParts(access.health, account);
  if (parts.length === 0) return null;

  return (
    <section className="attention" aria-label={t("health.attentionTitle")} data-testid={testId}>
      <ul className="attention__list">
        {parts.map((part) => {
          const error = part.lastError;
          if (error === null) return null;
          const status = fix.status(part.id);
          return (
            <li key={part.id} className="attention__item" data-testid={`${testId}-${part.id}`}>
              <span className="attention__mark" aria-hidden="true">
                <Icon name="flag" />
              </span>
              <div className="attention__text">
                <strong className="attention__title">
                  {t(COMPONENT_NAMES[part.id])}: {lastErrorText(error)}
                </strong>
                {error.subject !== null && (
                  <span className="attention__subject">
                    {t("health.errorSubject", {
                      subject: subjectText(error.subject, accounts),
                    })}
                  </span>
                )}
                {error.problem === "desktop_session" ? (
                  // A worker computer only a person there can bring back: the steps, and the
                  // check's outcome below them.
                  <DesktopRecovery
                    error={error}
                    status={status}
                    testId={`${testId}-${part.id}-recovery`}
                  />
                ) : (
                  status !== "idle" &&
                  status !== "busy" && (
                    <span className="attention__note" role="status">
                      {t(status === "done" ? "health.actionDone" : "health.actionFailed")}
                    </span>
                  )
                )}
              </div>
              <Button
                variant="secondary"
                busy={status === "busy"}
                aria-busy={status === "busy"}
                onClick={() => {
                  fix.run(part, error.action);
                }}
                data-testid={`${testId}-${part.id}-action`}
              >
                {t(ACTION_TEXT[error.action.kind])}
              </Button>
            </li>
          );
        })}
      </ul>
      {fix.dialog}
    </section>
  );
}
