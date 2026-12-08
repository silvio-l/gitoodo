// The interview's live status (#2062): what a round is doing now, from the steps the app sends
// while the AI reads the repository, searches the web and writes. A round takes seconds to
// minutes; the sheet shows the current step, the time so far and the last steps done.

import type { InterviewStep } from "../../core/api";
import { AGENT_NAME } from "../../core/aiModels";
import { t } from "../../i18n";

/** How many finished steps stay visible under the current one. */
export const SHOWN_DONE = 4;

/** From this long on the sheet says that research may take a few minutes. */
export const SLOW_AFTER_MS = 20_000;

/** The steps of one round: the current one and the ones done before it, newest first. */
export interface RoundSteps {
  readonly current: InterviewStep | null;
  readonly done: readonly InterviewStep[];
}

export const NO_STEPS: RoundSteps = { current: null, done: [] };

const same = (a: InterviewStep, b: InterviewStep) =>
  a.kind === b.kind && (a.detail ?? "") === (b.detail ?? "");

/**
 * Adds `step` as the current one. The one before becomes done unless it was only a phase
 * ("think", "write") that says nothing on its own; the list keeps the newest `SHOWN_DONE`.
 */
export function addStep(steps: RoundSteps, step: InterviewStep): RoundSteps {
  const { current } = steps;
  if (current !== null && same(current, step)) return steps;
  const keep = current !== null && current.kind !== "think" && current.kind !== "write";
  const done = keep ? [current, ...steps.done.filter((s) => !same(s, current))] : steps.done;
  return { current: step, done: done.slice(0, SHOWN_DONE) };
}

/** The line for `step`; `finish` when the round writes the description. */
export function stepText(step: InterviewStep | null, finish: boolean): string {
  const detail = step?.detail?.trim() ?? "";
  switch (step?.kind) {
    case "issue":
      return t("reply.stepIssue");
    case "fixes":
      return t("reply.stepFixes");
    case "changes":
      return t("reply.stepChanges", { detail: detail === "" ? "?" : detail });
    case "related":
      return detail === "" ? t("inquiry.stepRelatedAny") : t("inquiry.stepRelated", { detail });
    case "history":
      return t("inquiry.stepHistory");
    case "plan":
      return t("inquiry.stepPlan");
    case "model_wait":
      return t("interview.modelWait", {
        agent: Object.hasOwn(AGENT_NAME, detail)
          ? AGENT_NAME[detail as keyof typeof AGENT_NAME]
          : detail,
      });
    case "model_active":
      return t("interview.modelActive", {
        agent: Object.hasOwn(AGENT_NAME, detail)
          ? AGENT_NAME[detail as keyof typeof AGENT_NAME]
          : detail,
      });
    case "profile":
      return t("interview.stepProfile");
    case "start":
      return t("interview.stepStart");
    case "read":
      return detail === "" ? t("interview.stepReadAny") : t("interview.stepRead", { detail });
    case "search":
      return detail === "" ? t("interview.stepSearchAny") : t("interview.stepSearch", { detail });
    case "web":
      return detail === "" ? t("interview.stepWebAny") : t("interview.stepWeb", { detail });
    case "fetch":
      return detail === "" ? t("interview.stepFetchAny") : t("interview.stepFetch", { detail });
    case "tool":
      return t("interview.stepTool", { detail: detail === "" ? "?" : detail });
    case "write":
      return finish ? t("interview.writing") : t("interview.stepWriteQuestions");
    case "think":
    case undefined:
      return finish ? t("interview.writing") : t("interview.thinking");
  }
}

/** The time so far as `m:ss`. */
export function elapsedText(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  return `${String(Math.floor(seconds / 60))}:${String(seconds % 60).padStart(2, "0")}`;
}

/** The line for a reply draft's `step` (#2066): the AI writes a draft, not a description. */
export function replyStepText(step: InterviewStep | null): string {
  switch (step?.kind) {
    case "think":
    case "write":
    case undefined:
      return t("reply.stepWriting");
    default:
      return stepText(step, true);
  }
}
