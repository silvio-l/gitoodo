import { t } from "../../i18n";
import { recoverySteps } from "./recoverySteps";
import type { LastError } from "./model";
import "./DesktopRecovery.css";

/**
 * The steps that bring a worker computer's desktop control back when Gitoodo's own repair did
 * not (a `desktop_session` problem): who has to act, then numbered steps. The caller puts the
 * "Check again" button beside it; `status` is that check's outcome, said below the steps.
 */
export function DesktopRecovery({
  error,
  status,
  testId,
}: {
  readonly error: Pick<LastError, "problem" | "params">;
  readonly status: "idle" | "busy" | "done" | "failed";
  readonly testId: string;
}) {
  const steps = recoverySteps(error);
  if (steps.length === 0) return null;
  const host = error.params?.host ?? "";
  return (
    <div className="desktop-recovery" data-testid={testId}>
      <p className="desktop-recovery__intro">{t("health.recoveryIntro", { host })}</p>
      <ol className="desktop-recovery__steps">
        {steps.map((step) => (
          <li key={step.key} className="desktop-recovery__step">
            {t(step.key, step.host === undefined ? {} : { host: step.host })}
          </li>
        ))}
      </ol>
      <p className="desktop-recovery__note" role="status" data-testid={`${testId}-status`}>
        {status === "failed"
          ? t("health.recoveryStill")
          : status === "done"
            ? t("health.recoveryBack")
            : ""}
      </p>
    </div>
  );
}
