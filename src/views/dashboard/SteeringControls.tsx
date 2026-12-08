// Steering controls of the overview (#352): worker actions and the boost toggle beside an issue
// row, pause/resume in a repo header, and one message line per target for the confirmation, the
// running command, its result or its failure. The rules live in `steering.ts`.

import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { t, type MessageKey } from "../../i18n";
import { Icon } from "../../ui/Icon";
import {
  needsConfirm,
  type SteerAction,
  type SteerFailure,
  type SteerPhase,
  type WorkerAction,
} from "./steering";
import { useReleaseAssign, type AssignRef } from "./ReleaseAssign";
import { Button } from "../../ui/Button";
import "./SteeringControls.css";

const LABEL: Readonly<Record<SteerAction, MessageKey>> = {
  park: "dashboard.steerPark",
  restart: "dashboard.steerRestart",
  stop: "dashboard.steerStop",
  hold: "dashboard.steerHold",
  unhold: "dashboard.steerUnhold",
  cancel: "dashboard.steerCancelWorker",
  boost: "dashboard.steerBoost",
  unboost: "dashboard.steerBoost",
  pause: "dashboard.steerPause",
  resume: "dashboard.steerResume",
};

const HINT: Readonly<Record<SteerAction, MessageKey>> = {
  park: "dashboard.steerParkHint",
  restart: "dashboard.steerRestartHint",
  stop: "dashboard.steerStopHint",
  hold: "dashboard.steerHoldHint",
  unhold: "dashboard.steerUnholdHint",
  cancel: "dashboard.steerCancelWorkerHint",
  boost: "dashboard.steerBoostHint",
  unboost: "dashboard.steerUnboostHint",
  pause: "dashboard.steerPauseHint",
  resume: "dashboard.steerResumeHint",
};

const DONE: Readonly<Record<SteerAction, MessageKey>> = {
  park: "dashboard.steerDonePark",
  restart: "dashboard.steerDoneRestart",
  stop: "dashboard.steerDoneStop",
  hold: "dashboard.steerDoneHold",
  unhold: "dashboard.steerDoneUnhold",
  cancel: "dashboard.steerDoneCancelWorker",
  boost: "dashboard.steerDoneBoost",
  unboost: "dashboard.steerDoneUnboost",
  pause: "dashboard.steerDonePause",
  resume: "dashboard.steerDoneResume",
};

const FAILED: Readonly<Record<SteerFailure["reason"], MessageKey>> = {
  direct_mode: "dashboard.steerFailDirect",
  dispatcher_offline: "dashboard.steerFailOffline",
  refused: "dashboard.steerFailRefusedPlain",
  invalid_state: "dashboard.steerFailState",
  half_typed: "workers.instructHalfTyped",
  invalid_instruction: "workers.instructFailed",
  unknown: "dashboard.steerFailUnknown",
};

type ConfirmAction = "stop" | "restart" | "cancel";

const CONFIRM: Readonly<Record<ConfirmAction, MessageKey>> = {
  stop: "dashboard.steerConfirmStop",
  restart: "dashboard.steerConfirmRestart",
  cancel: "dashboard.steerConfirmCancelWorker",
};

function failureText(failure: SteerFailure): string {
  return failure.reason === "refused" && failure.detail !== null
    ? t("dashboard.steerFailRefused", { detail: failure.detail })
    : t(FAILED[failure.reason]);
}

/** Test id of a steering element: `dashboard-orchestrator-<element>-<target>`. */
function tid(element: string, target: string): string {
  return `dashboard-orchestrator-${element}-${target}`;
}

/**
 * The message line under a target. The status paragraph stays mounted (empty while idle), so
 * screen readers announce "sending" and the result; a failure is an alert with a dismiss button.
 */
function SteerLine({
  target,
  phase,
  confirm,
  onDismiss,
}: {
  readonly target: string;
  readonly phase: SteerPhase | undefined;
  readonly confirm: ReactNode;
  readonly onDismiss: () => void;
}) {
  const status =
    phase?.kind === "pending"
      ? t("dashboard.issueBusy")
      : phase?.kind === "done"
        ? t(DONE[phase.action])
        : "";
  return (
    <div className="orch-steer-line">
      <p
        className={`orch-steer-line__status${phase?.kind === "done" ? " orch-steer-line__status--done" : ""}`}
        role="status"
        data-testid={tid("steer-status", target)}
      >
        {phase?.kind === "done" && (
          <span className="orch-steer-line__check" aria-hidden="true">
            <Icon name="check" />
          </span>
        )}
        {status}
      </p>
      {phase?.kind === "failed" && (
        <div
          className="orch-steer-line__error"
          role="alert"
          data-testid={tid("steer-error", target)}
        >
          <span className="orch-steer-line__mark" aria-hidden="true">
            !
          </span>
          <span className="orch-steer-line__text">{failureText(phase.failure)}</span>
          <button
            type="button"
            className="orch-steer-line__dismiss"
            aria-label={t("dashboard.issueUndoDismiss")}
            title={t("dashboard.issueUndoDismiss")}
            onClick={onDismiss}
            data-testid={tid("steer-dismiss", target)}
          >
            <Icon name="close" />
          </button>
        </div>
      )}
      {confirm}
    </div>
  );
}

/** Asks once before stop or restart; the confirm button takes the focus, Escape cancels. */
function ConfirmBar({
  target,
  action,
  issue,
  onConfirm,
  onCancel,
}: {
  readonly target: string;
  readonly action: ConfirmAction;
  readonly issue: number;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
}) {
  const confirm = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    confirm.current?.focus();
  }, []);
  const question = t(CONFIRM[action], { issue });
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    event.stopPropagation();
    onCancel();
  };
  return (
    <div
      className="orch-steer-confirm"
      role="group"
      aria-label={question}
      onKeyDown={onKeyDown}
      data-testid={tid("steer-confirm", target)}
    >
      <p className="orch-steer-confirm__text">{question}</p>
      <Button
        ref={confirm}
        variant="primary"
        onClick={onConfirm}
        data-testid={tid("confirm", target)}
      >
        {t(action === "cancel" ? "dashboard.steerConfirmCancelYes" : LABEL[action])}
      </Button>
      <Button variant="secondary" onClick={onCancel} data-testid={tid("cancel", target)}>
        {/* "Cancel" twice would leave open which button ends the session. */}
        {t(action === "cancel" ? "dashboard.steerKeepRunning" : "dashboard.steerCancel")}
      </Button>
    </div>
  );
}

/** Boost toggle and worker actions beside an issue row, plus its message line. */
export function IssueSteering({
  target,
  issue,
  workerActions,
  boost,
  phase,
  onSteer,
  onDismiss,
  release = null,
}: {
  /** Test id part `<repo>-<n>`. */
  readonly target: string;
  readonly issue: number;
  /** The issue, for "Release zuordnen …" (#1439); `null` where the place offers none. */
  readonly release?: AssignRef | null;
  readonly workerActions: readonly WorkerAction[];
  readonly boost: "boost" | "unboost" | null;
  readonly phase: SteerPhase | undefined;
  readonly onSteer: (action: SteerAction) => void;
  readonly onDismiss: () => void;
}) {
  const [asking, setAsking] = useState<ConfirmAction | null>(null);
  const trigger = useRef<HTMLButtonElement | null>(null);
  const assign = useReleaseAssign();
  const assignable = release !== null && assign.offer(release) === "choose";
  const busy = phase?.kind === "pending";
  const locked = busy || asking !== null;

  // Closes the confirm bar and hands the focus back to the button that asked, so the keyboard
  // user keeps their place; the bar's buttons unmount with it (#1363).
  const close = () => {
    flushSync(() => {
      setAsking(null);
    });
    const button = trigger.current;
    if (button?.isConnected === true) button.focus();
  };

  return (
    <>
      {(boost !== null || workerActions.length > 0) && (
        <div className="orch-steer">
          {boost !== null && (
            <Button
              variant="secondary"
              className={`orch-steer__button orch-steer__boost${boost === "unboost" ? " orch-steer__boost--on" : ""}`}
              aria-pressed={boost === "unboost"}
              title={t(HINT[boost], { issue })}
              aria-disabled={locked ? true : undefined}
              onClick={() => {
                if (!locked) onSteer(boost);
              }}
              data-testid={tid("boost", target)}
            >
              <Icon name="up" />
              {t(LABEL[boost])}
            </Button>
          )}
          {workerActions.length > 0 && (
            <div
              className="orch-steer__group"
              role="group"
              aria-label={t("dashboard.steerWorkerGroup", { issue })}
              data-testid={tid("worker-actions", target)}
            >
              {workerActions.map((action) => (
                <Button
                  variant="secondary"
                  // Hold and unhold are one toggle: the same element stays, so it keeps the focus
                  // when the label flips (#1363).
                  key={action === "hold" || action === "unhold" ? "hold-toggle" : action}
                  className={`orch-steer__button orch-steer__button--${action}`}
                  title={t(HINT[action], { issue })}
                  // Not `disabled`: a focused button that turns disabled drops the focus to the
                  // page while the command runs (#1363).
                  aria-disabled={locked ? true : undefined}
                  onClick={(event) => {
                    if (locked) return;
                    if (needsConfirm(action)) {
                      trigger.current = event.currentTarget;
                      setAsking(action);
                    } else {
                      onSteer(action);
                    }
                  }}
                  data-testid={tid(action, target)}
                >
                  {t(LABEL[action])}
                </Button>
              ))}
            </div>
          )}
          {assignable && (
            <Button
              variant="secondary"
              className="orch-steer__button"
              aria-haspopup="dialog"
              title={t("releasePick.assignItem", { item: `#${String(issue)}` })}
              aria-disabled={locked ? true : undefined}
              onClick={() => {
                if (!locked) assign.open(release);
              }}
              data-testid={tid("release", target)}
            >
              <Icon name="flag" />
              {t("releasePick.assign")}
            </Button>
          )}
        </div>
      )}
      <SteerLine
        target={target}
        phase={phase}
        onDismiss={onDismiss}
        confirm={
          asking !== null && (
            <ConfirmBar
              target={target}
              action={asking}
              issue={issue}
              onConfirm={() => {
                close();
                onSteer(asking);
              }}
              onCancel={close}
            />
          )
        }
      />
    </>
  );
}

/** Pause/resume button for a repo header. */
/** The element id of the pause/resume switch of `target`, the same for both actions (#1109). */
export const repoSteerId = (target: string): string => `orch-steer-${target}`;

export function RepoSteeringButton({
  target,
  repo,
  action,
  phase,
  onSteer,
}: {
  /** Test id part `<repo>`. */
  readonly target: string;
  readonly repo: string;
  readonly action: "pause" | "resume";
  readonly phase: SteerPhase | undefined;
  readonly onSteer: (action: SteerAction) => void;
}) {
  const pending = phase?.kind === "pending";
  // While the command runs the switch only says so: a disabled button would drop the focus to
  // the page, and afterwards it offers the opposite action in place (#1109).
  return (
    <Button
      variant="secondary"
      id={repoSteerId(target)}
      className="orch-steer__button"
      title={t(HINT[action], { repo })}
      aria-disabled={pending ? true : undefined}
      onClick={() => {
        if (!pending) onSteer(action);
      }}
      data-testid={tid(action, target)}
    >
      {t(LABEL[action])}
    </Button>
  );
}

/** Message line under a repo header. */
export function RepoSteeringLine({
  target,
  phase,
  onDismiss,
}: {
  readonly target: string;
  readonly phase: SteerPhase | undefined;
  readonly onDismiss: () => void;
}) {
  return <SteerLine target={target} phase={phase} onDismiss={onDismiss} confirm={null} />;
}
