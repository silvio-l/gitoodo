// The interview's live status (#2062): while a round runs, the working mark, what the AI does
// now (reads a file, searches the code or the web, writes), the time so far and the last steps
// done, so a wait of a minute never looks like a stuck sheet. With reduced motion the mark and
// the band stand still (WorkingMark, `.shimmer`).

import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { WorkingMark } from "../../ui/WorkingMark";
import type { InterviewStep } from "../../core/api";
import { SLOW_AFTER_MS, elapsedText, stepText, type RoundSteps } from "./interviewSteps";
import "./IdeaInterview.css";

export function InterviewStatus({
  steps,
  finish,
  since,
  testId,
  say = (step) => stepText(step, finish),
  slowHint = t("interview.slowHint"),
}: {
  readonly steps: RoundSteps;
  readonly finish: boolean;
  /** The line for a step; the interview's by default. */
  readonly say?: (step: InterviewStep | null) => string;
  /** What a slow wait says. */
  readonly slowHint?: string;
  /** When the round began (`Date.now()`). */
  readonly since: number;
  readonly testId: string;
}) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => {
      setNow(Date.now());
    }, 1000);
    return () => {
      window.clearInterval(timer);
    };
  }, []);
  const waited = now - since;
  return (
    <div className="idea-interview__live" data-testid={testId}>
      <div className="idea-interview__now">
        <WorkingMark />
        <p className="idea-interview__step" role="status" data-testid={`${testId}-step`}>
          {say(steps.current)}
        </p>
        <span className="idea-interview__clock" aria-hidden="true">
          {elapsedText(waited)}
        </span>
      </div>
      <div className="idea-interview__band shimmer" aria-hidden="true" />
      {steps.done.length > 0 && (
        <ul className="idea-interview__done" aria-label={t("interview.stepsDone")}>
          {steps.done.map((step, at) => (
            <li key={`${step.kind}-${step.detail ?? ""}-${String(at)}`}>
              <Icon name="check" />
              <span>{say(step)}</span>
            </li>
          ))}
        </ul>
      )}
      {slowHint !== "" && waited >= SLOW_AFTER_MS && (
        <p className="idea-interview__slow" data-testid={`${testId}-slow`}>
          {slowHint}
        </p>
      )}
    </div>
  );
}
