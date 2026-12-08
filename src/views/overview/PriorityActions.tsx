// Raise or lower an issue's priority (`priority:p0` … `p3`) where the issue shows: the queue, the
// issue list and the issue's detail. Two small buttons that appear on hover or focus, and the keys
// "+" and "-" on the focused row. The step shows at once (state/priority.ts); the forge's answer
// or its refusal follows in the short toast.

import type { KeyboardEvent } from "react";
import type { IssueTarget, PriorityStep } from "../../core/api";
import { canStep, priorityOf, type PriorityNames } from "../../core/priority";
import { t } from "../../i18n";
import { announceRepoNote } from "../../state/repoWork";
import { stepPriority } from "../../state/priority";
import { Icon } from "../../ui/Icon";
import { isTypingTarget, matchShortcut } from "../../ui/shortcuts";
import { errorText } from "../detail/errors";
import "./PriorityActions.css";

/** Takes one step and confirms it (or names why the forge refused) in the toast. */
export function takePriorityStep(
  target: IssueTarget,
  labels: readonly string[],
  step: PriorityStep,
  names: PriorityNames,
  onDone?: (labels: readonly string[]) => void,
): void {
  const number = target.number;
  if (!canStep(priorityOf(labels, names), step)) return;
  stepPriority(target, labels, step, names).then(
    (now) => {
      if (now === null) return;
      onDone?.(now);
      const name = `P${priorityOf(now, names)}`;
      announceRepoNote(t("repoItems.priorityMoved", { number, name }));
    },
    (err: unknown) => {
      announceRepoNote(t("repoItems.priorityFailed", { number, reason: errorText(err) }));
    },
  );
}

/** The step "+" or "-" asks for on a focused issue row, or `null`. */
export function priorityStepOf(event: KeyboardEvent): PriorityStep | null {
  if (isTypingTarget(event.target)) return null;
  const id = matchShortcut(event, "priority", { mac: false, typing: false });
  if (id === "priority.raise") return "up";
  if (id === "priority.lower") return "down";
  return null;
}

/** The two step buttons of one open issue; hidden until the row is hovered or focused. */
export function PriorityActions({
  target,
  labels,
  names,
  testId,
  always = false,
  onDone,
}: {
  readonly target: IssueTarget;
  readonly labels: readonly string[];
  readonly names: PriorityNames;
  readonly testId: string;
  /** Shown at all times (the detail), not only on hover. */
  readonly always?: boolean;
  /** Called with the labels the forge confirmed. */
  readonly onDone?: (labels: readonly string[]) => void;
}) {
  const priority = priorityOf(labels, names);
  const number = target.number;
  const button = (step: PriorityStep) => {
    const can = canStep(priority, step);
    const label = t(step === "up" ? "repoItems.priorityRaise" : "repoItems.priorityLower", {
      number,
    });
    const end = t(step === "up" ? "repoItems.priorityAtTop" : "repoItems.priorityAtBottom");
    return (
      <button
        type="button"
        className="priority-actions__step"
        aria-label={label}
        aria-disabled={!can}
        title={can ? label : end}
        onClick={(event) => {
          event.stopPropagation();
          if (can) takePriorityStep(target, labels, step, names, onDone);
        }}
        data-testid={`${testId}-${step}`}
      >
        <Icon name={step} />
      </button>
    );
  };
  return (
    <span
      className={`priority-actions${always ? " priority-actions--always" : ""}`}
      data-priority={priority}
      data-testid={testId}
    >
      {button("up")}
      {button("down")}
    </span>
  );
}
